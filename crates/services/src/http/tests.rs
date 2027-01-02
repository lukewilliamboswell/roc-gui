//! These run against servers on this computer.

use super::dial::{Dial, Network};
use super::request::Request;
use super::stand_in::{Reply, StandIn};
use super::*;
use crate::access::tests::{origins, table};
use crate::access::{Access, Feature};
use crate::given::tests::{give, given};
use crate::page_files::page_file;
use crate::tests::{Page, call, text, with_handles};
use roc_gui_wire::batch::Call;
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::{ClientConfig, RootCertStore, ServerConfig, ServerConnection, StreamOwned};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

const MOST: u64 = 16 << 20;

struct Asked<'a> {
    method: &'a str,
    url: &'a str,
    headers: &'a [(&'a str, &'a str)],
    body: &'a str,
    timeout: u32,
    most: u64,
}

impl Default for Asked<'_> {
    fn default() -> Self {
        Self {
            method: "GET",
            url: "",
            headers: &[],
            body: "",
            timeout: 0,
            most: MOST,
        }
    }
}

impl Asked<'_> {
    fn head(&self) -> Vec<u8> {
        let mut out = [text(self.method), text(self.url)].concat();
        out.extend((self.headers.len() as u32).to_le_bytes());
        for (name, value) in self.headers {
            out.extend([text(name), text(value)].concat());
        }
        out
    }

    fn limits(&self) -> Vec<u8> {
        [
            &self.timeout.to_le_bytes()[..],
            &self.most.to_le_bytes()[..],
        ]
        .concat()
    }

    fn call(&self) -> Call {
        call(1, [self.head(), text(self.body), self.limits()].concat())
    }
}

fn get(url: &str) -> Asked<'_> {
    Asked {
        url,
        ..Asked::default()
    }
}

struct Browser {
    page: Page,
    web: Rc<Web>,
    access: Arc<Access>,
}

fn browser(granted: &[(bool, &str, u16)], dial: Arc<dyn Dial>) -> Browser {
    let page = Page::new();
    let access = Access::decode(&table(&[(1, origins(granted))])).unwrap();
    let access = Arc::new(access);
    let web = Rc::new(Web::new(access.clone(), dial, page.outbox.clone()));
    page.add(&KINDS, web.clone());
    Browser { page, web, access }
}

fn plain(port: u16) -> Browser {
    browser(&[(false, "127.0.0.1", port)], Arc::new(Network::default()))
}

/// What an answer holds.
#[derive(Debug, PartialEq)]
struct Got {
    status: u16,
    headers: Vec<(String, String)>,
    name: String,
    mime: String,
    body: Vec<u8>,
}

impl Browser {
    fn ask(&self, asked: &Asked<'_>) -> Result<Got, (u16, Vec<u8>)> {
        self.send(asked.call())
    }

    fn send(&self, call: Call) -> Result<Got, (u16, Vec<u8>)> {
        let (tag, record, handles) = self.page.answer(1, call);
        if tag != RESPONSE {
            return Err((tag, record));
        }
        let mut reader = roc_gui_wire::reader::Reader::new(&record);
        let status = reader.u16().unwrap();
        let count = reader.u32().unwrap();
        let headers = (0..count)
            .map(|_| (reader.str().unwrap(), reader.str().unwrap()))
            .collect();
        let size = reader.u64().unwrap();
        let (name, mime) = (reader.str().unwrap(), reader.str().unwrap());
        assert!(reader.done());
        let body = page_file(handles.give()[0]).unwrap().read().unwrap();
        assert_eq!(size, body.len() as u64);
        Ok(Got {
            status,
            headers,
            name,
            mime,
            body,
        })
    }
}

fn failed(class: u8) -> Result<Got, (u16, Vec<u8>)> {
    Err((FAILED, vec![class]))
}

/// Read one request: its head, and as many bytes as it says.
fn read_request(stream: &mut impl Read) -> String {
    let mut bytes = Vec::new();
    let mut piece = [0; 4096];
    loop {
        let text = String::from_utf8_lossy(&bytes).into_owned();
        if let Some((head, body)) = text.split_once("\r\n\r\n") {
            let len = head.lines().find_map(|line| {
                let (name, value) = line.split_once(": ")?;
                (name == "Content-Length").then(|| value.parse::<usize>().unwrap())
            });
            if body.len() >= len.unwrap_or(0) {
                return text;
            }
        }
        match stream.read(&mut piece) {
            Ok(count) if count > 0 => bytes.extend(&piece[..count]),
            _ => return text,
        }
    }
}

