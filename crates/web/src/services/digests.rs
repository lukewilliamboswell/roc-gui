//! SHA-256 digests of files that the page holds.

use super::files;
use js_sys::Uint8Array;
use roc_gui_services::page_files::page_file;
use roc_gui_wire::batch::Call;
use roc_gui_wire::reader::Reader;
use roc_gui_workers::files::Part;
use roc_gui_workers::handles::PageHandles;
use roc_gui_workers::service::{Answer, Outbox, Service};
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use wasm_bindgen_futures::{JsFuture, spawn_local};

pub const KINDS: [u16; 1] = [13];

const DIGESTS: u16 = 18;

const MOST_BYTES: u64 = 256 << 20;
/// How much is read and digested before the page gets its turn.
const PIECE: u64 = 1 << 20;

const UNREADABLE: u8 = 1;
const TOO_LARGE: u8 = 2;

pub struct Digests {
    pub outbox: Arc<Outbox>,
    pub open: Rc<RefCell<HashSet<u64>>>,
}

/// A reason is numbered as the answer has it.
async fn digest(part: &Part, is_wanted: impl Fn() -> bool) -> Result<[u8; 32], u8> {
    if part.len > MOST_BYTES {
        return Err(TOO_LARGE);
    }
    let mut hash = Sha256::new();
    let mut at = 0;
    while at < part.len && is_wanted() {
        let len = PIECE.min(part.len - at);
        let piece = part.part(part.start + at, len).ok_or(UNREADABLE)?;
        let piece = files::blob(&piece).map_err(|_| UNREADABLE)?;
        let bytes = JsFuture::from(piece.array_buffer()).await;
        let bytes = Uint8Array::new(&bytes.map_err(|_| UNREADABLE)?).to_vec();
        if bytes.len() as u64 != len {
            return Err(UNREADABLE);
        }
        hash.update(&bytes);
        at += len;
    }
    Ok(hash.finalize().into())
}

impl Service for Digests {
    fn request(&self, id: u64, call: Call) -> Result<(), String> {
        let mut body = Reader::new(&call.body);
        if body.u8()? != 1 {
            return Err("a request for digests has an unknown form".into());
        }
        let mut parts = Vec::with_capacity(call.handles.len());
        for &token in &call.handles {
            let part = page_file(token)?.part(body.u64()?, body.u64()?);
            parts.push(part.ok_or("a digest is of bytes that its file does not have")?);
        }
        if !body.done() {
            return Err("a request for digests has bytes after its end".into());
        }
        self.open.borrow_mut().insert(id);
        let (open, outbox) = (self.open.clone(), self.outbox.clone());
        spawn_local(async move {
            let is_wanted = || open.borrow().contains(&id);
            let send = |last, body| {
                if last {
                    open.borrow_mut().remove(&id);
                }
                outbox.send(Answer {
                    id,
                    last,
                    tag: DIGESTS,
                    body,
                    handles: PageHandles::default(),
                });
            };
            if parts.is_empty() {
                return send(true, Vec::new());
            }
            for (at, part) in parts.iter().enumerate() {
                let digest = digest(part, is_wanted).await;
                if !is_wanted() {
                    return;
                }
                let mut body = (at as u32).to_le_bytes().to_vec();
                match digest {
                    Ok(digest) => {
                        body.push(0);
                        body.extend(digest);
                    }
                    Err(why) => body.push(why),
                }
                send(at + 1 == parts.len(), body);
            }
        });
        Ok(())
    }

    fn cancel(&self, id: u64) {
        self.open.borrow_mut().remove(&id);
    }
}
