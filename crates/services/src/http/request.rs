//! A request as the application asks for it, checked before anything is sent.

use super::Failure;
use crate::access::Origin;
use crate::given::page_part;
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
pub(super) struct Target {
    pub(super) url: Url,
    pub(super) origin: Origin,
}

impl Target {
    pub(super) fn of(url: Url) -> Result<Self, Failure> {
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
pub(super) enum Body {
    None,
    Text(String),
    File(Part),
}

impl Body {
    pub(super) fn len(&self) -> u64 {
        match self {
            Self::None => 0,
            Self::Text(text) => text.len() as u64,
            Self::File(part) => part.len,
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct Request {
    pub(super) method: String,
    pub(super) target: Target,
    headers: Vec<(String, String)>,
    pub(super) body: Body,
    pub(super) timeout: Option<Duration>,
    pub(super) max_bytes: u64,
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
    pub(super) fn decode(call: &Call) -> Result<Result<Self, Failure>, String> {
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

    /// Everything before the body.
    pub(super) fn head(&self) -> Vec<u8> {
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
        if let Body::File(part) = &self.body
            && !self.has("Content-Type")
        {
            let mime = &part.data.mime;
            let is_fine = !mime.is_empty() && is_value(mime);
            line(
                "Content-Type",
                if is_fine {
                    mime
                } else {
                    "application/octet-stream"
                },
            );
        }
        let takes_none = ["GET", "HEAD"].contains(&self.method.as_str());
        if self.body.len() > 0 || !takes_none {
            line("Content-Length", &self.body.len().to_string());
        }
        out.push_str("\r\n");
        out.into_bytes()
    }

    /// The request after a redirect to the same origin.
    pub(super) fn redirected(&self, status: u16, target: Target) -> Self {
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
