//! Jobs that talk to a server and run programs.
#![cfg(unix)]

use roc_gui_handles::token::Token;
use roc_gui_observe::Recorder;
use roc_gui_wire::batch::{Call as Request, Effect};
use roc_gui_wire::reader::put_str;
use roc_gui_workers::calls::in_job;
use roc_gui_workers::grants::{Endpoint, Grants};
use roc_gui_workers::handles;
use roc_gui_workers::job::whole;
use roc_gui_workers::pool::Pool;
use roc_gui_workers::requests::{Entries, Facts, KINDS, Workers};
use roc_gui_workers::service::{Answer, Outbox, Services};
use std::ffi::c_void;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::os::fd::AsRawFd;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

type Code = Box<dyn Fn() -> Vec<u8> + Send + Sync>;

struct Program(Code);

impl Entries for Program {
    fn work(&self, _: &[u8], _: &[Token]) -> Vec<u8> {
        [&0_u32.to_le_bytes()[..], &(self.0)()].concat()
    }

    fn prepare(&self, _: &[u8], _: &[Token]) -> (bool, *mut c_void) {
        unreachable!("no task here has a preparation")
    }

    unsafe fn ask(&self, _: *mut c_void, _: &[u8], _: &[Token]) -> (*mut c_void, Vec<u8>) {
        unreachable!("no task here has a preparation")
    }
}

/// Handles belong to the process, so one test runs at a time.
fn turn() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One request, whose job runs `code`.
struct Job {
    services: Services,
    workers: Rc<Workers>,
    woken: Receiver<()>,
}

impl Job {
    fn start(code: impl Fn() -> Vec<u8> + Send + Sync + 'static) -> Self {
        let (wake, woken) = channel();
        let outbox = Outbox::new(move || {
            let _ = wake.send(());
        });
        let mut services = Services::new(outbox.clone());
        let programs = ["/bin/sh", "/no/such/program", "/etc/passwd"];
        let grants = Grants {
            workers: true,
            tcp: vec![Endpoint::Any],
            programs: programs.map(String::from).to_vec(),
            ..Grants::default()
        };
        let workers = Rc::new(Workers::new(
            Arc::new(Pool::start(1).unwrap()),
            Box::new(Program(Box::new(code))),
            grants,
            Facts::System,
            outbox,
            Recorder::off(),
        ));
        services.add(&KINDS, workers.clone());
        let mut body = Vec::new();
        put_str(&mut body, "code");
        // No input, handles, timeout, memory limit or preparation.
        body.extend([0; 16]);
        body.extend([1, 1, 0]);
        let call = Request {
            kind: 8,
            body,
            handles: Vec::new(),
            progress_ms: 0,
        };
        let request = Effect::Request { id: 1, call };
        services.perform(request).unwrap();
        Self {
            services,
            workers,
            woken,
        }
    }

    fn answer(&mut self, patience: Duration) -> Option<Answer> {
        match self.woken.recv_timeout(patience) {
            Ok(()) => self.services.take().pop(),
            Err(RecvTimeoutError::Timeout) => None,
            Err(error) => panic!("{error}"),
        }
    }

    fn stop(mut self) {
        self.services.perform(Effect::Cancel { id: 1 }).unwrap();
        self.close();
    }

    /// Nothing that the job opened is left.
    fn close(self) {
        self.workers.close();
        assert_eq!(handles::settle(Duration::from_secs(5)), []);
    }
}

/// Run `code` in a job to its end.
fn run(code: impl Fn() -> Vec<u8> + Send + Sync + 'static) -> Vec<u8> {
    let mut job = Job::start(code);
    let answer = job.answer(Duration::from_secs(20)).expect("the job ends");
    assert_eq!(answer.tag, 10, "the job failed: {:?}", answer.body);
    let body = answer.body[4..].to_vec();
    job.close();
    body
}

// -- Files --

/// A file that the job has built, behind its box.
fn build(bytes: &[u8]) -> Token {
    let file = in_job(|call| Ok(call.mint())).unwrap().unwrap();
    in_job(|call| Ok(call.open(file.0, Vec::new(), Vec::new())));
    in_job(|call| Ok(call.append(file.0, bytes)));
    assert_eq!(in_job(|call| Ok(call.finish(file.0))), Some(0));
    file
}

