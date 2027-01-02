//! Connections to servers.

use super::Failure;
use crate::access::Origin;
use crate::lock;
use roc_gui_workers::net;
use rustls::pki_types::ServerName;
use rustls::{CertificateError, ClientConfig, ClientConnection, StreamOwned};
use std::io::{self, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// Opens connections. This is the outer edge of the requests.
pub trait Dial: Send + Sync {
    /// Connect to a server, and make sure that it is that one.
    fn dial(
        &self,
        origin: &Origin,
        limits: Limits,
        cancel: &Cancel,
    ) -> Result<Box<dyn Connection>, Failure>;
}

/// An open connection. Each call ends when the time is over.
pub trait Connection {
    /// Read some bytes. None are the end that the server announced.
    fn read(&mut self, bytes: &mut [u8]) -> Result<usize, Failure>;

    fn write(&mut self, bytes: &[u8]) -> Result<(), Failure>;
}

/// When to give up.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// When the whole request must be over, if it says so.
    pub end: Option<Instant>,
    /// How long nothing may move.
    pub idle: Duration,
}

impl Limits {
    /// How long the next step may take. An answer of nothing would mean no
    /// limit to a socket.
    pub fn left(&self) -> Result<Duration, Failure> {
        let left = self
            .end
            .map(|end| end.saturating_duration_since(Instant::now()));
        let left = left.map_or(self.idle, |left| left.min(self.idle));
        if left.is_zero() {
            Err(Failure::Timeout)
        } else {
            Ok(left.max(Duration::from_millis(1)))
        }
    }
}

/// Ends a request from another thread.
#[derive(Default)]
pub struct Cancel {
    is_cancelled: AtomicBool,
    /// Interrupts what waits for the server.
    interrupt: Mutex<Option<Box<dyn Fn() + Send>>>,
}

impl Cancel {
    pub fn cancel(&self) {
        self.is_cancelled.store(true, Ordering::SeqCst);
        if let Some(interrupt) = &*lock(&self.interrupt) {
            interrupt();
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.is_cancelled.load(Ordering::SeqCst)
    }

    /// Call `interrupt` when the request is cancelled, now if it was already.
    pub fn on_cancel(&self, interrupt: impl Fn() + Send + 'static) {
        let mut slot = lock(&self.interrupt);
        if self.is_cancelled() {
            interrupt();
        }
        *slot = Some(Box::new(interrupt));
    }
}

/// How long one address may take when the request has no timeout.
const LONGEST_CONNECT: Duration = Duration::from_secs(20);

/// The system's network. Servers prove who they are with a certificate that
/// the system trusts.
pub struct Network {
    /// Whom to trust in place of the system's list.
    trust: Option<Arc<ClientConfig>>,
    names: Names,
}

impl Default for Network {
    fn default() -> Self {
        Self {
            trust: None,
            names: Names::new(resolve),
        }
    }
}

impl Network {
    /// Trust only what `config` says.
    #[cfg(test)]
    pub(super) fn trusting(config: Arc<ClientConfig>) -> Self {
        Self {
            trust: Some(config),
            ..Self::default()
        }
    }

    /// Ask `resolve` for the addresses of a name.
    #[cfg(test)]
    pub(super) fn resolving(resolve: Resolve) -> Self {
        Self {
            trust: None,
            names: Names::new(resolve),
        }
    }

