//! Requests to the web servers that the grants list.
//!
//! [`request`] checks what the application asks for, and [`Failure`] and
//! [`Response`] are what it hears. On a desktop every request has a connection
//! and a thread of its own while it is under way. The body of the answer goes
//! into a file as it comes, so it never has to fit into memory. In a browser
//! the web host sends requests with the browser's own `fetch`.
//!
//! [`dial`] is the outer edge of the desktop. A run with steps replaces only
//! that, with [`stand_in`], so the same code writes the request, checks the
//! grants, reads the answer's bytes and follows redirects.

#[cfg(not(target_family = "wasm"))]
pub mod dial;
#[cfg(not(target_family = "wasm"))]
mod exchange;
#[cfg(not(target_family = "wasm"))]
mod incoming;
pub mod request;
#[cfg(not(target_family = "wasm"))]
mod service;
#[cfg(not(target_family = "wasm"))]
pub mod stand_in;
#[cfg(test)]
mod tests;

use crate::page_files::{NOT_GRANTED, file_answer};
use roc_gui_wire::reader::put_str;
use roc_gui_workers::files::FileData;
use roc_gui_workers::handles::PageHandles;
use roc_gui_workers::service::Answer;
#[cfg(not(target_family = "wasm"))]
pub use service::Web;

pub const KINDS: [u16; 2] = [1, 12];

const FAILED: u16 = 2;
const TIMED_OUT: u16 = 7;
const RESPONSE: u16 = 21;
const PROGRESS: u16 = 26;

/// Which way the bytes of a [`progress`] go.
pub const SENDING: u8 = 1;
pub const RECEIVING: u8 = 2;

/// How far a request is: how many bytes went which way, and of how many.
pub fn progress(id: u64, way: u8, done: u64, total: Option<u64>) -> Answer {
    let mut body = vec![way];
    body.extend(done.to_le_bytes());
    body.push(u8::from(total.is_some()));
    body.extend(total.unwrap_or(0).to_le_bytes());
    Answer {
        id,
        last: false,
        tag: PROGRESS,
        body,
        handles: PageHandles::default(),
    }
}

/// Why there is no response.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    NotGranted,
    InvalidUrl,
    RefusedHeader(String),
    Offline,
    NameNotFound,
    Unreachable,
    ConnectionLost,
    UnknownIssuer,
    Expired,
    HandshakeFailed,
    TooManyRedirects,
    TooLarge,
    DiskFull,
    TooManyHandles,
    FileUnreadable,
    Timeout,
    Other { code: i64, domain: &'static str },
}

impl Failure {
    pub fn answer(&self, id: u64) -> Answer {
        let class = match self {
            Self::NotGranted => return Answer::last(id, NOT_GRANTED, Vec::new()),
            Self::Timeout => return Answer::last(id, TIMED_OUT, Vec::new()),
            Self::InvalidUrl => 1,
            Self::RefusedHeader(_) => 2,
            Self::Offline => 3,
            Self::NameNotFound => 4,
            Self::Unreachable => 5,
            Self::ConnectionLost => 6,
            Self::UnknownIssuer => 7,
            Self::Expired => 8,
            Self::HandshakeFailed => 9,
            Self::TooManyRedirects => 10,
            Self::TooLarge => 11,
            Self::DiskFull => 12,
            Self::TooManyHandles => 13,
            Self::Other { .. } => 14,
            Self::FileUnreadable => 15,
        };
        let mut body = vec![class];
        match self {
            Self::RefusedHeader(name) => put_str(&mut body, name),
            Self::Other { code, domain } => {
                body.extend(code.to_le_bytes());
                put_str(&mut body, domain);
            }
            _ => {}
        }
        Answer::last(id, FAILED, body)
    }
}

pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: FileData,
}

impl Response {
    pub fn answer(self, id: u64) -> Answer {
        let mut head = self.status.to_le_bytes().to_vec();
        head.extend((self.headers.len() as u32).to_le_bytes());
        for (name, value) in &self.headers {
            put_str(&mut head, name);
            put_str(&mut head, value);
        }
        let answer = file_answer(id, self.body);
        if !answer.body.is_empty() && answer.handles.tokens().is_empty() {
            return Failure::TooManyHandles.answer(id);
        }
        head.extend(&answer.body);
        Answer {
            tag: RESPONSE,
            body: head,
            ..answer
        }
    }
}