/// Roc frees the box of a handle.
fn free(token: Token) {
    let start = handles::boxed(token).addr() - 8;
    whole(|| handles::drop_box(start));
}

/// Whether so few handles are open soon. The job calls nothing for that.
fn soon_open(most: u32) -> bool {
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        let open: u32 = handles::open().iter().map(|(_, count)| count).sum();
        if open <= most {
            return true;
        }
        if Instant::now() > until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn a_job_gives_up_each_file_when_it_drops_it() {
    let _turn = turn();
    run(|| {
        // More than one job may have at once.
        for _ in 0..5_000 {
            free(build(b"some text"));
        }
        in_job(|call| Ok(call.clock_monotonic()));
        assert!(soon_open(0));
        Vec::new()
    });
}

#[test]
fn what_a_job_asked_for_outlives_the_boxes() {
    let _turn = turn();
    run(|| {
        for by in [1, 2] {
            let file = build(b"some text");
            let builder = in_job(|call| Ok(call.mint())).unwrap().unwrap();
            in_job(|call| Ok(call.open(builder.0, Vec::new(), Vec::new())));
            let asked = in_job(|call| Ok(call.ask_append(builder.0, file.0, 0, 9)));
            assert_eq!(asked, Some(0));
            free(file);
            if by == 2 {
                free(builder);
                // Another call may come in between.
                in_job(|call| Ok(call.clock_monotonic()));
            }
            assert_eq!(in_job(|call| call.wait_read()), Some(Ok(0)));
            if by == 1 {
                assert_eq!(in_job(|call| Ok(call.finish(builder.0))), Some(0));
                assert_eq!(in_job(|call| Ok(call.size(builder.0))), Some(Some(9)));
                let asked = in_job(|call| Ok(call.ask_read(builder.0, 5, 4)));
                assert_eq!(asked, Some(0));
                free(builder);
                assert_eq!(in_job(|call| call.wait_read()), Some(Ok(0)));
                let read = in_job(|call| Ok(call.take_read())).unwrap();
                assert_eq!(read, b"text");
            }
            assert!(soon_open(0));
        }
        Vec::new()
    });
}

#[test]
fn a_job_that_waits_has_given_up_what_it_dropped() {
    let _turn = turn();
    let job = Job::start(|| {
        free(build(b"some text"));
        in_job(|call| call.sleep(60_000));
        unreachable!("nobody waits for a minute");
    });
    let begun = Instant::now();
    while handles::open().is_empty() && begun.elapsed() < Duration::from_millis(100) {}
    assert!(soon_open(0));
    job.stop();
}

// -- Connections --

/// A connection request. `security` is what follows the host.
fn to(host: &str, port: u16, io_ms: u32, security: &[u8]) -> Vec<u8> {
    let mut bytes = port.to_le_bytes().to_vec();
    bytes.extend(3_000_u32.to_le_bytes());
    bytes.push(1);
    bytes.extend(io_ms.to_le_bytes());
    put_str(&mut bytes, host);
    bytes.extend(security);
    bytes
}

fn connect(request: &[u8]) -> Vec<u8> {
    in_job(|call| call.tcp_connect(request)).unwrap().unwrap()
}

fn token(answer: &[u8]) -> u64 {
    assert_eq!((answer[0], answer.len()), (0, 9), "{answer:?}");
    u64::from_le_bytes(answer[1..].try_into().unwrap())
}

fn read(token: u64, most: u64) -> Vec<u8> {
    in_job(|call| call.tcp_read(token, most)).unwrap()
}

fn line(token: u64) -> Vec<u8> {
    in_job(|call| call.tcp_line(token)).unwrap()
}

fn write(token: u64, bytes: &[u8]) -> Vec<u8> {
    in_job(|call| call.tcp_write(token, bytes)).unwrap()
}

/// A server for one connection.
fn serve<R: Send + 'static>(
    talk: impl FnOnce(TcpStream) -> R + Send + 'static,
) -> (u16, JoinHandle<R>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || talk(listener.accept().unwrap().0));
    (port, server)
}