    fn config(&self) -> Result<Arc<ClientConfig>, Failure> {
        let config = self.trust.clone().or_else(|| net::trust(None));
        config.ok_or(Failure::HandshakeFailed)
    }
}

impl Dial for Network {
    fn dial(
        &self,
        origin: &Origin,
        limits: Limits,
        cancel: &Cancel,
    ) -> Result<Box<dyn Connection>, Failure> {
        // An IPv6 address has brackets in a URL.
        let host = origin.host.trim_matches(['[', ']']);
        let addresses = self.names.find(host, origin.port, limits, cancel)?;
        let stream = connect(&addresses, limits, cancel)?;
        let _ = stream.set_nodelay(true);
        let closer = stream.try_clone().map_err(|error| io_failure(&error))?;
        cancel.on_cancel(move || {
            let _ = closer.shutdown(Shutdown::Both);
            #[cfg(windows)]
            end_reads(&closer);
        });
        if !origin.secure {
            return Ok(Box::new(Open { stream, limits }));
        }
        let name = ServerName::try_from(host.to_owned()).map_err(|_| Failure::InvalidUrl)?;
        let tls = ClientConnection::new(self.config()?, name);
        let tls = tls.map_err(|error| tls_failure(&error))?;
        let mut secure = Open {
            stream: StreamOwned::new(tls, stream),
            limits,
        };
        while secure.stream.conn.is_handshaking() {
            secure.limit()?;
            let StreamOwned { conn, sock } = &mut secure.stream;
            conn.complete_io(sock).map_err(|error| io_failure(&error))?;
        }
        Ok(Box::new(secure))
    }
}

/// End the reads and writes that wait. On Windows a shutdown refuses the next
/// one, and leaves the one that is under way.
#[cfg(windows)]
fn end_reads(stream: &TcpStream) {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::System::IO::CancelIoEx;
    // SAFETY: the stream keeps its socket open, and no overlapped operation is named.
    unsafe { CancelIoEx(stream.as_raw_socket() as _, std::ptr::null()) };
}

type Resolve = fn(&str, u16) -> Result<Vec<SocketAddr>, Failure>;

/// Lookups of names at one time. One that the system does not end holds its
/// thread, and no request.
const MOST_LOOKUPS: usize = 16;

/// Finds addresses on threads of its own, because the system's lookup heeds
/// neither a time limit nor an end from elsewhere.
struct Names {
    resolve: Resolve,
    shared: Arc<Lookups>,
}

#[derive(Default)]
struct Lookups {
    running: Mutex<usize>,
    /// A lookup ended, or a request that waits for one did.
    changed: Condvar,
}

impl Lookups {
    fn wake(&self) {
        // Whoever has looked and not waits yet has the lock.
        drop(lock(&self.running));
        self.changed.notify_all();
    }
}

impl Names {
    fn new(resolve: Resolve) -> Self {
        Self {
            resolve,
            shared: Arc::default(),
        }
    }

