//! SHA-256 digests of files that the page holds.

use crate::lock;
use crate::page_files::page_file;
use roc_gui_wire::batch::Call;
use roc_gui_wire::reader::Reader;
use roc_gui_workers::blocking;
use roc_gui_workers::files::Part;
use roc_gui_workers::handles::PageHandles;
use roc_gui_workers::service::{Answer, Outbox, Service};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub const KINDS: [u16; 1] = [13];

const DIGESTS: u16 = 18;

const MOST_BYTES: u64 = 256 << 20;
const PIECE: u64 = 1 << 20;

#[derive(Clone)]
pub struct Digests {
    outbox: Arc<Outbox>,
    /// Set for a request that was cancelled.
    open: Arc<Mutex<HashMap<u64, Arc<AtomicBool>>>>,
}

/// One request under way.
struct Job {
    id: u64,
    /// The place of the next file in the request.
    at: u32,
    /// The files that are left, the next one last.
    parts: Vec<Part>,
    digests: Digests,
    cancelled: Arc<AtomicBool>,
}

impl Digests {
    pub fn new(outbox: Arc<Outbox>) -> Self {
        Self {
            outbox,
            open: Arc::default(),
        }
    }
}

/// The digest of one file, `None` once nobody waits for it. A reason is
/// numbered as the answer has it.
fn digest(part: &Part, is_cancelled: &AtomicBool) -> Option<Result<[u8; 32], u8>> {
    if part.len > MOST_BYTES {
        return Some(Err(2));
    }
    let mut hash = Sha256::new();
    let (mut at, end) = (part.start, part.start + part.len);
    loop {
        if is_cancelled.load(Ordering::Relaxed) {
            return None;
        }
        let len = PIECE.min(end - at);
        match part.data.read(at, len) {
            Ok(bytes) => hash.update(&bytes),
            Err(_) => return Some(Err(1)),
        }
        at += len;
        if at == end {
            return Some(Ok(hash.finalize().into()));
        }
    }
}

impl Job {
    /// Digest the next file and go on with the rest later, so that others get
    /// their turn on the threads.
    fn work(mut self) {
        let mut body = Vec::new();
        if let Some(part) = self.parts.pop() {
            let Some(result) = digest(&part, &self.cancelled) else {
                return;
            };
            body.extend(self.at.to_le_bytes());
            match result {
                Ok(digest) => {
                    body.push(0);
                    body.extend(digest);
                }
                Err(why) => body.push(why),
            }
        }
        let last = self.parts.is_empty();
        if last {
            lock(&self.digests.open).remove(&self.id);
        }
        self.digests.outbox.send(Answer {
            id: self.id,
            last,
            tag: DIGESTS,
            body,
            handles: PageHandles::default(),
        });
        if !last {
            self.at += 1;
            blocking::submit(move || self.work());
        }
    }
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
        parts.reverse();
        let cancelled = Arc::new(AtomicBool::new(false));
        lock(&self.open).insert(id, cancelled.clone());
        let job = Job {
            id,
            at: 0,
            parts,
            digests: self.clone(),
            cancelled,
        };
        blocking::submit(move || job.work());
        Ok(())
    }

    fn cancel(&self, id: u64) {
        if let Some(cancelled) = lock(&self.open).remove(&id) {
            cancelled.store(true, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::given::tests::{give, given};
    use crate::tests::{Page, with_handles};
    use std::rc::Rc;

    #[test]
    fn each_file_has_a_digest() {
        let page = Page::new();
        page.add(&KINDS, Rc::new(Digests::new(page.outbox.clone())));
        let handles = [give(given("a", b"xabcx")), give(given("b", b""))].concat();
        let mut body = vec![1];
        for number in [1u64, 3, 0, 0] {
            body.extend(number.to_le_bytes());
        }
        page.ask(1, with_handles(13, body, handles));
        let mut answers = Vec::new();
        while answers.last().is_none_or(|answer: &Answer| !answer.last) {
            answers.extend(page.wait());
        }
        assert_eq!(answers.len(), 2);
        assert_eq!(answers[0].body[..5], [0, 0, 0, 0, 0]);
        assert_eq!(answers[0].body[5..], Sha256::digest(b"abc")[..]);
        assert_eq!(answers[1].body[5..], Sha256::digest(b"")[..]);
        let (_, body, _) = page.answer(2, with_handles(13, vec![1], Vec::new()));
        assert!(body.is_empty());
        assert!(page.try_ask(3, with_handles(13, vec![1], vec![1])).is_err());
    }
}
