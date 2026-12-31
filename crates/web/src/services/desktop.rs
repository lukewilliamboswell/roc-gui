//! The clipboard, and links to other places.

use super::files;
use crate::edges::Edges;
use roc_gui_services::access::Access;
use roc_gui_services::page_files::{NOT_GRANTED, page_part};
use roc_gui_wire::batch::Call;
use roc_gui_wire::reader::Reader;
use roc_gui_workers::service::{Answer, Outbox, Service};
use std::rc::Rc;
use std::sync::Arc;
use wasm_bindgen_futures::{JsFuture, spawn_local};

pub const KINDS: [u16; 5] = [COPY_TEXT, COPY_PICTURE, OPEN_URL, OPEN_FILE, SHOW_FILE];

const COPY_TEXT: u16 = 19;
const COPY_PICTURE: u16 = 64;
const OPEN_URL: u16 = 228;
const OPEN_FILE: u16 = 229;
const SHOW_FILE: u16 = 230;

const COPIED: u16 = 265;
const NOT_COPIED: u16 = 266;
const OPENED: u16 = 260;
const NOT_OPENED: u16 = 261;
const INVALID_URL: u8 = 1;
const NOT_SAVED: u8 = 4;

const MOST_TEXT: usize = 1 << 20;
const MOST_PICTURE: u64 = 32 << 20;
const MOST_URL: usize = 4096;

const PNG: [u8; 8] = *b"\x89PNG\r\n\x1a\n";

pub struct Desktop {
    pub access: Rc<Access>,
    pub edges: Edges,
    pub outbox: Arc<Outbox>,
}

/// Why something is not on the clipboard, as tag 266 numbers it.
enum NotCopied {
    Unavailable = 1,
    NotAPicture = 2,
    Unreadable = 3,
}

impl Desktop {
    fn copy(&self, id: u64, call: &Call) -> Result<(), String> {
        let mut body = Reader::new(&call.body);
        if !self.access.clipboard() {
            self.outbox.send(Answer::last(id, NOT_GRANTED, Vec::new()));
            return Ok(());
        }
        let (edges, outbox) = (self.edges.clone(), self.outbox.clone());
        let answer = move |copied: Result<(), NotCopied>| {
            outbox.send(match copied {
                Ok(()) => Answer::last(id, COPIED, Vec::new()),
                Err(why) => Answer::last(id, NOT_COPIED, vec![why as u8]),
            });
        };
        if call.kind == COPY_TEXT {
            let text = body.str()?;
            let form = body.u8()?;
            if form != 0 || !body.done() || text.len() > MOST_TEXT {
                return Err("a copy of a text is malformed".into());
            }
            // The browser wants this within the person's click.
            let copied = edges.copy_text(&text);
            spawn_local(async move {
                let copied = JsFuture::from(copied).await;
                answer(copied.map(drop).map_err(|_| NotCopied::Unavailable));
            });
            return Ok(());
        }
        let form = body.u8()?;
        let (start, len) = (body.u64()?, body.u64()?);
        if form != 1 || !body.done() || len > MOST_PICTURE {
            return Err("a copy of a picture is malformed".into());
        }
        let png = files::blob(&page_part(&call.handles, start, len)?)?;
        spawn_local(async move {
            let head = png.slice_with_f64_and_f64(0., PNG.len() as f64);
            let head = match head {
                Ok(head) => JsFuture::from(head.array_buffer()).await,
                Err(error) => Err(error),
            };
            answer(match head {
                Err(_) => Err(NotCopied::Unreadable),
                Ok(head) if js_sys::Uint8Array::new(&head).to_vec() != PNG => {
                    Err(NotCopied::NotAPicture)
                }
                Ok(_) => {
                    let copied = JsFuture::from(edges.copy_picture(&png)).await;
                    copied.map(drop).map_err(|_| NotCopied::Unavailable)
                }
            });
        });
        Ok(())
    }

    fn open_url(&self, id: u64, call: &Call) -> Result<(), String> {
        let mut body = Reader::new(&call.body);
        let text = body.str()?;
        if !body.done() {
            return Err("a URL to open has bytes after its end".into());
        }
        let url = Some(&text).filter(|text| text.len() <= MOST_URL);
        let url = url.and_then(|text| web_sys::Url::new(text).ok());
        // A file is not on the web, and a script would run in the page.
        let is_barred = |url: &web_sys::Url| ["file:", "javascript:"].contains(&&*url.protocol());
        self.outbox.send(match url.filter(|url| !is_barred(url)) {
            None => Answer::last(id, NOT_OPENED, vec![INVALID_URL]),
            Some(url) if !self.access.scheme(url.protocol().trim_end_matches(':')) => {
                Answer::last(id, NOT_GRANTED, Vec::new())
            }
            Some(url) => {
                self.edges.open(&url.href());
                Answer::last(id, OPENED, Vec::new())
            }
        });
        Ok(())
    }

    /// A browser keeps to itself where a file is on the disk, so each is one
    /// that has no place there, as a file that a job made has none.
    fn open_file(&self, id: u64, call: &Call) -> Result<(), String> {
        page_part(&call.handles, 0, 0)?;
        let is_granted = if call.kind == OPEN_FILE {
            self.access.open_files()
        } else {
            self.access.files()
        };
        self.outbox.send(if is_granted {
            Answer::last(id, NOT_OPENED, vec![NOT_SAVED])
        } else {
            Answer::last(id, NOT_GRANTED, Vec::new())
        });
        Ok(())
    }
}

impl Service for Desktop {
    fn request(&self, id: u64, call: Call) -> Result<(), String> {
        match call.kind {
            OPEN_URL => self.open_url(id, &call),
            OPEN_FILE | SHOW_FILE => self.open_file(id, &call),
            _ => self.copy(id, &call),
        }
    }

    /// A copy goes on when nobody waits for it.
    fn cancel(&self, _: u64) {}
}