    fn find(
        &self,
        host: &str,
        port: u16,
        limits: Limits,
        cancel: &Cancel,
    ) -> Result<Vec<SocketAddr>, Failure> {
        if let Ok(address) = host.parse::<IpAddr>() {
            return Ok(vec![SocketAddr::new(address, port)]);
        }
        let shared = self.shared.clone();
        cancel.on_cancel(move || shared.wake());
        let end = Instant::now() + limits.left()?;
        let found = Arc::new(OnceLock::new());
        let mut is_asked = false;
        let mut running = lock(&self.shared.running);
        loop {
            if cancel.is_cancelled() {
                return Err(Failure::ConnectionLost);
            }
            if let Some(found) = found.get() {
                return Result::clone(found);
            }
            if !is_asked && *running < MOST_LOOKUPS {
                self.ask(host.to_owned(), port, found.clone())?;
                *running += 1;
                is_asked = true;
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Failure::Timeout);
            }
            let waited = self.shared.changed.wait_timeout(running, left);
            running = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    fn ask(
        &self,
        host: String,
        port: u16,
        found: Arc<OnceLock<Result<Vec<SocketAddr>, Failure>>>,
    ) -> Result<(), Failure> {
        let (resolve, shared) = (self.resolve, self.shared.clone());
        let thread = std::thread::Builder::new().name("names".into());
        let started = thread.spawn(move || {
            let _ = found.set(resolve(&host, port));
            *lock(&shared.running) -= 1;
            shared.changed.notify_all();
        });
        started.map(drop).map_err(|error| Failure::Other {
            code: error.raw_os_error().unwrap_or(0).into(),
            domain: "os",
        })
    }
}

#[cfg(unix)]
fn resolve(host: &str, port: u16) -> Result<Vec<SocketAddr>, Failure> {
    match net::resolve(host, port) {
        Ok(addresses) if addresses.is_empty() => Err(Failure::NameNotFound),
        Ok(addresses) => Ok(addresses),
        // The resolver reached nobody that could know.
        Err(libc::EAI_AGAIN) => Err(Failure::Offline),
        Err(_) => Err(Failure::NameNotFound),
    }
}

#[cfg(not(unix))]
fn resolve(host: &str, port: u16) -> Result<Vec<SocketAddr>, Failure> {
    use std::net::ToSocketAddrs;
    let found = (host, port).to_socket_addrs();
    let found: Vec<_> = found.map_err(|_| Failure::NameNotFound)?.collect();
    if found.is_empty() {
        return Err(Failure::NameNotFound);
    }
    Ok(found)
}

fn connect(
    addresses: &[SocketAddr],
    limits: Limits,
    cancel: &Cancel,
) -> Result<TcpStream, Failure> {
    let mut failure = Failure::Unreachable;
    for (at, address) in addresses.iter().enumerate() {
        if cancel.is_cancelled() {
            return Err(Failure::ConnectionLost);
        }
        // One address that never answers leaves time for the others.
        let share = limits.left()? / (addresses.len() - at) as u32;
        let share = share.clamp(Duration::from_millis(1), LONGEST_CONNECT);
        match TcpStream::connect_timeout(address, share) {
            Ok(stream) => return Ok(stream),
            Err(error) => failure = connect_failure(&error),
        }
    }
    // The time can have ended the last try.
    limits.left()?;
    Err(failure)
}

fn connect_failure(error: &io::Error) -> Failure {
    match error.kind() {
        io::ErrorKind::NetworkUnreachable | io::ErrorKind::NetworkDown => Failure::Offline,
        _ => Failure::Unreachable,
    }
}

fn io_failure(error: &io::Error) -> Failure {
    use io::ErrorKind as Kind;
    if let Some(error) = error.get_ref().and_then(|error| error.downcast_ref()) {
        return tls_failure(error);
    }
    match error.kind() {
        // A socket says either when its time is over.
        Kind::TimedOut | Kind::WouldBlock => Failure::Timeout,
        Kind::NetworkUnreachable | Kind::NetworkDown => Failure::Offline,
        _ => Failure::ConnectionLost,
    }
}

fn tls_failure(error: &rustls::Error) -> Failure {
    use CertificateError as Bad;
    match error {
        rustls::Error::InvalidCertificate(Bad::UnknownIssuer) => Failure::UnknownIssuer,
        rustls::Error::InvalidCertificate(
            Bad::Expired
            | Bad::ExpiredContext { .. }
            | Bad::NotValidYet
            | Bad::NotValidYetContext { .. },
        ) => Failure::Expired,
        _ => Failure::HandshakeFailed,
    }
}

/// A socket, or TLS over one.
struct Open<S> {
    stream: S,
    limits: Limits,
}

trait Socket: Read + Write {
    fn socket(&self) -> &TcpStream;
}

impl Socket for TcpStream {
    fn socket(&self) -> &TcpStream {
        self
    }
}

impl Socket for StreamOwned<ClientConnection, TcpStream> {
    fn socket(&self) -> &TcpStream {
        &self.sock
    }
}

impl<S: Socket> Open<S> {
    fn limit(&self) -> Result<(), Failure> {
        let left = Some(self.limits.left()?);
        let socket = self.stream.socket();
        socket
            .set_read_timeout(left)
            .and_then(|()| socket.set_write_timeout(left))
            .map_err(|error| io_failure(&error))
    }
}

impl<S: Socket> Connection for Open<S> {
    fn read(&mut self, bytes: &mut [u8]) -> Result<usize, Failure> {
        loop {
            self.limit()?;
            match self.stream.read(bytes) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(io_failure(&error)),
                Ok(count) => return Ok(count),
            }
        }
    }

    fn write(&mut self, mut bytes: &[u8]) -> Result<(), Failure> {
        while !bytes.is_empty() {
            self.limit()?;
            match self.stream.write(bytes) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(io_failure(&error)),
                Ok(0) => return Err(Failure::ConnectionLost),
                Ok(count) => bytes = &bytes[count..],
            }
        }
        self.limit()?;
        self.stream.flush().map_err(|error| io_failure(&error))
    }
}