/// A server that gives these answers, one to a connection, and then says what
/// it was asked.
fn serve(answers: Vec<String>) -> (u16, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let answers: Vec<String> = answers
        .into_iter()
        .map(|answer| answer.replace("PORT", &port.to_string()))
        .collect();
    let thread = std::thread::spawn(move || {
        let serve = |answer: String| {
            let mut stream = listener.accept().unwrap().0;
            let request = read_request(&mut stream);
            let _ = stream.write_all(answer.as_bytes());
            let _ = stream.shutdown(Shutdown::Write);
            // Keep what was sent from being thrown away.
            let _ = stream.read(&mut [0; 64]);
            request
        };
        answers.into_iter().map(serve).collect()
    });
    (port, thread)
}

fn one(answer: &str) -> (u16, JoinHandle<Vec<String>>) {
    serve(vec![answer.to_owned()])
}

#[test]
fn a_response_comes_with_its_body_in_a_file() {
    let (port, server) = one(
        "HTTP/1.1 201 Made\r\nX-Two: 2\r\nContent-Type: text/csv\r\nx-one: 1\r\nContent-Length: 3\r\n\r\na,b more",
    );
    let url = format!("http://127.0.0.1:{port}/a%20b/data%2Fx.csv?q=1#part");
    let got = plain(port).ask(&Asked {
        method: "POST",
        headers: &[("X-Mine", "yes")],
        body: "hello",
        ..get(&url)
    });
    let header = |name: &str, value: &str| (name.to_owned(), value.to_owned());
    let wanted = Got {
        status: 201,
        headers: vec![
            header("content-length", "3"),
            header("content-type", "text/csv"),
            header("x-one", "1"),
            header("x-two", "2"),
        ],
        name: "data_x.csv".into(),
        mime: "text/csv".into(),
        body: b"a,b".to_vec(),
    };
    assert_eq!(got, Ok(wanted));
    let request = &server.join().unwrap()[0];
    assert!(request.starts_with("POST /a%20b/data%2Fx.csv?q=1 HTTP/1.1\r\n"));
    assert!(request.contains(&format!("\r\nHost: 127.0.0.1:{port}\r\n")));
    assert!(request.contains("\r\nX-Mine: yes\r\n"));
    assert!(request.ends_with("Content-Length: 5\r\n\r\nhello"));
}

#[test]
fn a_body_ends_as_the_server_says() {
    let chunked = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n";
    let body = |answer: String| {
        let (port, _server) = one(&answer);
        let got = plain(port).ask(&get(&format!("http://127.0.0.1:{port}/")));
        got.map(|got| String::from_utf8(got.body).unwrap())
    };
    let good = |text: &str| Ok(text.to_owned());
    assert_eq!(
        body(format!("{chunked}3;x=y\r\nabc\r\n2\r\nde\r\n0\r\n\r\n")),
        good("abcde")
    );
    assert_eq!(
        body("HTTP/1.0 200 OK\r\n\r\nto the end".into()),
        good("to the end")
    );
    assert_eq!(
        body("HTTP/1.1 204 None\r\nContent-Length: 5\r\n\r\n".into()),
        good("")
    );
    assert_eq!(
        body("HTTP/1.1 100 Go on\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\nx".into()),
        good("x")
    );
    let lost = Err((FAILED, vec![6]));
    assert_eq!(body(format!("{chunked}5\r\nabc")), lost);
    assert_eq!(body(format!("{chunked}3\r\nabc\r\n")), lost);
    assert_eq!(
        body("HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nabc".into()),
        lost
    );
    assert_eq!(body("HTTP/1.1 200 OK\r\nX: ".into()), lost);
    assert_eq!(body(String::new()), lost);
    let mut malformed = vec![14];
    malformed.extend(1i64.to_le_bytes());
    malformed.extend(text("http"));
    for bad in [
        "SSH-2.0-OpenSSH\r\n\r\n".to_owned(),
        format!("{chunked}zz\r\n"),
        format!("{chunked}+3\r\nabc\r\n0\r\n\r\n"),
        format!("{chunked}11111111111111111\r\n"),
        format!("{chunked}3\r\nabcX\r\n"),
        "HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip, chunked\r\n\r\n".into(),
        "HTTP/1.1 200 OK\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\nab".into(),
        "HTTP/1.1 200 OK\r\nContent-Length: -1\r\n\r\n".into(),
        "HTTP/1.1 101 Switch\r\n\r\n".into(),
        "HTTP/1.1 100 Go on\r\n\r\n".repeat(9),
        format!("HTTP/1.1 200 OK\r\nX: {}", "a".repeat(80 << 10)),
        format!("HTTP/1.1 200 OK\r\n{}\r\n", "A: b\r\n".repeat(200)),
    ] {
        let start: String = bad.chars().take(80).collect();
        assert_eq!(body(bad), Err((FAILED, malformed.clone())), "{start}");
    }
}