#[test]
fn a_job_reads_lines_and_bytes_until_the_server_ends() {
    let _turn = turn();
    let (port, server) = serve(|mut stream| {
        let mut asked = [0; 5];
        stream.read_exact(&mut asked).unwrap();
        for part in ["on", "e\r", "\ntwo\nbytes", "cut"] {
            stream.write_all(part.as_bytes()).unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }
        asked
    });
    run(move || {
        let server = token(&connect(&to("localhost", port, 5_000, &[0])));
        assert_eq!(read(server, 0), [0]);
        assert_eq!(write(server, b"hello"), [0]);
        assert_eq!(line(server), b"\0one");
        assert_eq!(line(server), b"\0two");
        assert_eq!(read(server, 5), b"\0bytes");
        assert_eq!(line(server), b"\x4ecut");
        assert_eq!(read(server, 5), [72]);
        assert_eq!(in_job(|call| Ok(call.tcp_close(server))), Some(0));
        assert_eq!(read(server, 5), [48]);
        assert_eq!(write(server, b"x"), [48]);
        Vec::new()
    });
    assert_eq!(server.join().unwrap(), *b"hello");
}

#[test]
fn a_large_write_arrives_whole_from_a_job_that_waits() {
    let _turn = turn();
    let (port, server) = serve(|mut stream| {
        std::thread::sleep(Duration::from_millis(50));
        let mut all = Vec::new();
        stream.read_to_end(&mut all).unwrap();
        all
    });
    let bytes: Vec<u8> = (0..20_000_000_u32).map(|n| (n % 251) as u8).collect();
    let sent = bytes.clone();
    run(move || {
        let server = token(&connect(&to("127.0.0.1", port, 5_000, &[0])));
        assert_eq!(write(server, &sent), [0]);
        Vec::new()
    });
    assert!(server.join().unwrap() == bytes);
}

#[test]
fn a_connection_that_fails_says_why() {
    let _turn = turn();
    let unused = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    run(move || {
        assert_eq!(connect(&to("127.0.0.1", unused, 1, &[0])), [65]);
        assert_eq!(connect(&to("", 80, 1, &[0])), [70]);
        assert_eq!(connect(&to("127.0.0.1", 0, 1, &[0])), [70]);
        let bad_roots = [&[2, 3, 0, 0, 0][..], b"abc"].concat();
        let refused = connect(&to("127.0.0.1", unused, 1, &bad_roots));
        assert_eq!(refused[..2], [79, 4]);
        let malformed = in_job(|call| call.tcp_connect(&[1, 2, 3])).unwrap();
        assert!(malformed.is_err());
        Vec::new()
    });
}

#[test]
fn a_silent_server_times_out_and_no_byte_is_lost() {
    let _turn = turn();
    let (go, gone) = channel::<()>();
    let (port, server) = serve(move |mut stream| {
        gone.recv().unwrap();
        stream.write_all(b"late").unwrap();
        stream.shutdown(Shutdown::Write).unwrap();
    });
    let go = Mutex::new(go);
    run(move || {
        let server = token(&connect(&to("127.0.0.1", port, 50, &[0])));
        assert_eq!(read(server, 9), [75]);
        go.lock().unwrap().send(()).unwrap();
        loop {
            match &read(server, 9)[..] {
                [75] => {}
                bytes => {
                    assert_eq!(bytes, b"\0late");
                    return Vec::new();
                }
            }
        }
    });
    server.join().unwrap();
}

#[test]
fn a_stopped_write_resets_the_connection() {
    let _turn = turn();
    let (started, begun) = channel();
    let (go, gone) = channel::<()>();
    let (port, server) = serve(move |mut stream| {
        let patience = Some(Duration::from_secs(5));
        stream.set_read_timeout(patience).unwrap();
        // The write is under way once a part of it is here.
        stream.read_exact(&mut [0]).unwrap();
        started.send(()).unwrap();
        gone.recv().unwrap();
        let mut all = Vec::new();
        stream.read_to_end(&mut all).map_err(|error| error.kind())
    });
    let job = Job::start(move || {
        let server = token(&connect(&to("127.0.0.1", port, 60_000, &[0])));
        write(server, &vec![1; 50_000_000]);
        unreachable!("nobody reads that much");
    });
    begun.recv().unwrap();
    job.stop();
    go.send(()).unwrap();
    // The server must not take what it has for everything.
    let read = server.join().unwrap();
    // The kernel of macOS loses a reset now and then. Its server hears nothing
    // more then, and still no end.
    let is_lost = cfg!(target_os = "macos") && read == Err(std::io::ErrorKind::WouldBlock);
    assert!(
        is_lost || read == Err(std::io::ErrorKind::ConnectionReset),
        "{read:?}"
    );
}

