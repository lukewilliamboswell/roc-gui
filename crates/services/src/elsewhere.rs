//! What an application gives to other programs, on the wire: copies for the
//! clipboard, links and files.

use crate::page_files::{page_file, page_part};
use roc_gui_wire::batch::Call;
use roc_gui_wire::reader::Reader;
use roc_gui_workers::files::Part;
use roc_gui_workers::service::Answer;
use url::Url;

/// The requests. Ending the application is not among them.
pub const KINDS: [u16; 5] = [COPY_TEXT, COPY_PICTURE, OPEN_URL, OPEN_FILE, SHOW_FILE];
pub const COPY_TEXT: u16 = 19;
pub const COPY_PICTURE: u16 = 64;
pub const OPEN_URL: u16 = 228;
pub const OPEN_FILE: u16 = 229;
pub const SHOW_FILE: u16 = 230;

pub const COPIED: u16 = 265;
pub const NOT_COPIED: u16 = 266;
pub const OPENED: u16 = 260;
pub const NOT_OPENED: u16 = 261;

const MOST_TEXT: usize = 1 << 20;
const MOST_PICTURE: u64 = 32 << 20;
const MOST_URL: usize = 4096;

/// How a PNG file starts.
pub const PNG: [u8; 8] = *b"\x89PNG\r\n\x1a\n";

/// Why something is not on the clipboard, as tag 266 numbers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotCopied {
    Unavailable = 1,
    NotAPicture = 2,
    Unreadable = 3,
    Replaced = 6,
}

/// Why nothing opened, as tag 261 numbers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotOpened {
    InvalidUrl = 1,
    /// The host knows of no place where files are.
    Unavailable = 2,
    Gone = 3,
    /// The application has the file, and the person does not.
    NotSaved = 4,
}

pub enum Copy {
    Text(String),
    Picture(Part),
}

impl Copy {
    /// The error is a sentence about a request that the platform should not
    /// have made.
    pub fn decode(call: &Call) -> Result<Self, String> {
        let mut body = Reader::new(&call.body);
        if call.kind == COPY_TEXT {
            let text = body.str()?;
            let form = body.u8()?;
            if form != 0 || !body.done() || text.len() > MOST_TEXT {
                return Err("a copy of a text is malformed".into());
            }
            return Ok(Self::Text(text));
        }
        let form = body.u8()?;
        let (start, len) = (body.u64()?, body.u64()?);
        if form != 1 || !body.done() || len > MOST_PICTURE {
            return Err("a copy of a picture is malformed".into());
        }
        Ok(Self::Picture(page_part(&call.handles, start, len)?))
    }
}

pub fn copied(id: u64, copied: Result<(), NotCopied>) -> Answer {
    match copied {
        Ok(()) => Answer::last(id, COPIED, Vec::new()),
        Err(why) => Answer::last(id, NOT_COPIED, vec![why as u8]),
    }
}

pub fn opened(id: u64, opened: Result<(), NotOpened>) -> Answer {
    match opened {
        Ok(()) => Answer::last(id, OPENED, Vec::new()),
        Err(why) => Answer::last(id, NOT_OPENED, vec![why as u8]),
    }
}

/// The URL that a request wants open. The outer error is as for
/// [`Copy::decode`].
pub fn url(call: &Call) -> Result<Option<Url>, String> {
    let mut body = Reader::new(&call.body);
    let text = body.str()?;
    if !body.done() {
        return Err("a URL to open has bytes after its end".into());
    }
    Ok(address(&text))
}

/// An absolute URL. One that is about a server names it. A file is no link, and
/// a script would run in the page of a browser.
fn address(text: &str) -> Option<Url> {
    let url = Url::parse(text).ok()?;
    let has_host = url.host_str().is_some_and(|host| !host.is_empty());
    let needs_host = matches!(url.scheme(), "http" | "https" | "ftp" | "ws" | "wss");
    let is_barred = matches!(url.scheme(), "file" | "javascript");
    let is_fine = text.len() <= MOST_URL && (has_host || !needs_host) && !is_barred;
    is_fine.then_some(url)
}

/// The file that a request is about. A part stands for its whole file.
pub fn file(call: &Call) -> Result<Part, String> {
    match call.handles[..] {
        [token] => page_file(token),
        _ => Err("a request about a file brings one handle".into()),
    }
}