#[test]
fn no_more_than_the_limit_is_kept() {
    let ask = |answer: &str| {
        let (port, _server) = one(answer);
        let url = format!("http://127.0.0.1:{port}/");
        plain(port).ask(&Asked {
            most: 4,
            ..get(&url)
        })
    };
    assert_eq!(ask("HTTP/1.1 200 OK\r\n\r\n1234").unwrap().body, b"1234");
    assert_eq!(ask("HTTP/1.1 200 OK\r\n\r\n12345"), failed(11));
    assert_eq!(
        ask("HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\n"),
        failed(11)
    );
    let chunks = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nffffffffffffffff\r\n12345";
    assert_eq!(ask(chunks), failed(11));
}

#[test]
fn a_redirect_stays_with_its_server() {
    let to = |status: u16, location: &str| {
        format!("HTTP/1.1 {status} Go\r\nLocation: {location}\r\nContent-Length: 0\r\n\r\n")
    };
    let ok = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok".to_owned();
    let (port, server) = serve(vec![to(307, "b/c"), to(303, "/d"), ok]);
    let url = format!("http://127.0.0.1:{port}/a/x");
    let got = plain(port).ask(&Asked {
        method: "PUT",
        headers: &[("Content-Type", "text/plain"), ("Authorization", "secret")],
        body: "data",
        ..get(&url)
    });
    assert_eq!(got.unwrap().body, b"ok");
    let asked = server.join().unwrap();
    assert!(asked[1].starts_with("PUT /a/b/c ") && asked[1].ends_with("data"));
    assert!(asked[2].starts_with("GET /d ") && !asked[2].contains("Content-Type"));
    assert!(asked[2].contains("Authorization: secret"));

    let (port, server) = serve(vec![to(302, "/again"); 21]);
    let got = plain(port).ask(&get(&format!("http://127.0.0.1:{port}/")));
    assert_eq!(got, failed(10));
    assert_eq!(server.join().unwrap().len(), 21);
}

#[test]
fn a_redirect_to_another_server_needs_its_own_grant() {
    let other = TcpListener::bind("127.0.0.1:0").unwrap();
    let away = other.local_addr().unwrap().port();
    other.set_nonblocking(true).unwrap();
    let nobody_came = || other.accept().is_err();
    let ask = |location: String, granted: &[(bool, &str, u16)]| {
        let answer = format!("HTTP/1.1 302 Go\r\nLocation: {location}\r\n\r\n");
        let (port, _server) = one(&answer);
        let granted = [&[(false, "127.0.0.1", port)], granted].concat();
        let browser = browser(&granted, Arc::new(Network::default()));
        browser.ask(&get(&format!("http://127.0.0.1:{port}/")))
    };
    let refused = Err((NOT_GRANTED, Vec::new()));
    let there = format!("http://127.0.0.1:{away}/");
    assert_eq!(ask(there.clone(), &[]), refused);
    for sly in [
        format!("//127.0.0.1:{away}/"),
        format!("http:\\\\127.0.0.1:{away}/"),
        format!("http://localhost:{away}/"),
        "https://127.0.0.1:PORT/".into(),
        "file:///etc/passwd".into(),
        "data:text/plain,x".into(),
    ] {
        assert_eq!(ask(sly.clone(), &[]), refused, "{sly}");
    }
    // The application hears of one that it could follow itself.
    let got = ask(there.clone(), &[(false, "127.0.0.1", away)]).unwrap();
    assert_eq!(got.status, 302);
    assert!(got.headers.contains(&("location".into(), there)));
    assert_eq!(ask("http://a:b@127.0.0.1:PORT/".into(), &[]), failed(1));
    assert!(nobody_came());
}

