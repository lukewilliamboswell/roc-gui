//! The clipboard, and links to other places.

use super::files;
use crate::edges::Edges;
use roc_gui_services::access::Access;
pub use roc_gui_services::elsewhere::KINDS;
use roc_gui_services::elsewhere::{
    Copy, NotCopied, NotOpened, OPEN_FILE, OPEN_URL, PNG, SHOW_FILE, copied, file, opened, url,
};
use roc_gui_services::page_files::NOT_GRANTED;
use roc_gui_wire::batch::Call;
use roc_gui_workers::service::{Answer, Outbox, Service};
use std::rc::Rc;
use std::sync::Arc;
use wasm_bindgen_futures::{JsFuture, spawn_local};

pub struct Desktop {
    pub access: Rc<Access>,
    pub edges: Edges,
    pub outbox: Arc<Outbox>,
}

impl Desktop {
    fn copy(&self, id: u64, call: &Call) -> Result<(), String> {
        if !self.access.clipboard() {
            self.outbox.send(Answer::last(id, NOT_GRANTED, Vec::new()));
            return Ok(());
        }
        let (edges, outbox) = (self.edges.clone(), self.outbox.clone());
        let part = match Copy::decode(call)? {
            Copy::Picture(part) => part,
            Copy::Text(text) => {
                // The browser wants this within the person's click.
                let copying = edges.copy_text(&text);
                spawn_local(async move {
                    let result = JsFuture::from(copying).await;
                    let result = result.map(drop).map_err(|_| NotCopied::Unavailable);
                    outbox.send(copied(id, result));
                });
                return Ok(());
            }
        };
        let png = files::blob(&part)?;
        spawn_local(async move {
            let head = match png.slice_with_f64_and_f64(0., PNG.len() as f64) {
                Ok(head) => JsFuture::from(head.array_buffer()).await,
                Err(error) => Err(error),
            };
            let result = match head {
                Err(_) => Err(NotCopied::Unreadable),
                Ok(head) if js_sys::Uint8Array::new(&head).to_vec() != PNG => {
                    Err(NotCopied::NotAPicture)
                }
                Ok(_) => {
                    let copied = JsFuture::from(edges.copy_picture(&png)).await;
                    copied.map(drop).map_err(|_| NotCopied::Unavailable)
                }
            };
            outbox.send(copied(id, result));
        });
        Ok(())
    }

    fn open_url(&self, id: u64, call: &Call) -> Result<(), String> {
        self.outbox.send(match url(call)? {
            None => opened(id, Err(NotOpened::InvalidUrl)),
            Some(url) if !self.access.scheme(url.scheme()) => {
                Answer::last(id, NOT_GRANTED, Vec::new())
            }
            Some(url) => {
                self.edges.open(url.as_str());
                opened(id, Ok(()))
            }
        });
        Ok(())
    }

    /// A browser keeps to itself where a file is on the disk.
    fn open_file(&self, id: u64, call: &Call) -> Result<(), String> {
        file(call)?;
        let is_granted = if call.kind == OPEN_FILE {
            self.access.open_files()
        } else {
            self.access.files()
        };
        self.outbox.send(if is_granted {
            opened(id, Err(NotOpened::Unavailable))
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
