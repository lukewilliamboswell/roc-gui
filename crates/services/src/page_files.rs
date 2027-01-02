//! The files that the page holds, as its requests and their answers have them,
//! and what a pick of files takes.

use roc_gui_wire::reader::put_str;
use roc_gui_workers::files::{FILES, FileData, Held, KIND, Part};
use roc_gui_workers::handles::slot::Owner;
use roc_gui_workers::handles::token::Token;
use roc_gui_workers::service::Answer;
use std::sync::Arc;

/// The requests for what the person gives, and for saving where they choose.
pub const KINDS: [u16; 3] = [PICK_FILES, PICK_FOLDER, 65];
pub const PICK_FILES: u16 = 59;
pub const PICK_FOLDER: u16 = 60;

/// The person took the grant back, or the application never had it.
pub const NOT_GRANTED: u16 = 253;
/// Something about files did not work. One byte says why.
pub const FAILED: u16 = 13;
/// What the host can't do at all, as [`FAILED`] numbers it.
pub const UNAVAILABLE: u8 = 3;
pub const FILE: u16 = 41;
pub const CANCELED: u16 = 42;
pub const PICKED_FILES: u16 = 75;

/// The most files and folders that the page holds.
pub const MOST_ON_PAGE: u32 = 4096;

/// The media type that a file's name says, or nothing.
pub fn mime(name: &str) -> String {
    let guess = mime_guess::from_path(name);
    guess.first_raw().unwrap_or_default().to_owned()
}

/// Which files a dialog takes. A line for each: `.csv`, `audio`, `image` or
/// `video`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter(Vec<String>);

impl Filter {
    pub fn parse(lines: &str) -> Result<Self, String> {
        let is_known = |line: &&str| {
            matches!(*line, "audio" | "image" | "video")
                || line.strip_prefix('.').is_some_and(|end| !end.is_empty())
        };
        match lines.lines().find(|line| !is_known(line)) {
            Some(line) => Err(format!("{line:?} is no filter for files")),
            None => Ok(Self(lines.lines().map(str::to_owned).collect())),
        }
    }

    pub fn takes(&self, name: &str) -> bool {
        let lower = name.to_ascii_lowercase();
        let mime = mime(&lower);
        let class = mime.split('/').next().unwrap_or_default();
        let matches = |line: &String| match line.strip_prefix('.') {
            Some(_) => lower.ends_with(line.as_str()) && lower.len() > line.len(),
            None => class == line,
        };
        self.0.is_empty() || self.0.iter().any(matches)
    }
}

/// `size:u64 name:str mime:str`, which stands for a file beside its handle.
pub fn put_file(out: &mut Vec<u8>, data: &FileData) {
    out.extend(data.size.to_le_bytes());
    put_str(out, &data.name);
    put_str(out, &data.mime);
}

/// An answer that is one file, or that the page holds too many.
pub fn file_answer(id: u64, data: FileData) -> Answer {
    let mut body = Vec::new();
    put_file(&mut body, &data);
    let mut answer = Answer::last(id, FILE, body);
    let held = Held::File(Part::whole(Arc::new(data)));
    if answer.handles.mint(&FILES, held).is_err() {
        return Answer::last(id, FAILED, vec![7]);
    }
    answer
}

/// The file that a request brings, narrowed to a part. The error is a sentence
/// about a request that the platform should not have made.
pub fn page_part(handles: &[u64], start: u64, len: u64) -> Result<Part, String> {
    let &[token] = handles else {
        return Err("a request about a file brings one handle".into());
    };
    page_file(token)?
        .part(start, len)
        .ok_or_else(|| "a request names bytes that its file does not have".into())
}

pub fn page_file(token: u64) -> Result<Part, String> {
    let token = Token(token);
    if token.kind() != KIND {
        return Err("a request about a file brings a handle of another kind".into());
    }
    let of_page = |owner| owner == Owner::Page;
    let part = FILES.with(token, &of_page, |held| held.file().cloned());
    part.ok()
        .flatten()
        .ok_or_else(|| "a request brings a file that is closed".into())
}