#[test]
fn nothing_is_sent_for_what_may_not_be_asked() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();
    let browser = plain(port);
    let refused = |name: &str| Err((FAILED, [vec![2], text(name)].concat()));
    let url = format!("http://127.0.0.1:{port}/");
    for (name, value) in [
        ("X", "a\r\nHost: evil"),
        ("X", "a\nb"),
        ("X", "a\0"),
        ("X: y\r\nZ", "a"),
        ("", "a"),
        ("X ", "a"),
        ("Host", "evil"),
        ("content-LENGTH", "0"),
        ("Transfer-Encoding", "chunked"),
        ("Connection", "keep-alive"),
        ("Proxy-Authorization", "x"),
    ] {
        let got = browser.ask(&Asked {
            headers: &[(name, value)],
            ..get(&url)
        });
        assert_eq!(got, refused(name), "{name:?} {value:?}");
    }
    let not_granted = Err((NOT_GRANTED, Vec::new()));
    for other in [
        format!("https://127.0.0.1:{port}/"),
        format!("http://localhost:{port}/"),
        "http://127.0.0.1/".into(),
        format!("http://127.0.0.1.evil.test:{port}/"),
    ] {
        assert_eq!(browser.ask(&get(&other)), not_granted, "{other}");
    }
    for bad in [
        "/path".to_owned(),
        "file:///etc/passwd".into(),
        format!("http://user:pw@127.0.0.1:{port}/"),
        format!("http://user@127.0.0.1:{port}/"),
        "http://".into(),
        String::new(),
    ] {
        assert_eq!(browser.ask(&get(&bad)), failed(1), "{bad}");
    }
    // A line break in a URL never reaches the first line of a request.
    let asked = get("http://a.test/x\r\nHost: evil");
    let Ok(Ok(request)) = Request::decode(&asked.call()) else {
        panic!("the URL is cleaned");
    };
    assert_eq!(
        request.head().iter().filter(|&&byte| byte == b'\n').count(),
        7
    );
    for method in ["", "A B", "GET / HTTP/1.1\r\nX:", "connect", "TRACE"] {
        let asked = Asked {
            method,
            ..get(&url)
        };
        assert!(browser.page.try_ask(9, asked.call()).is_err(), "{method}");
    }
    assert!(listener.accept().is_err());
}

#[test]
fn a_file_is_sent_as_it_is() {
    let (port, server) = one("HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
    let url = format!("http://127.0.0.1:{port}/");
    let asked = Asked {
        method: "PUT",
        ..get(&url)
    };
    let range = [2u64.to_le_bytes(), 3u64.to_le_bytes()].concat();
    let body = [asked.head(), range, asked.limits()].concat();
    let got = plain(port).send(with_handles(12, body, give(given("a.png", b"0123456"))));
    assert_eq!(got.unwrap().status, 200);
    let request = &server.join().unwrap()[0];
    assert!(request.contains("\r\nContent-Type: image/png\r\n"));
    assert!(request.ends_with("Content-Length: 3\r\n\r\n234"));
}

#[test]
fn a_server_that_is_silent_is_given_up() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let url = format!("http://127.0.0.1:{port}/");
    let browser = plain(port);
    let got = browser.ask(&Asked {
        timeout: 100,
        ..get(&url)
    });
    assert_eq!(got, Err((TIMED_OUT, Vec::new())));
    // Drop the first one, and take another that is cancelled.
    drop(listener.accept().unwrap());
    browser.page.ask(2, get(&url).call());
    let mut stream = listener.accept().unwrap().0;
    read_request(&mut stream);
    browser.page.cancel(2);
    assert_eq!(stream.read(&mut [0; 8]).unwrap(), 0);
    // One whose grant goes is told so.
    browser.page.ask(3, get(&url).call());
    let mut stream = listener.accept().unwrap().0;
    read_request(&mut stream);
    browser.access.withdraw(Feature::Http);
    browser.web.withdraw();
    assert_eq!(browser.page.wait().pop().unwrap().tag, NOT_GRANTED);
    assert_eq!(browser.ask(&get(&url)), Err((NOT_GRANTED, Vec::new())));
}

#[test]
fn a_port_without_a_server_is_unreachable() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let got = plain(port).ask(&get(&format!("http://127.0.0.1:{port}/")));
    assert_eq!(got, failed(5));
}

