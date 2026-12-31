//! Connections that a job opens, with TLS or without.
//!
//! Every operation is tried at once and waits in the reactor when the system
//! would block, so a job that waits for a server holds no thread. The protocol
//! of the answers is in `platform/Tcp.roc`.

use crate::blocking;
use crate::calls::{Call, NOT_IN_A_TASK, done};
use crate::clock;
use crate::handles::table::KindTable;
use crate::handles::token::Token;
use crate::handles::{self, exclusive, slot::Destroy};
use crate::incoming::{Incoming, Line, MOST_LINE, PIECE};
use crate::job::{Stopped, WakeCause};
use crate::lock;
use crate::reactor::{Ready, wait_for};
use crate::requests::Facts;
use roc_gui_reactor::time::Deadline;
use roc_gui_wire::reader::Reader;
use rustls::pki_types::pem::{PemObject, SectionKind};
use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{CertificateError, ClientConfig, ClientConnection, RootCertStore};
use socket2::{Domain, Protocol, SockRef, Socket, Type};
use std::ffi::CString;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::os::fd::AsFd;
use std::sync::atomic::Ordering;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

/// Connections of the process, and of one job.
const MOST: u32 = 256;

/// The most bytes that one read answers.
const MOST_READ: usize = 1 << 20;

const MOST_ROOTS: usize = 64;
const MOST_ROOT_BYTES: usize = 1 << 20;

const CLOSED: u8 = 72;

static CONNECTIONS: LazyLock<Arc<KindTable<Handle>>> =
    LazyLock::new(|| handles::register(exclusive(24, MOST, MOST)));

pub(crate) fn register() {
    LazyLock::force(&CONNECTIONS);
}

type Shared = Arc<Mutex<Connection>>;

/// The slot is taken before the connection is tried.
struct Handle(Shared);

impl Destroy for Handle {
    fn destroy(self: Box<Self>) {
        lock(&self.0).close();
    }
}

#[derive(Default)]
struct Connection {
    stream: Option<Arc<TcpStream>>,
    tls: Option<Box<ClientConnection>>,
    incoming: Incoming,
    /// The server has sent its last byte.
    ended: bool,
    /// Part of a write may be missing, so the server must not take what it has
    /// for whole.
    torn: bool,
    /// How long one wait may take.
    patience: Option<Duration>,
}

impl Connection {
    fn close(&mut self) {
        let Some(stream) = self.stream.take() else {
            return;
        };
        if self.torn {
            // Closing now resets the connection.
            let _ = SockRef::from(&*stream).set_linger(Some(Duration::ZERO));
        } else if let Some(tls) = &mut self.tls {
            tls.send_close_notify();
            let _ = tls.write_tls(&mut &*stream);
        }
        self.tls = None;
        self.incoming = Incoming::default();
    }

    fn stream(&self) -> io::Result<Arc<TcpStream>> {
        self.stream
            .clone()
            .ok_or(io::ErrorKind::NotConnected.into())
    }

    /// Read once what is there. Zero is the end.
    fn try_read(&mut self) -> io::Result<usize> {
        let stream = self.stream()?;
        let mut bytes = vec![0; PIECE];
        let Some(tls) = &mut self.tls else {
            let count = (&*stream).read(&mut bytes)?;
            self.incoming.push(&bytes[..count]);
            return Ok(count);
        };
        loop {
            match tls.reader().read(&mut bytes) {
                Ok(count) => {
                    self.incoming.push(&bytes[..count]);
                    return Ok(count);
                }
                // The end came without a word from the server.
                Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(0),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(error) => return Err(error),
            }
            tls.read_tls(&mut &*stream)?;
            tls.process_new_packets().map_err(io::Error::other)?;
        }
    }

