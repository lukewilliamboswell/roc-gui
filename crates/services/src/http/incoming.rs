//! Reading an answer: its head, and the bytes of its body however the server
//! marks where they end.

use super::Failure;
use super::dial::Connection;

/// The longest head, and the longest line around a chunk.
const MOST_HEAD: usize = 64 << 10;
const MOST_LINE: usize = 1 << 10;
const MOST_HEADERS: usize = 128;
/// Answers before the real one, such as "100 Continue".
const MOST_EARLY: usize = 8;

/// The server does not speak HTTP as it is written.
const MALFORMED: Failure = Failure::Other {
    code: 1,
    domain: "http",
};

/// How a body ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    /// After so many bytes.
    After(u64),
    /// In the chunk that is read, `left` bytes from here. The first has no line
    /// end before it.
    Chunks {
        left: u64,
        is_first: bool,
    },
    /// With the connection.
    Close,
    Over,
}

pub(super) struct Incoming<'a> {
    connection: &'a mut dyn Connection,
    /// Bytes that came and were not used, from `at`.
    bytes: Vec<u8>,
    at: usize,
    end: End,
}

#[derive(Debug)]
pub(super) struct Head {
    pub(super) status: u16,
    /// Names are in lower case and sorted.
    pub(super) headers: Vec<(String, String)>,
}

impl Head {
    pub(super) fn get(&self, name: &str) -> Option<&str> {
        let mut found = self.headers.iter().filter(|(known, _)| known == name);
        found.next().map(|(_, value)| value.as_str())
    }
}

impl<'a> Incoming<'a> {
    /// Read the head of the answer to a request with this method.
    pub(super) fn begin(
        connection: &'a mut dyn Connection,
        method: &str,
    ) -> Result<(Head, Self), Failure> {
        let mut incoming = Self {
            connection,
            bytes: Vec::new(),
            at: 0,
            end: End::Close,
        };
        for _ in 0..MOST_EARLY {
            let head = incoming.head()?;
            match head.status {
                // Nobody asked to speak something else.
                101 => return Err(MALFORMED),
                100..=199 => {}
                _ => {
                    incoming.end = end(&head, method)?;
                    return Ok((head, incoming));
                }
            }
        }
        Err(MALFORMED)
    }

    /// Read more bytes. False is the end of the connection.
    fn more(&mut self) -> Result<bool, Failure> {
        self.bytes.drain(..self.at);
        self.at = 0;
        let len = self.bytes.len();
        self.bytes.resize(len + (16 << 10), 0);
        let read = self.connection.read(&mut self.bytes[len..]);
        self.bytes.truncate(len + *read.as_ref().unwrap_or(&0));
        Ok(read? > 0)
    }

    fn head(&mut self) -> Result<Head, Failure> {
        loop {
            let mut headers = [httparse::EMPTY_HEADER; MOST_HEADERS];
            let mut response = httparse::Response::new(&mut headers);
            let waiting = &self.bytes[self.at..];
            match response.parse(waiting) {
                Ok(httparse::Status::Complete(len)) => {
                    let status = response.code.ok_or(MALFORMED)?;
                    let mut headers: Vec<(String, String)> = response
                        .headers
                        .iter()
                        .map(|header| {
                            let value = String::from_utf8_lossy(header.value);
                            (header.name.to_ascii_lowercase(), value.trim().to_owned())
                        })
                        .collect();
                    // Those with one name keep their order.
                    headers.sort_by(|one, other| one.0.cmp(&other.0));
                    self.at += len;
                    return Ok(Head { status, headers });
                }
                Ok(httparse::Status::Partial) if waiting.len() < MOST_HEAD => {}
                _ => return Err(MALFORMED),
            }
            if !self.more()? {
                return Err(Failure::ConnectionLost);
            }
        }
    }

    /// How long the body is, if the server said so.
    pub(super) fn len(&self) -> Option<u64> {
        match self.end {
            End::After(len) => Some(len),
            End::Over => Some(0),
            _ => None,
        }
    }

    /// The next bytes of the body. None are its end.
    pub(super) fn next(&mut self) -> Result<&[u8], Failure> {
        let left = match self.end {
            End::Over | End::After(0) => return Ok(&[]),
            End::After(left) => left,
            End::Close => u64::MAX,
            End::Chunks { left: 0, is_first } => {
                let left = self.chunk(is_first)?;
                if left == 0 {
                    self.end = End::Over;
                    return Ok(&[]);
                }
                left
            }
            End::Chunks { left, .. } => left,
        };
        if self.at == self.bytes.len() && !self.more()? {
            return if self.end == End::Close {
                self.end = End::Over;
                Ok(&[])
            } else {
                Err(Failure::ConnectionLost)
            };
        }
        let waiting = (self.bytes.len() - self.at) as u64;
        let count = waiting.min(left);
        self.end = match self.end {
            End::After(_) => End::After(left - count),
            End::Chunks { .. } => End::Chunks {
                left: left - count,
                is_first: false,
            },
            other => other,
        };
        let from = self.at;
        self.at += count as usize;
        Ok(&self.bytes[from..self.at])
    }

    /// The length of the next chunk. The one with none is the last, and what
    /// may follow it is not read, because the connection closes.
    fn chunk(&mut self, is_first: bool) -> Result<u64, Failure> {
        if !is_first && !self.line()?.is_empty() {
            return Err(MALFORMED);
        }
        let line = self.line()?;
        let digits = line.split(|&byte| byte == b';').next().unwrap_or_default();
        let digits = std::str::from_utf8(digits).map_err(|_| MALFORMED)?.trim();
        let is_number = digits.bytes().all(|byte| byte.is_ascii_hexdigit());
        if digits.is_empty() || !is_number {
            return Err(MALFORMED);
        }
        u64::from_str_radix(digits, 16).map_err(|_| MALFORMED)
    }

    /// A line without its end.
    fn line(&mut self) -> Result<Vec<u8>, Failure> {
        loop {
            let waiting = &self.bytes[self.at..];
            if let Some(len) = waiting.windows(2).position(|pair| pair == b"\r\n") {
                let line = waiting[..len].to_vec();
                self.at += len + 2;
                return Ok(line);
            }
            if waiting.len() > MOST_LINE {
                return Err(MALFORMED);
            }
            if !self.more()? {
                return Err(Failure::ConnectionLost);
            }
        }
    }
}

fn end(head: &Head, method: &str) -> Result<End, Failure> {
    if method.eq_ignore_ascii_case("HEAD") || matches!(head.status, 204 | 304) {
        return Ok(End::Over);
    }
    let all = |name: &str| {
        let found = head.headers.iter().filter(move |(known, _)| known == name);
        found.map(|(_, value)| value.as_str()).collect::<Vec<_>>()
    };
    let codings = all("transfer-encoding");
    if !codings.is_empty() {
        // Only one coding is known here, and the last one marks the end.
        let is_chunked = codings.len() == 1 && codings[0].eq_ignore_ascii_case("chunked");
        return if is_chunked {
            Ok(End::Chunks {
                left: 0,
                is_first: true,
            })
        } else {
            Err(MALFORMED)
        };
    }
    let lengths = all("content-length");
    let mut lengths = lengths.iter().flat_map(|value| value.split(','));
    let Some(first) = lengths.next().map(str::trim) else {
        return Ok(End::Close);
    };
    let is_number = !first.is_empty() && first.bytes().all(|byte| byte.is_ascii_digit());
    if !is_number || lengths.any(|other| other.trim() != first) {
        return Err(MALFORMED);
    }
    first.parse().map(End::After).map_err(|_| MALFORMED)
}