fn tls_server(
    certified: &rcgen::CertifiedKey<rcgen::KeyPair>,
) -> (u16, JoinHandle<std::io::Result<Vec<u8>>>) {
    #[expect(deprecated, reason = "the crate under test has the same provider")]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let key = certified.signing_key.serialize_der();
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![certified.cert.der().clone()],
            rustls::pki_types::PrivateKeyDer::Pkcs8(key.into()),
        )
        .unwrap();
    serve(move |stream| {
        let tls = rustls::ServerConnection::new(Arc::new(config)).unwrap();
        let mut tls = rustls::StreamOwned::new(tls, stream);
        let mut asked = vec![0; 200_000];
        tls.read_exact(&mut asked)?;
        tls.write_all(&asked)?;
        tls.write_all(b"\nbye\n")?;
        tls.conn.send_close_notify();
        tls.flush()?;
        Ok(asked)
    })
}

#[test]
fn a_tls_connection_carries_bytes_both_ways_and_checks_the_server() {
    let _turn = turn();
    let certified = rcgen::generate_simple_self_signed(["localhost".into()]).unwrap();
    let pem = certified.cert.pem();
    let mut trusting = vec![2];
    put_str(&mut trusting, &pem);

    let (port, server) = tls_server(&certified);
    let roots = trusting.clone();
    run(move || {
        let server = token(&connect(&to("localhost", port, 5_000, &roots)));
        assert_eq!(write(server, &vec![b'a'; 200_000]), [0]);
        assert_eq!(line(server).len(), 200_001);
        assert_eq!(line(server), b"\0bye");
        assert_eq!(line(server), [72]);
        Vec::new()
    });
    assert_eq!(server.join().unwrap().unwrap().len(), 200_000);

    // Only the system's roots, and then another name.
    for (host, security, reason) in [("localhost", vec![1], 1), ("127.0.0.1", trusting, 3)] {
        let (port, server) = tls_server(&certified);
        let refused = run(move || connect(&to(host, port, 5_000, &security)));
        assert_eq!(refused, [79, reason, 0, 0, 0, 0]);
        assert!(server.join().unwrap().is_err());
    }

    // This server does not speak TLS.
    let (port, server) = serve(|mut stream| stream.write_all(b"220 hello\r\n"));
    let refused = run(move || connect(&to("localhost", port, 5_000, &[1])));
    assert_eq!(refused[..2], [79, 5]);
    server.join().unwrap().unwrap();
}

/// The test harness ignores the signal of a broken pipe, and an application's own
/// `main` starts without that. So this runs itself again as such a program.
#[test]
fn a_server_that_has_gone_does_not_end_the_application() {
    const NAME: &str = "a_server_that_has_gone_does_not_end_the_application";
    const AGAIN: &str = "ROC_GUI_TEST_AGAIN";
    let _turn = turn();
    if std::env::var_os(AGAIN).is_none() {
        let mut again = std::process::Command::new(std::env::current_exe().unwrap());
        let ended = again.args(["--exact", NAME]).env(AGAIN, "").output();
        let ended = ended.unwrap();
        assert!(ended.status.success(), "{ended:?}");
        return;
    }
    // SAFETY: this only sets what the system does by default.
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL) };
    roc_gui_workers::net::survive_broken_pipes();
    let certified = rcgen::generate_simple_self_signed(["localhost".into()]).unwrap();
    let mut trusting = vec![2];
    put_str(&mut trusting, &certified.cert.pem());
    let (port, server) = tls_server(&certified);
    run(move || {
        let server = token(&connect(&to("localhost", port, 5_000, &trusting)));
        // The server closes after its answer to so much.
        assert_eq!(write(server, &vec![b'a'; 200_000]), [0]);
        assert_eq!(line(server).len(), 200_001);
        let failure = loop {
            match &write(server, b"more")[..] {
                [0] => std::thread::sleep(Duration::from_millis(1)),
                failure => break failure.to_vec(),
            }
        };
        assert!(matches!(failure[..], [72 | 74]), "{failure:?}");
        // A program has the signal, so that `yes | head` ends.
        assert_eq!(output(&shell("kill -s PIPE $$", 0)), ended(1, 13, "", ""));
        Vec::new()
    });
    server.join().unwrap().unwrap();
}