    /// Write what fits, and answer how much of `bytes` that is.
    fn try_write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let stream = self.stream()?;
        let Some(tls) = &mut self.tls else {
            return (&*stream).write(bytes);
        };
        while tls.wants_write() {
            tls.write_tls(&mut &*stream)?;
        }
        let count = tls.writer().write(bytes)?;
        match tls.write_tls(&mut &*stream) {
            Err(error) if error.kind() != io::ErrorKind::WouldBlock => Err(error),
            _ => Ok(count),
        }
    }

    fn try_flush(&mut self) -> io::Result<()> {
        let stream = self.stream()?;
        if let Some(tls) = &mut self.tls {
            while tls.wants_write() {
                tls.write_tls(&mut &*stream)?;
            }
        }
        Ok(())
    }
}

/// Do `operation` until it no longer blocks. `None` is a deadline that passed.
fn until_done<R>(
    shared: &Shared,
    ready: Ready,
    deadline: Option<Deadline>,
    mut operation: impl FnMut(&mut Connection) -> io::Result<R>,
) -> Result<io::Result<Option<R>>, Stopped> {
    loop {
        let stream = {
            let mut connection = lock(shared);
            match operation(&mut connection) {
                Ok(result) => return Ok(Ok(Some(result))),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) if error.kind() != io::ErrorKind::WouldBlock => return Ok(Err(error)),
                Err(_) => match connection.stream() {
                    Ok(stream) => stream,
                    Err(error) => return Ok(Err(error)),
                },
            }
        };
        match wait_for(&[(stream.as_fd(), ready)], deadline)? {
            Ok(WakeCause::Deadline) => return Ok(Ok(None)),
            Ok(_) => {}
            Err(error) => return Ok(Err(error)),
        }
    }
}

fn numbered(tag: u8, number: u64) -> Vec<u8> {
    let mut answer = vec![tag];
    answer.extend_from_slice(&number.to_le_bytes());
    answer
}

fn coded(tag: u8, kind: u8, code: i32) -> Vec<u8> {
    let mut answer = vec![tag, kind];
    answer.extend_from_slice(&code.to_le_bytes());
    answer
}

/// Why a connection failed, in the numbers of `connect`.
fn connect_failure(error: &io::Error) -> Vec<u8> {
    match error.raw_os_error() {
        Some(libc::ECONNREFUSED) => vec![65],
        Some(libc::ENETUNREACH | libc::EHOSTUNREACH | libc::ENETDOWN | libc::EHOSTDOWN) => vec![66],
        Some(libc::ETIMEDOUT) => vec![67],
        code => coded(69, 1, code.unwrap_or(0)),
    }
}

fn io_failure(error: &io::Error) -> Vec<u8> {
    if let Some(tls) = error.get_ref().and_then(|error| error.downcast_ref()) {
        return coded(77, 3, tls_code(tls));
    }
    match error.raw_os_error() {
        Some(libc::ECONNRESET | libc::ECONNABORTED) => vec![74],
        Some(libc::EPIPE) => vec![CLOSED],
        Some(libc::ETIMEDOUT) => vec![75],
        Some(code) => coded(77, 1, code),
        None => vec![48],
    }
}

/// The number of the alert, which is what TLS has for a failure.
fn tls_code(error: &rustls::Error) -> i32 {
    match error {
        rustls::Error::AlertReceived(alert) => u8::from(*alert).into(),
        _ => 0,
    }
}

fn tls_failure(error: &io::Error) -> Vec<u8> {
    let Some(error) = error.get_ref().and_then(|error| error.downcast_ref()) else {
        return connect_failure(error);
    };
    use CertificateError as Bad;
    let kind = match error {
        rustls::Error::InvalidCertificate(bad) => match bad {
            Bad::UnknownIssuer => 1,
            Bad::Expired
            | Bad::ExpiredContext { .. }
            | Bad::NotValidYet
            | Bad::NotValidYetContext { .. } => 2,
            Bad::NotValidForName | Bad::NotValidForNameContext { .. } => 3,
            _ => 5,
        },
        _ => 5,
    };
    coded(79, kind, if kind == 5 { tls_code(error) } else { 0 })
}