#[test]
fn requests_beyond_the_limit_wait_their_turn() {
    let stand_in = Arc::new(StandIn::default());
    let browser = browser(&[(false, "a.test", 80)], stand_in.clone());
    for id in 1..=20 {
        let url = format!("http://a.test/{id}");
        browser.page.ask(id, get(&url).call());
    }
    for id in 1..=20 {
        let reply = Reply::whole(200, &[], b"");
        stand_in
            .reply(&format!("http://a.test/{id}"), reply)
            .unwrap();
    }
    let mut answered = 0;
    while answered < 20 {
        answered += browser.page.wait().len();
    }
}

#[test]
fn a_withdrawal_ends_a_body_without_a_length() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let browser = plain(port);
    let url = format!("http://127.0.0.1:{port}/");
    let call = Call {
        progress_ms: 1,
        ..get(&url).call()
    };
    browser.page.ask(1, call);
    let mut stream = listener.accept().unwrap().0;
    read_request(&mut stream);
    stream.write_all(b"HTTP/1.1 200 OK\r\n\r\nhalf").unwrap();
    // It has begun to read the body.
    let news = browser.page.wait();
    assert!(!news[0].last);
    browser.access.withdraw(Feature::Http);
    browser.web.withdraw();
    let end = loop {
        let answers = browser.page.wait();
        if let Some(end) = answers.into_iter().find(|answer| answer.last) {
            break end;
        }
    };
    assert_eq!((end.tag, end.body), (NOT_GRANTED, Vec::new()));
}

#[test]
fn a_lookup_that_hangs_holds_no_request() {
    static IS_OVER: AtomicBool = AtomicBool::new(false);
    // It goes on until every other request has its answer.
    fn hang(host: &str, _: u16) -> Result<Vec<std::net::SocketAddr>, Failure> {
        while host == "slow.test" && !IS_OVER.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(1));
        }
        Err(Failure::NameNotFound)
    }
    let dial = Arc::new(Network::resolving(hang));
    let granted = [(false, "slow.test", 80), (false, "other.test", 80)];
    let browser = browser(&granted, dial);
    let slow = |timeout| {
        let asked = Asked {
            timeout,
            ..get("http://slow.test/")
        };
        asked.call()
    };
    // One ends by its own limit, and the rest because nobody waits for them.
    let ended = browser.send(slow(50));
    assert_eq!(ended, Err((TIMED_OUT, Vec::new())));
    for id in 2..16 {
        browser.page.ask(id, slow(0));
    }
    std::thread::sleep(Duration::from_millis(50));
    for id in 2..16 {
        browser.page.cancel(id);
    }
    let other = browser.ask(&get("http://other.test/"));
    assert_eq!(other, failed(4));
    IS_OVER.store(true, Ordering::Relaxed);
}

#[test]
fn progress_goes_up_to_the_end() {
    let (port, _server) = one(&format!(
        "HTTP/1.1 200 OK\r\nContent-Length: 200000\r\n\r\n{}",
        "x".repeat(200_000)
    ));
    let browser = plain(port);
    let url = format!("http://127.0.0.1:{port}/");
    let mut call = get(&url).call();
    call.progress_ms = 1;
    browser.page.ask(1, call);
    let mut last = 0;
    loop {
        for answer in browser.page.wait() {
            if answer.last {
                assert_eq!(answer.tag, RESPONSE);
                assert!(last > 0);
                return;
            }
            assert_eq!(
                (answer.tag, answer.body[0], answer.body[9]),
                (PROGRESS, RECEIVING, 1)
            );
            let done = u64::from_le_bytes(answer.body[1..9].try_into().unwrap());
            assert!(done > last);
            last = done;
        }
    }
}

/// A certificate for these names, signed by an authority that only the test
/// trusts, and who trusts that authority.
#[expect(deprecated, reason = "the workers choose this provider too")]
fn certified(names: &[&str], is_expired: bool) -> (Arc<ServerConfig>, Arc<ClientConfig>) {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let authority_key = rcgen::KeyPair::generate().unwrap();
    let mut authority = rcgen::CertificateParams::new(Vec::new()).unwrap();
    authority.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
    let root = authority.self_signed(&authority_key).unwrap();
    let issuer = rcgen::Issuer::new(authority, authority_key);
    let key = rcgen::KeyPair::generate().unwrap();
    let names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
    let mut leaf = rcgen::CertificateParams::new(names).unwrap();
    if is_expired {
        leaf.not_after = rcgen::date_time_ymd(2001, 1, 1);
        leaf.not_before = rcgen::date_time_ymd(2000, 1, 1);
    }
    let leaf = leaf.signed_by(&key, &issuer).unwrap();
    let secret = PrivateKeyDer::from(PrivatePkcs8KeyDer::from(key.serialize_der()));
    let server = ServerConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![leaf.der().clone()], secret)
        .unwrap();
    let mut roots = RootCertStore::empty();
    roots.add(root.der().clone()).unwrap();
    let client = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    (Arc::new(server), Arc::new(client))
}

