//! Files that the application ships. They are on the site beside it.

use super::files;
use crate::edges::Edges;
use roc_gui_services::page_files::{FAILED, UNAVAILABLE, file_answer, mime};
use roc_gui_wire::batch::Call;
use roc_gui_wire::reader::Reader;
use roc_gui_workers::service::{Answer, Outbox, Service};
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::{JsFuture, spawn_local};

pub const KINDS: [u16; 1] = [204];

pub struct Assets {
    pub edges: Edges,
    pub outbox: Arc<Outbox>,
    pub open: Rc<RefCell<HashSet<u64>>>,
}

impl Service for Assets {
    fn request(&self, id: u64, call: Call) -> Result<(), String> {
        let mut body = Reader::new(&call.body);
        let path = body.str()?;
        if !body.done() {
            return Err("a request for an asset has bytes after its end".into());
        }
        let Some(fetched) = self.edges.asset(&path) else {
            return Err(format!("the asset {path:?} does not exist"));
        };
        self.open.borrow_mut().insert(id);
        let (open, outbox) = (self.open.clone(), self.outbox.clone());
        spawn_local(async move {
            let fetched = JsFuture::from(fetched).await;
            if !open.borrow_mut().remove(&id) {
                return;
            }
            outbox.send(match fetched {
                Ok(blob) => {
                    let name = path.rsplit('/').next().unwrap_or(&path);
                    let data = files::file(name.into(), mime(name), blob.unchecked_into());
                    file_answer(id, data.of_the_application())
                }
                Err(_) => Answer::last(id, FAILED, vec![UNAVAILABLE]),
            });
        });
        Ok(())
    }

    fn cancel(&self, id: u64) {
        self.open.borrow_mut().remove(&id);
    }
}