struct Request<'a> {
    host: &'a str,
    port: u16,
    connect: Duration,
    patience: Option<Duration>,
    security: Security<'a>,
}

enum Security<'a> {
    Plain,
    System,
    SystemAnd(&'a [u8]),
}

impl<'a> Request<'a> {
    fn decode(bytes: &'a [u8]) -> Result<Self, String> {
        let mut reader = Reader::new(bytes);
        let port = reader.u16()?;
        let connect = Duration::from_millis(reader.u32()?.into());
        let is_limited = reader.u8()? == 1;
        let patience = Duration::from_millis(reader.u32()?.into());
        let host = reader.string()?;
        let security = match reader.u8()? {
            0 => Security::Plain,
            1 => Security::System,
            2 => {
                let length = reader.u32()? as usize;
                Security::SystemAnd(reader.raw(length)?)
            }
            form => return Err(format!("unknown security {form} of a connection")),
        };
        if !reader.done() {
            return Err("a connection request has bytes after its end".into());
        }
        Ok(Self {
            host,
            port,
            connect,
            patience: is_limited.then_some(patience),
            security,
        })
    }
}

/// Every address of a host, or the resolver's number for why it has none. This
/// blocks.
fn resolve(host: &str, port: u16) -> Result<Vec<SocketAddr>, i32> {
    if let Ok(address) = host.parse::<IpAddr>() {
        return Ok(vec![SocketAddr::new(address, port)]);
    }
    let name = CString::new(host).map_err(|_| libc::EAI_NONAME)?;
    let mut found = std::ptr::null_mut();
    // SAFETY: the hints are whole, and the list is freed below, once.
    unsafe {
        let mut hints: libc::addrinfo = std::mem::zeroed();
        hints.ai_socktype = libc::SOCK_STREAM;
        let status = libc::getaddrinfo(name.as_ptr(), std::ptr::null(), &hints, &mut found);
        if status != 0 {
            return Err(status);
        }
        let mut addresses = Vec::new();
        let mut next = found;
        while let Some(entry) = next.as_ref() {
            match entry.ai_family {
                libc::AF_INET => {
                    let address = &*entry.ai_addr.cast::<libc::sockaddr_in>();
                    let ip = Ipv4Addr::from(u32::from_be(address.sin_addr.s_addr));
                    addresses.push(SocketAddr::new(ip.into(), port));
                }
                libc::AF_INET6 => {
                    let address = &*entry.ai_addr.cast::<libc::sockaddr_in6>();
                    let ip = Ipv6Addr::from(address.sin6_addr.s6_addr);
                    let scope = address.sin6_scope_id;
                    addresses.push(std::net::SocketAddrV6::new(ip, port, 0, scope).into());
                }
                _ => {}
            }
            next = entry.ai_next;
        }
        libc::freeaddrinfo(found);
        Ok(addresses)
    }
}

/// `None` when the deadline passed.
fn connect_to(
    address: SocketAddr,
    deadline: Deadline,
) -> Result<io::Result<Option<TcpStream>>, Stopped> {
    let begun = || {
        let socket = Socket::new(
            Domain::for_address(address),
            Type::STREAM,
            Some(Protocol::TCP),
        )?;
        socket.set_nonblocking(true)?;
        socket.set_tcp_nodelay(true)?;
        match socket.connect(&address.into()) {
            Err(error) if error.raw_os_error() != Some(libc::EINPROGRESS) => Err(error),
            _ => Ok(socket),
        }
    };
    let socket = match begun() {
        Ok(socket) => socket,
        Err(error) => return Ok(Err(error)),
    };
    let waited = wait_for(&[(socket.as_fd(), Ready::Write)], Some(deadline))?;
    Ok(match waited {
        Ok(WakeCause::Deadline) => Ok(None),
        Ok(_) => match socket.take_error() {
            Ok(None) => Ok(Some(socket.into())),
            Ok(Some(error)) | Err(error) => Err(error),
        },
        Err(error) => Err(error),
    })
}

