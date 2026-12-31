//! Bytes that have come and that the program has not read yet.

use crate::calls::{done, numbered};
use crate::job::Stopped;

/// The most bytes of a line, without its end.
pub(crate) const MOST_LINE: usize = 1 << 20;

/// How much to ask the system for at once.
pub(crate) const PIECE: usize = 64 << 10;

#[derive(Debug, Default)]
pub(crate) struct Incoming {
    bytes: Vec<u8>,
    /// Those before are read.
    start: usize,
    /// There is no line end between `start` and here.
    searched: usize,
}

#[derive(Debug, PartialEq, Eq)]
enum Line {
    Whole(Vec<u8>),
    /// Its end has not come.
    Open,
    TooLong,
}

/// Answer what `take` finds, and wait with `more` as long as that is nothing.
/// `more` answers what to tell the program when nothing comes any more.
pub(crate) fn wait_for_some(
    mut take: impl FnMut() -> Option<Vec<u8>>,
    mut more: impl FnMut() -> Result<Option<Vec<u8>>, Stopped>,
) -> Result<Vec<u8>, Stopped> {
    loop {
        if let Some(answer) = take() {
            return Ok(answer);
        }
        if let Some(answer) = more()? {
            return Ok(answer);
        }
    }
}

impl Incoming {
    pub(crate) fn is_empty(&self) -> bool {
        self.start == self.bytes.len()
    }

    pub(crate) fn push(&mut self, bytes: &[u8]) {
        if self.start > 0 {
            self.bytes.drain(..self.start);
            self.searched -= self.start;
            self.start = 0;
        }
        self.bytes.extend_from_slice(bytes);
    }

    /// Up to `most` bytes.
    pub(crate) fn take(&mut self, most: usize) -> Vec<u8> {
        let end = self.bytes.len().min(self.start.saturating_add(most));
        let taken = self.bytes[self.start..end].to_vec();
        self.skip_to(end);
        taken
    }

    /// Answer up to `most` bytes, if there are any.
    pub(crate) fn answer_some(&mut self, most: usize) -> Option<Vec<u8>> {
        (!self.is_empty()).then(|| done(&self.take(most)))
    }

    /// Answer the next line if it is there, or the limit under `too_long`.
    pub(crate) fn answer_line(&mut self, too_long: u8) -> Option<Vec<u8>> {
        match self.line() {
            Line::Whole(line) => Some(done(&line)),
            Line::TooLong => Some(numbered(too_long, MOST_LINE as u64)),
            Line::Open => None,
        }
    }

    fn skip_to(&mut self, at: usize) {
        self.start = at;
        self.searched = self.searched.max(at);
        if self.is_empty() {
            *self = Self::default();
        }
    }

    /// The next line without its `\n` or `\r\n`. One that is too long stays.
    fn line(&mut self) -> Line {
        let found = self.bytes[self.searched..]
            .iter()
            .position(|&byte| byte == b'\n');
        let end = match found {
            Some(offset) => self.searched + offset,
            None => {
                self.searched = self.bytes.len();
                // The last byte may belong to the line's end.
                return if self.searched - self.start > MOST_LINE + 1 {
                    Line::TooLong
                } else {
                    Line::Open
                };
            }
        };
        self.searched = end;
        let mut line = &self.bytes[self.start..end];
        line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.len() > MOST_LINE {
            return Line::TooLong;
        }
        let line = line.to_vec();
        self.skip_to(end + 1);
        Line::Whole(line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_come_out_whole_however_the_bytes_came_in() {
        let mut incoming = Incoming::default();
        let mut lines = Vec::new();
        for byte in b"one\r\n\ntwo\rx\nrest" {
            incoming.push(&[*byte]);
            while let Line::Whole(line) = incoming.line() {
                lines.push(String::from_utf8(line).unwrap());
            }
        }
        assert_eq!(lines, ["one", "", "two\rx"]);
        assert_eq!(incoming.take(2), b"re");
        incoming.push(b"!\n");
        assert_eq!(incoming.line(), Line::Whole(b"st!".to_vec()));
        assert!(incoming.is_empty());
    }

    #[test]
    fn a_line_has_a_limit_and_a_long_one_stays() {
        let mut incoming = Incoming::default();
        incoming.push(&vec![b'a'; MOST_LINE]);
        assert_eq!(incoming.line(), Line::Open);
        incoming.push(b"\r\n");
        assert_eq!(incoming.line(), Line::Whole(vec![b'a'; MOST_LINE]));
        incoming.push(&vec![b'a'; MOST_LINE + 1]);
        incoming.push(b"\n");
        assert_eq!(incoming.line(), Line::TooLong);
        assert_eq!(incoming.line(), Line::TooLong);
        assert_eq!(incoming.take(usize::MAX).len(), MOST_LINE + 2);
    }
}