// -- Programs --

/// An order for the shell. `errors` is 0 for a pipe, 1 for nothing and 2 for
/// the output.
fn shell(script: &str, errors: u8) -> Vec<u8> {
    order("/bin/sh", &["-c", script], errors, &[])
}

fn order(program: &str, arguments: &[&str], errors: u8, variables: &[(&str, &str)]) -> Vec<u8> {
    let mut bytes = Vec::new();
    put_str(&mut bytes, program);
    bytes.extend([0, errors]);
    bytes.extend((arguments.len() as u32).to_le_bytes());
    for argument in arguments {
        bytes.push(0);
        put_str(&mut bytes, argument);
    }
    bytes.extend((variables.len() as u32).to_le_bytes());
    for (name, value) in variables {
        put_str(&mut bytes, name);
        put_str(&mut bytes, value);
    }
    bytes
}

fn output(order: &[u8]) -> Vec<u8> {
    in_job(|call| call.cmd_output(order)).unwrap().unwrap()
}

fn spawn(order: &[u8]) -> u64 {
    token(&in_job(|call| call.cmd_spawn(order)).unwrap().unwrap())
}

/// The answer to a program that ended.
fn ended(how: u8, code: u8, out: &str, errors: &str) -> Vec<u8> {
    let mut answer = vec![0, how, code];
    answer.extend((out.len() as u64).to_le_bytes());
    answer.extend(out.as_bytes());
    answer.extend(errors.as_bytes());
    answer
}

#[test]
fn a_program_runs_to_its_end() {
    let _turn = turn();
    run(|| {
        let both = "echo out; echo bad >&2; exit 3";
        assert_eq!(output(&shell(both, 0)), ended(0, 3, "out\n", "bad\n"));
        assert_eq!(output(&shell(both, 1)), ended(0, 3, "out\n", ""));
        assert_eq!(output(&shell(both, 2)), ended(0, 3, "out\nbad\n", ""));
        assert_eq!(output(&shell("kill -9 $$", 0)), ended(1, 9, "", ""));
        // Its input is empty, and it starts at the root.
        assert_eq!(output(&shell("cat; pwd", 0)), ended(0, 0, "/\n", ""));
        let variables = order("/bin/sh", &["-c", "echo $OWN $PATH"], 0, &[("OWN", "x y")]);
        let path = "x y /usr/bin:/bin:/usr/sbin:/sbin\n";
        assert_eq!(output(&variables), ended(0, 0, path, ""));
        // It has no file of ours but the three that every program has. The
        // fourth is the folder that the shell lists.
        let ours = std::fs::File::open("/etc/passwd").unwrap();
        // SAFETY: it makes a file that lacks the mark to close it, as a library
        // may, and closes it once.
        let files = unsafe {
            let unmarked = libc::dup(ours.as_raw_fd());
            let files = output(&shell("echo /dev/fd/*", 0));
            libc::close(unmarked);
            files
        };
        assert_eq!(
            files,
            ended(0, 0, "/dev/fd/0 /dev/fd/1 /dev/fd/2 /dev/fd/3\n", "")
        );
        Vec::new()
    });
}

