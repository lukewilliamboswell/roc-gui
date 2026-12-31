//! One request from its first connection to the last byte of its answer.

use super::dial::{Cancel, Dial, Limits};
use super::incoming::{Head, Incoming};
use super::request::{Body, Request, Target};
use super::{Failure, Progress, RECEIVING, SENDING};
use crate::access::Access;
use crate::place::NotWritten;
use roc_gui_workers::files::FileData;
use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::sync::Arc;
use std::time::{Duration, Instant};
use url::Url;

const MOST_REDIRECTS: usize = 20;

/// How long nothing may move when the request has no timeout, or a longer one.
const IDLE: Duration = Duration::from_secs(600);

/// How much of a body is sent at a time.
const PIECE: u64 = 64 << 10;

/// The longest name of an answer's file.
const MOST_NAME: usize = 200;

pub(super) struct Response {
    pub(super) status: u16,
    pub(super) headers: Vec<(String, String)>,
    pub(super) body: FileData,
}

/// Carry out a request. Its first origin is granted.
pub(super) fn run(
    request: &Request,
    access: &Access,
    dial: &dyn Dial,
    cancel: &Cancel,
    progress: &Arc<Progress>,
) -> Result<Response, Failure> {
    let limits = Limits {
        end: request.timeout.map(|timeout| Instant::now() + timeout),
        idle: IDLE,
    };
    let mut request = request.clone();
    for _ in 0..=MOST_REDIRECTS {
        if cancel.is_cancelled() {
            return Err(Failure::ConnectionLost);
        }
        // The person can have taken it back since.
        if !access.origin(&request.target.origin) {
            return Err(Failure::NotGranted);
        }
        let mut connection = dial.dial(&request.target.origin, limits, cancel)?;
        connection.write(&request.head())?;
        let mut sent = Ok(());
        send(&request.body, progress, &mut |bytes| {
            // A server can answer before it has read everything, and close. Its
            // answer says why.
            sent = connection.write(bytes);
            sent == Ok(()) || sent == Err(Failure::Timeout)
        })?;
        if sent == Err(Failure::Timeout) {
            return Err(Failure::Timeout);
        }
        let (head, incoming) = Incoming::begin(&mut *connection, &request.method)?;
        let Some(next) = redirect(&request.target, &head) else {
            return receive(&request, head, incoming, progress);
        };
        let target = next?;
        if !access.origin(&target.origin) {
            return Err(Failure::NotGranted);
        }
        // What was meant for one server does not go to another without the
        // application. It gets the redirect and can ask itself.
        if target.origin != request.target.origin {
            return receive(&request, head, incoming, progress);
        }
        request = request.redirected(head.status, target);
    }
    Err(Failure::TooManyRedirects)
}

/// Where an answer sends the request, if it does.
fn redirect(from: &Target, head: &Head) -> Option<Result<Target, Failure>> {
    if !matches!(head.status, 301 | 302 | 303 | 307 | 308) {
        return None;
    }
    let to = head.get("location")?;
    let url = from.url.join(to).map_err(|_| Failure::InvalidUrl);
    // Another scheme is another server that no grant can list.
    Some(url.and_then(|url| match url.scheme() {
        "http" | "https" => Target::of(url),
        _ => Err(Failure::NotGranted),
    }))
}

/// Send a body until `write` answers false.
fn send(
    body: &Body,
    progress: &Arc<Progress>,
    write: &mut dyn FnMut(&[u8]) -> bool,
) -> Result<(), Failure> {
    let total = body.len();
    let mut done = 0;
    while done < total {
        let len = PIECE.min(total - done);
        let goes_on = match body {
            Body::None => return Ok(()),
            Body::Text(text) => {
                let from = done as usize;
                write(&text.as_bytes()[from..from + len as usize])
            }
            Body::File(part) => {
                let bytes = part.data.read(part.start + done, len);
                write(&bytes.map_err(|_| Failure::FileUnreadable)?)
            }
        };
        if !goes_on {
            return Ok(());
        }
        done += len;
        progress.tell(SENDING, done, Some(total));
    }
    Ok(())
}

fn receive(
    request: &Request,
    head: Head,
    mut incoming: Incoming<'_>,
    progress: &Arc<Progress>,
) -> Result<Response, Failure> {
    let total = incoming.len();
    if total.is_some_and(|total| total > request.max_bytes) {
        return Err(Failure::TooLarge);
    }
    // The file has no name, so it goes when nobody has it open.
    let mut file = BufWriter::new(tempfile::tempfile().map_err(|error| not_kept(&error))?);
    let mut done = 0;
    loop {
        let bytes = incoming.next()?;
        if bytes.is_empty() {
            break;
        }
        done += bytes.len() as u64;
        if done > request.max_bytes {
            return Err(Failure::TooLarge);
        }
        file.write_all(bytes).map_err(|error| not_kept(&error))?;
        progress.tell(RECEIVING, done, total);
    }
    let file: File = file
        .into_inner()
        .map_err(|error| not_kept(&error.into_error()))?;
    let mime = head.get("content-type").unwrap_or_default().to_owned();
    let body = FileData::on_disk(name(&request.target.url), mime, file);
    let body = body.map_err(|error| not_kept(&error))?.of_the_application();
    Ok(Response {
        status: head.status,
        headers: head.headers,
        body,
    })
}

fn not_kept(error: &io::Error) -> Failure {
    match NotWritten::of(error) {
        NotWritten::DiskFull => Failure::DiskFull,
        NotWritten::TooManyHandles => Failure::TooManyHandles,
        _ => Failure::Other {
            code: error.raw_os_error().unwrap_or(0).into(),
            domain: "os",
        },
    }
}

/// What to call the answer's file: the last name of the URL's path.
fn name(url: &Url) -> String {
    let last = url.path_segments().and_then(|mut names| names.next_back());
    let mut bytes = Vec::new();
    let mut rest = last.unwrap_or_default().as_bytes();
    while let Some((&byte, after)) = rest.split_first() {
        let hex = |byte: Option<&u8>| char::from(*byte?).to_digit(16);
        match (byte, hex(after.first()), hex(after.get(1))) {
            (b'%', Some(high), Some(low)) => {
                bytes.push((high * 16 + low) as u8);
                rest = &after[2..];
            }
            _ => {
                bytes.push(byte);
                rest = after;
            }
        }
    }
    let name = String::from_utf8_lossy(&bytes);
    let mut name: String = name
        .chars()
        .map(|char| match char {
            '/' | '\\' | ':' => '_',
            char if char.is_control() => '_',
            char => char,
        })
        .collect();
    while name.len() > MOST_NAME {
        name.pop();
    }
    if name.trim_matches('.').is_empty() {
        "download".into()
    } else {
        name
    }
}

#[cfg(test)]
pub(super) fn name_of(url: &str) -> String {
    name(&Url::parse(url).unwrap())
}