/// Certificates in PEM text, or `None` when it has anything else.
fn own_roots(pem: &[u8]) -> Option<Vec<CertificateDer<'static>>> {
    if pem.len() > MOST_ROOT_BYTES {
        return None;
    }
    let mut roots = Vec::new();
    for section in <(SectionKind, Vec<u8>)>::pem_slice_iter(pem) {
        let (SectionKind::Certificate, der) = section.ok()? else {
            return None;
        };
        roots.push(CertificateDer::from(der));
    }
    (1..=MOST_ROOTS).contains(&roots.len()).then_some(roots)
}

/// Who may vouch for a server. `None` when `more` can't be used. This reads
/// files the first time.
fn trust(more: Option<Vec<CertificateDer<'static>>>) -> Option<Arc<ClientConfig>> {
    static SYSTEM: LazyLock<RootCertStore> = LazyLock::new(|| {
        let mut roots = RootCertStore::empty();
        roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
        roots
    });
    static ALONE: LazyLock<Arc<ClientConfig>> = LazyLock::new(|| configured(SYSTEM.clone()));
    let Some(more) = more else {
        return Some(ALONE.clone());
    };
    let mut roots = SYSTEM.clone();
    for root in more {
        roots.add(root).ok()?;
    }
    Some(configured(roots))
}

#[expect(
    deprecated,
    reason = "the provider that is not needs a C library of its own to link"
)]
fn configured(roots: RootCertStore) -> Arc<ClientConfig> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("the provider has every default version")
        .with_root_certificates(roots)
        .with_no_client_auth();
    Arc::new(config)
}