#[test]
fn an_order_that_cannot_be_done_says_why() {
    let _turn = turn();
    run(|| {
        assert_eq!(output(&order("/bin/ls", &[], 0, &[])), [253]);
        assert_eq!(output(&order("/no/such/program", &[], 0, &[])), [160]);
        assert_eq!(output(&order("/etc/passwd", &[], 0, &[])), [161]);
        let nul = output(&order("/bin/sh", &["a", "b\0"], 0, &[]));
        assert_eq!(nul, [162, 1, 0, 0, 0, 0, 0, 0, 0]);
        for name in ["", "A=B", "LD_PRELOAD", "DYLD_X"] {
            assert_eq!(output(&order("/bin/sh", &[], 0, &[(name, "")])), [164]);
        }
        let much = output(&shell("yes", 0));
        assert_eq!(much[0], 166);
        assert!(in_job(|call| call.cmd_output(&[1])).unwrap().is_err());
        Vec::new()
    });
}

#[test]
fn a_job_talks_with_a_program_that_runs() {
    let _turn = turn();
    run(|| {
        let read = |program, stream| in_job(|call| call.cmd_read(program, stream)).unwrap();
        let line = |program| in_job(|call| call.cmd_line(program)).unwrap();
        let write = |program, bytes: &[u8]| in_job(|call| call.cmd_write(program, bytes)).unwrap();
        let wait = |program| in_job(|call| call.cmd_wait(program)).unwrap();

        let echo = spawn(&shell(
            "while read x; do echo \"got $x\"; done; echo end >&2",
            0,
        ));
        for word in ["one", "two"] {
            assert_eq!(write(echo, format!("{word}\n").as_bytes()), [0]);
            assert_eq!(line(echo), format!("\0got {word}").as_bytes());
        }
        assert_eq!(in_job(|call| Ok(call.cmd_close_input(echo))), Some(0));
        assert_eq!(line(echo), [48]);
        assert_eq!(read(echo, 1), b"\0end\n");
        assert_eq!(read(echo, 1), [48]);
        assert_eq!(wait(echo), [0, 0, 0]);
        assert_eq!(wait(echo), [0, 0, 0]);
        assert_eq!(write(echo, b"x"), [48]);

        // One that is gone reads nothing.
        let gone = spawn(&shell("exit 1", 1));
        assert_eq!(wait(gone), [0, 0, 1]);
        assert_eq!(write(gone, b"x"), [48]);

        let sleeper = spawn(&shell("sleep 60", 1));
        assert_eq!(in_job(|call| Ok(call.cmd_kill(sleeper))), Some(0));
        assert_eq!(wait(sleeper), [0, 1, 9]);
        Vec::new()
    });
}

#[test]
fn a_job_runs_a_limited_number_of_programs() {
    let _turn = turn();
    run(|| {
        for _ in 0..16 {
            spawn(&shell("sleep 60", 1));
        }
        let one_more = in_job(|call| call.cmd_spawn(&shell("exit", 1)));
        assert_eq!(one_more.unwrap().unwrap(), [165, 16, 0, 0, 0, 0, 0, 0, 0]);
        Vec::new()
    });
}

#[test]
fn a_job_at_its_limit_starts_a_program_for_each_that_it_gives_up() {
    let _turn = turn();
    run(|| {
        let sleeper = shell("exec sleep 60", 1);
        let mut running: Vec<_> = (0..16).map(|_| Token(spawn(&sleeper))).collect();
        for _ in 0..30 {
            free(running.remove(0));
            running.push(Token(spawn(&sleeper)));
        }
        Vec::new()
    });
}

#[test]
fn a_stopped_job_ends_its_program_and_what_that_started() {
    let _turn = turn();
    let mine = format!("6{}", std::process::id());
    let command = format!("sleep {mine} & sleep {mine}");
    let running = {
        let wanted = format!("sleep {mine}");
        move || {
            let all = std::process::Command::new("ps")
                .args(["-A", "-o", "args="])
                .output()
                .unwrap();
            let all = String::from_utf8_lossy(&all.stdout).into_owned();
            all.lines().filter(|line| line.trim() == wanted).count()
        }
    };
    let job = Job::start(move || output(&shell(&command, 0)));
    let until = Instant::now() + Duration::from_secs(10);
    while running() < 2 {
        assert!(Instant::now() < until, "the program did not start");
        std::thread::sleep(Duration::from_millis(5));
    }
    job.stop();
    while running() > 0 {
        assert!(Instant::now() < until, "a program goes on");
        std::thread::sleep(Duration::from_millis(5));
    }
}