/// Serve one answer over TLS. `closes` says goodbye as TLS wants it.
fn serve_tls(config: Arc<ServerConfig>, answer: &'static str, closes: bool) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let stream: TcpStream = listener.accept().unwrap().0;
        let connection = ServerConnection::new(config).unwrap();
        let mut tls = StreamOwned::new(connection, stream);
        if read_request(&mut tls).is_empty() {
            return;
        }
        let _ = tls.write_all(answer.as_bytes());
        if closes {
            tls.conn.send_close_notify();
        }
        let _ = tls.flush();
        let _ = tls.sock.shutdown(Shutdown::Write);
        let _ = tls.sock.read(&mut [0; 64]);
    });
    port
}

#[test]
fn a_server_proves_who_it_is() {
    let answer = "HTTP/1.1 200 OK\r\n\r\nsafe";
    let ask = |config: &Arc<ServerConfig>, trust: Network, closes| {
        let port = serve_tls(config.clone(), answer, closes);
        let browser = browser(&[(true, "localhost", port)], Arc::new(trust));
        let got = browser.ask(&get(&format!("https://localhost:{port}/")));
        got.map(|got| got.body)
    };
    let (server, client) = certified(&["localhost"], false);
    let trusting = |client: &Arc<ClientConfig>| Network::trusting(client.clone());
    assert_eq!(ask(&server, trusting(&client), true), Ok(b"safe".to_vec()));
    // A cut without a goodbye could be somebody in between.
    assert_eq!(
        ask(&server, trusting(&client), false),
        Err((FAILED, vec![6]))
    );
    // The system trusts no authority of a test.
    assert_eq!(
        ask(&server, Network::default(), true),
        Err((FAILED, vec![7]))
    );
    let (server, client) = certified(&["other.test"], false);
    assert_eq!(
        ask(&server, trusting(&client), true),
        Err((FAILED, vec![9]))
    );
    let (server, client) = certified(&["localhost"], true);
    assert_eq!(
        ask(&server, trusting(&client), true),
        Err((FAILED, vec![8]))
    );
}

#[test]
fn steps_speak_for_servers_down_to_the_bytes() {
    let stand_in = Arc::new(StandIn::default());
    let browser = browser(&[(true, "a.test", 443)], stand_in.clone());
    let reply = |reply| stand_in.reply("https://a.test/x", reply).unwrap();
    let ask = || {
        browser.ask(&Asked {
            method: "POST",
            body: "b",
            ..get("https://a.test/x")
        })
    };
    reply(Reply::whole(404, &[("X".into(), "y".into())], b"no"));
    let got = ask().unwrap();
    assert_eq!((got.status, &got.body[..]), (404, &b"no"[..]));
    let sent = stand_in.last().unwrap();
    assert_eq!(sent.line, "POST https://a.test/x");
    assert_eq!(sent.body, b"b");
    assert!(sent.headers.contains(&("Host".into(), "a.test".into())));
    reply(Reply::failure("expired").unwrap());
    assert_eq!(ask(), failed(8));
    reply(Reply::Bytes(
        b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nab".to_vec(),
    ));
    assert_eq!(ask(), failed(6));
    // One that nobody answers waits until it is cancelled or answered.
    browser.page.ask(1, get("https://a.test/later").call());
    browser.page.ask(2, get("https://a.test/later").call());
    browser.page.cancel(1);
    let later = Reply::whole(200, &[], b"");
    stand_in.reply("https://a.test/later", later).unwrap();
    assert_eq!(browser.page.wait().pop().unwrap().id, 2);
    assert!(Reply::failure("sleepy").is_none());
}

#[test]
fn files_have_plain_names() {
    use super::request::name_of;
    assert_eq!(name_of("http://a.test/"), "download");
    assert_eq!(name_of("http://a.test/%2e%2e%2f"), ".._");
    assert_eq!(name_of("http://a.test/a/%00"), "_");
    assert_eq!(name_of("http://a.test/x%zz%C3%A9.txt"), "x%zzé.txt");
}