impl Call<'_> {
    /// Open a connection. The outer error is a sentence about a malformed
    /// request.
    pub fn tcp_connect(&self, bytes: &[u8]) -> Result<Result<Vec<u8>, String>, Stopped> {
        if self.is_preparing() {
            return Ok(Ok(vec![NOT_IN_A_TASK]));
        }
        let request = match Request::decode(bytes) {
            Ok(request) => request,
            Err(error) => return Ok(Err(error)),
        };
        if request.host.is_empty() || request.port == 0 {
            return Ok(Ok(vec![70]));
        }
        if !self
            .attempt
            .central
            .grants
            .allows(request.host, request.port)
        {
            return Ok(Ok(vec![253]));
        }
        if matches!(self.attempt.central.facts, Facts::Fixed { tcp: false, .. }) {
            return Ok(Ok(coded(69, 0, 0)));
        }
        let shared = Shared::default();
        let handle = Handle(shared.clone());
        let Some(token) = self.attempt.instance.mint(&CONNECTIONS, handle) else {
            return Ok(Ok(numbered(68, MOST.into())));
        };
        let refused = connect(&shared, &request)?;
        Ok(Ok(match refused {
            None => done(&token.0.to_le_bytes()),
            Some(answer) => {
                self.drop_handle(token);
                answer
            }
        }))
    }

    /// Close a handle that the program never got.
    pub(crate) fn drop_handle(&self, token: Token) {
        // The box starts with its count.
        handles::drop_box(handles::boxed(token).addr() - size_of::<u64>());
    }

    /// A connection is closed for a job whose grant the person took back.
    fn connection(&self, token: u64) -> Option<Shared> {
        if self
            .attempt
            .central
            .grants
            .withdrawn
            .tcp
            .load(Ordering::Relaxed)
        {
            return None;
        }
        CONNECTIONS
            .with(Token(token), &self.owned(), |handle| handle.0.clone())
            .ok()
    }

    pub fn tcp_read(&self, token: u64, most: u64) -> Result<Vec<u8>, Stopped> {
        if self.is_preparing() {
            return Ok(vec![NOT_IN_A_TASK]);
        }
        let Some(shared) = self.connection(token) else {
            return Ok(vec![48]);
        };
        let most = usize::try_from(most).unwrap_or(MOST_READ).min(MOST_READ);
        if most == 0 {
            return Ok(done(&[]));
        }
        loop {
            let ready = {
                let mut connection = lock(&shared);
                match connection.incoming.is_empty() {
                    false => Some(connection.incoming.take(most)),
                    true => None,
                }
            };
            if let Some(bytes) = ready {
                return Ok(done(&bytes));
            }
            if let Some(answer) = more(&shared)? {
                return Ok(answer);
            }
        }
    }

    pub fn tcp_line(&self, token: u64) -> Result<Vec<u8>, Stopped> {
        if self.is_preparing() {
            return Ok(vec![NOT_IN_A_TASK]);
        }
        let Some(shared) = self.connection(token) else {
            return Ok(vec![48]);
        };
        loop {
            let line = lock(&shared).incoming.line();
            match line {
                Line::Whole(line) => return Ok(done(&line)),
                Line::TooLong => return Ok(numbered(76, MOST_LINE as u64)),
                Line::Open => {}
            }
            if let Some(answer) = more(&shared)? {
                let mut connection = lock(&shared);
                if answer == [CLOSED] && !connection.incoming.is_empty() {
                    let mut unended = vec![78];
                    unended.extend(connection.incoming.take(usize::MAX));
                    return Ok(unended);
                }
                return Ok(answer);
            }
        }
    }

    pub fn tcp_write(&self, token: u64, bytes: &[u8]) -> Result<Vec<u8>, Stopped> {
        if self.is_preparing() {
            return Ok(vec![NOT_IN_A_TASK]);
        }
        let Some(shared) = self.connection(token) else {
            return Ok(vec![48]);
        };
        let patience = {
            let mut connection = lock(&shared);
            if connection.stream.is_none() {
                return Ok(vec![48]);
            }
            connection.torn = !bytes.is_empty();
            connection.patience
        };
        let mut written = 0;
        loop {
            let deadline = patience.map(clock::after);
            let step = if written < bytes.len() {
                let piece = &bytes[written..bytes.len().min(written + PIECE)];
                until_done(&shared, Ready::Write, deadline, |connection| {
                    connection.try_write(piece)
                })?
            } else {
                let flushed = until_done(&shared, Ready::Write, deadline, Connection::try_flush)?;
                if let Ok(Some(())) = flushed {
                    lock(&shared).torn = false;
                    return Ok(done(&[]));
                }
                flushed.map(|done| done.map(|()| 0))
            };
            let answer = match step {
                Ok(Some(count)) => {
                    written += count;
                    continue;
                }
                Ok(None) => vec![75],
                Err(error) => io_failure(&error),
            };
            // Nobody knows how much of it the server has.
            lock(&shared).close();
            return Ok(answer);
        }
    }

    pub fn tcp_close(&self, token: u64) -> u8 {
        if self.is_preparing() {
            return NOT_IN_A_TASK;
        }
        let Some(shared) = self.connection(token) else {
            return 48;
        };
        lock(&shared).close();
        0
    }
}

/// Wait for more bytes. Answers what to tell the program when none come.
fn more(shared: &Shared) -> Result<Option<Vec<u8>>, Stopped> {
    let patience = {
        let connection = lock(shared);
        if connection.stream.is_none() {
            return Ok(Some(vec![48]));
        }
        if connection.ended {
            return Ok(Some(vec![CLOSED]));
        }
        connection.patience
    };
    let deadline = patience.map(clock::after);
    let read = until_done(shared, Ready::Read, deadline, Connection::try_read)?;
    Ok(match read {
        Ok(Some(0)) => {
            lock(shared).ended = true;
            Some(vec![CLOSED])
        }
        Ok(Some(_)) => None,
        Ok(None) => Some(vec![75]),
        Err(error) => Some(io_failure(&error)),
    })
}

