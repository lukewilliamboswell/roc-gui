//! The servers of a run with steps. A step says what a URL answers, down to the
//! bytes on the connection, and nothing leaves the run.
//!
//! A request to a URL without an answer waits, as for a server that takes its
//! time, until a step gives one.

use super::Failure;
use super::dial::{Cancel, Connection, Dial, Limits};
use crate::access::Origin;
use crate::lock;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use url::Url;

/// What a server does with a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    /// Send these bytes and close.
    Bytes(Vec<u8>),
    Fails(Failure),
}

impl Reply {
    /// An answer that is written as a good server writes it.
    pub fn whole(status: u16, headers: &[(String, String)], body: &[u8]) -> Self {
        let mut out = format!("HTTP/1.1 {status} \r\n");
        for (name, value) in headers {
            out.push_str(&format!("{name}: {value}\r\n"));
        }
        out.push_str(&format!("Content-Length: {}\r\n\r\n", body.len()));
        Self::Bytes([out.as_bytes(), body].concat())
    }

    /// A failure by the name that steps give it.
    pub fn failure(kind: &str) -> Option<Self> {
        Some(Self::Fails(match kind {
            "offline" => Failure::Offline,
            "name-not-found" => Failure::NameNotFound,
            "unreachable" => Failure::Unreachable,
            "connection-lost" => Failure::ConnectionLost,
            "unknown-issuer" => Failure::UnknownIssuer,
            "expired" => Failure::Expired,
            "handshake-failed" => Failure::HandshakeFailed,
            _ => return None,
        }))
    }
}

/// The servers that the steps speak for.
#[derive(Default)]
pub struct StandIn(Arc<Shared>);

#[derive(Default)]
struct Shared {
    replies: Mutex<Replies>,
    changed: Condvar,
}

#[derive(Default)]
struct Replies {
    by_url: HashMap<Url, Reply>,
    seen: Vec<Sent>,
}

/// A request that came.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sent {
    /// `METHOD URL`.
    pub line: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl StandIn {
    /// Answer every request for this URL so, from now on.
    pub fn reply(&self, url: &str, reply: Reply) -> Result<(), String> {
        let url = Url::parse(url).map_err(|_| format!("{url:?} is not an absolute URL"))?;
        lock(&self.0.replies).by_url.insert(url, reply);
        self.0.changed.notify_all();
        Ok(())
    }

    /// The last request that came whole.
    pub fn last(&self) -> Option<Sent> {
        lock(&self.0.replies).seen.last().cloned()
    }
}

impl Dial for StandIn {
    fn dial(
        &self,
        origin: &Origin,
        limits: Limits,
        cancel: &Cancel,
    ) -> Result<Box<dyn Connection>, Failure> {
        let shared = self.0.clone();
        let is_over = Arc::new(AtomicBool::new(false));
        let over = is_over.clone();
        cancel.on_cancel(move || {
            over.store(true, Ordering::Relaxed);
            // The lock keeps this from coming between a look and its wait.
            let _replies = lock(&shared.replies);
            shared.changed.notify_all();
        });
        Ok(Box::new(Conversation {
            shared: self.0.clone(),
            origin: origin.clone(),
            limits,
            is_over,
            received: Vec::new(),
            reply: None,
        }))
    }
}

struct Conversation {
    shared: Arc<Shared>,
    origin: Origin,
    limits: Limits,
    is_over: Arc<AtomicBool>,
    received: Vec<u8>,
    /// The answer, and how much of it was read.
    reply: Option<(Vec<u8>, usize)>,
}

/// How often a wait looks whether its time is over or it was cancelled.
const LOOK: Duration = Duration::from_millis(20);

impl Conversation {
    /// The request that came, once it is whole.
    fn request(&self) -> Result<(Url, Sent), Failure> {
        let mut headers = [httparse::EMPTY_HEADER; 128];
        let mut request = httparse::Request::new(&mut headers);
        let Ok(httparse::Status::Complete(head)) = request.parse(&self.received) else {
            return Err(Failure::ConnectionLost);
        };
        let path = request.path.unwrap_or_default();
        let url = Url::parse(&format!("{}{path}", self.origin));
        let url = url.map_err(|_| Failure::ConnectionLost)?;
        let method = request.method.unwrap_or_default();
        let headers = request.headers.iter().map(|header| {
            let value = String::from_utf8_lossy(header.value).into_owned();
            (header.name.to_owned(), value)
        });
        let sent = Sent {
            line: format!("{method} {url}"),
            headers: headers.collect(),
            body: self.received[head..].to_vec(),
        };
        Ok((url, sent))
    }

    fn answer(&self) -> Result<Vec<u8>, Failure> {
        let (url, sent) = self.request()?;
        let mut replies = lock(&self.shared.replies);
        replies.seen.push(sent);
        loop {
            match replies.by_url.get(&url) {
                Some(Reply::Bytes(bytes)) => return Ok(bytes.clone()),
                Some(Reply::Fails(failure)) => return Err(failure.clone()),
                None if self.is_over.load(Ordering::Relaxed) => {
                    return Err(Failure::ConnectionLost);
                }
                None => {}
            }
            let left = self.limits.left()?.min(LOOK);
            let waited = self.shared.changed.wait_timeout(replies, left);
            replies = waited.unwrap_or_else(std::sync::PoisonError::into_inner).0;
        }
    }
}

impl Connection for Conversation {
    fn read(&mut self, bytes: &mut [u8]) -> Result<usize, Failure> {
        let (reply, from) = match self.reply.take() {
            Some(reply) => reply,
            None => (self.answer()?, 0),
        };
        let count = bytes.len().min(reply.len() - from);
        bytes[..count].copy_from_slice(&reply[from..from + count]);
        self.reply = Some((reply, from + count));
        Ok(count)
    }

    fn write(&mut self, bytes: &[u8]) -> Result<(), Failure> {
        self.received.extend(bytes);
        Ok(())
    }
}
