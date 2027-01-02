//! A request as the application asks for it, checked before anything is sent.

use super::Failure;
use crate::access::Origin;
use crate::page_files::page_part;
use roc_gui_wire::batch::Call;
use roc_gui_wire::reader::Reader;
use roc_gui_workers::files::Part;
use std::time::Duration;
use url::Url;

const UPLOAD: u16 = 12;

/// Headers that belong to the connection. An application that could set them
/// could make a server see a second request in this one.
const OF_THE_CONNECTION: [&str; 11] = [
    "connection",
    "content-length",
    "expect",
    "host",
    "http2-settings",
    "keep-alive",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
    "via",
];

/// Where a request goes.
#[derive(Clone, Debug)]
pub struct Target {
    pub url: Url,
    pub origin: Origin,
}

impl Target {
    pub fn of(url: Url) -> Result<Self, Failure> {
        let secure = match url.scheme() {
            "http" => false,
            "https" => true,
            _ => return Err(Failure::InvalidUrl),
        };
        // A name and a password in a URL are shown and logged too easily.
        if !url.username().is_empty() || url.password().is_some() {
            return Err(Failure::InvalidUrl);
        }
        let host = url.host_str().filter(|host| !host.is_empty());
        let origin = Origin {
            secure,
            host: host.ok_or(Failure::InvalidUrl)?.to_ascii_lowercase(),
            port: url.port_or_known_default().ok_or(Failure::InvalidUrl)?,
        };
        Ok(Self { url, origin })
    }

    /// The path and query, as the first line of a request has them.
    fn path(&self) -> String {
        match self.url.query() {
            Some(query) => format!("{}?{query}", self.url.path()),
            None => self.url.path().to_owned(),
        }
    }

    fn host(&self) -> String {
        let origin = self.origin.to_string();
        let host = origin.split_once("://").map_or("", |(_, host)| host);
        host.to_owned()
    }
}

#[derive(Clone, Debug)]
pub enum Body {
    None,
    Text(String),
    File(Part),
}

impl Body {
    pub fn length(&self) -> u64 {
        match self {
            Self::None => 0,
            Self::Text(text) => text.len() as u64,
            Self::File(part) => part.len,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Request {
    pub method: String,
    pub target: Target,
    pub headers: Vec<(String, String)>,
    pub body: Body,
    pub timeout: Option<Duration>,
    pub max_bytes: u64,
}

fn is_token(text: &str) -> bool {
    let is_part = |byte: u8| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte);
    !text.is_empty() && text.bytes().all(is_part)
}

/// A line break in a value would begin another header, or another request.
fn is_value(text: &str) -> bool {
    text.bytes()
        .all(|byte| byte == b'\t' || (byte >= b' ' && byte != 0x7f))
}

impl Request {
    /// The outer error is a sentence about a request that the platform should
    /// not have made.
    pub fn decode(call: &Call) -> Result<Result<Self, Failure>, String> {
        let mut bytes = Reader::new(&call.body);
        let method = bytes.str()?;
        let url = bytes.str()?;
        let mut headers = Vec::new();
        for _ in 0..bytes.u32()? {
            headers.push((bytes.str()?, bytes.str()?));
        }
        let body = if call.kind == UPLOAD {
            Body::File(page_part(&call.handles, bytes.u64()?, bytes.u64()?)?)
        } else {
            match bytes.str()? {
                text if text.is_empty() => Body::None,
                text => Body::Text(text),
            }
        };
        let timeout = bytes.u32()?;
        let max_bytes = bytes.u64()?;
        if !bytes.done() {
            return Err("an HTTP request has bytes after its end".into());
        }
        let is_refused = ["CONNECT", "TRACE", "TRACK"]
            .iter()
            .any(|refused| method.eq_ignore_ascii_case(refused));
        if !is_token(&method) || is_refused {
            return Err(format!("{method:?} is no method for an HTTP request"));
        }
        let refused = headers.iter().find(|(name, value)| {
            let lower = name.to_ascii_lowercase();
            !is_token(name)
                || !is_value(value)
                || OF_THE_CONNECTION.contains(&lower.as_str())
                || lower.starts_with("proxy-")
        });
        if let Some((name, _)) = refused {
            return Ok(Err(Failure::RefusedHeader(name.clone())));
        }
        let url = Url::parse(&url).map_err(|_| Failure::InvalidUrl);
        let target = match url.and_then(Target::of) {
            Ok(target) => target,
            Err(failure) => return Ok(Err(failure)),
        };
        Ok(Ok(Self {
            method,
            target,
            headers,
            body,
            timeout: (timeout > 0).then(|| Duration::from_millis(timeout.into())),
            max_bytes,
        }))
    }

    fn has(&self, name: &str) -> bool {
        self.headers
            .iter()
            .any(|(given, _)| given.eq_ignore_ascii_case(name))
    }

    /// What to call the answer's body.
    pub fn name(&self) -> String {
        name(&self.target.url)
    }

    /// The media type of a file that is sent without one in a header.
    pub fn mime(&self) -> Option<String> {
        let Body::File(part) = &self.body else {
            return None;
        };
        let mime = &part.data.mime;
        let is_fine = !mime.is_empty() && is_value(mime);
        (!self.has("Content-Type")).then(|| {
            if is_fine {
                mime.clone()
            } else {
                "application/octet-stream".into()
            }
        })
    }

    /// Everything before the body.
    pub fn head(&self) -> Vec<u8> {
        let mut out = format!(
            "{} {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n",
            self.method,
            self.target.path(),
            self.target.host()
        );
        let mut line = |name: &str, value: &str| {
            out.push_str(name);
            out.push_str(": ");
            out.push_str(value.trim());
            out.push_str("\r\n");
        };
        for (name, value) in &self.headers {
            line(name, value);
        }
        let agent = concat!("roc-gui/", env!("CARGO_PKG_VERSION"));
        // The application gets the bytes as they come, so none may be packed.
        for (name, value) in [
            ("Accept", "*/*"),
            ("Accept-Encoding", "identity"),
            ("User-Agent", agent),
        ] {
            if !self.has(name) {
                line(name, value);
            }
        }
        if let Some(mime) = self.mime() {
            line("Content-Type", &mime);
        }
        let takes_none = ["GET", "HEAD"].contains(&self.method.as_str());
        if self.body.length() > 0 || !takes_none {
            line("Content-Length", &self.body.length().to_string());
        }
        out.push_str("\r\n");
        out.into_bytes()
    }

    /// The request after a redirect to the same origin.
    pub fn redirected(&self, status: u16, target: Target) -> Self {
        let is_post = self.method.eq_ignore_ascii_case("POST");
        let is_head = self.method.eq_ignore_ascii_case("HEAD");
        let becomes_get = match status {
            301 | 302 => is_post,
            303 => !is_head,
            _ => false,
        };
        let mut next = Self {
            target,
            ..self.clone()
        };
        if becomes_get {
            next.method = "GET".into();
            next.body = Body::None;
            next.headers.retain(|(name, _)| {
                let lower = name.to_ascii_lowercase();
                !lower.starts_with("content-")
            });
        }
        next
    }
}

/// The longest name of an answer's file.
const MOST_NAME: usize = 200;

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