/// Connect, and answer why that failed.
fn connect(shared: &Shared, request: &Request<'_>) -> Result<Option<Vec<u8>>, Stopped> {
    let deadline = clock::after(request.connect);
    let secure = !matches!(request.security, Security::Plain);
    let roots = match request.security {
        Security::SystemAnd(pem) => match own_roots(pem) {
            Some(roots) => Some(roots),
            None => return Ok(Some(coded(79, 4, 0))),
        },
        _ => None,
    };
    let (host, port) = (request.host.to_owned(), request.port);
    let found = blocking::run_until(Some(deadline), move || {
        (resolve(&host, port), secure.then(|| trust(roots)))
    })?;
    let Some((addresses, trusted)) = found else {
        return Ok(Some(vec![67]));
    };
    let addresses = match addresses {
        Ok(addresses) => addresses,
        Err(libc::EAI_NONAME) => return Ok(Some(vec![64])),
        #[cfg(target_os = "linux")]
        Err(libc::EAI_NODATA) => return Ok(Some(vec![64])),
        Err(code) => return Ok(Some(coded(69, 2, code))),
    };
    let trusted = match trusted {
        Some(None) => return Ok(Some(coded(79, 4, 0))),
        Some(Some(trusted)) => Some(trusted),
        None => None,
    };
    let mut failure = vec![64];
    let mut stream = None;
    let mut left = addresses.len() as u32;
    for address in addresses {
        // One address that never answers leaves time for the others.
        let rest = Duration::from_nanos(deadline.0.0.saturating_sub(clock::now().0));
        match connect_to(address, clock::after(rest / left))? {
            Ok(Some(connected)) => {
                stream = Some(connected);
                break;
            }
            Ok(None) => failure = vec![67],
            Err(error) => failure = connect_failure(&error),
        }
        left -= 1;
    }
    let Some(stream) = stream else {
        return Ok(Some(failure));
    };
    {
        let mut connection = lock(shared);
        connection.stream = Some(Arc::new(stream));
        connection.patience = request.patience;
    }
    let Some(trusted) = trusted else {
        return Ok(None);
    };
    let Ok(name) = ServerName::try_from(request.host.to_owned()) else {
        return Ok(Some(vec![70]));
    };
    let tls = match ClientConnection::new(trusted, name) {
        Ok(tls) => tls,
        Err(error) => return Ok(Some(coded(79, 5, tls_code(&error)))),
    };
    lock(shared).tls = Some(Box::new(tls));
    let answer = match shake_hands(shared, deadline)? {
        Ok(Some(())) => return Ok(None),
        Ok(None) => vec![67],
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => coded(79, 5, 0),
        Err(error) => tls_failure(&error),
    };
    Ok(Some(answer))
}

fn shake_hands(shared: &Shared, deadline: Deadline) -> Result<io::Result<Option<()>>, Stopped> {
    loop {
        match until_done(shared, Ready::Write, Some(deadline), Connection::try_flush)? {
            Ok(Some(())) => {}
            other => return Ok(other),
        }
        let step = until_done(shared, Ready::Read, Some(deadline), |connection| {
            let stream = connection.stream()?;
            let tls = connection.tls.as_mut().expect("it shakes hands");
            if !tls.is_handshaking() {
                return Ok(true);
            }
            if tls.read_tls(&mut &*stream)? == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            if let Err(error) = tls.process_new_packets() {
                // Tell the server why.
                let _ = tls.write_tls(&mut &*stream);
                return Err(io::Error::other(error));
            }
            Ok(false)
        })?;
        match step {
            Ok(Some(true)) => return Ok(Ok(Some(()))),
            Ok(Some(false)) => {}
            Ok(None) => return Ok(Ok(None)),
            Err(error) => return Ok(Err(error)),
        }
    }
}
