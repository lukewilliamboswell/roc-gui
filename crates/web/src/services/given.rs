//! Files that the person chooses in the browser's dialog.

use super::files;
use crate::edges::Edges;
use roc_gui_services::access::Access;
use roc_gui_services::page_files::{
    CANCELED, FAILED, Filter, MOST_ON_PAGE, NOT_GRANTED, PICKED_FILES, UNAVAILABLE, mime, put_file,
};
use roc_gui_wire::batch::Call;
use roc_gui_wire::reader::Reader;
use roc_gui_workers::files::{FILES, Held, Part};
use roc_gui_workers::handles::PageHandles;
use roc_gui_workers::service::{Answer, Outbox, Service};
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::{JsFuture, spawn_local};

pub struct Given {
    pub access: Rc<Access>,
    pub edges: Edges,
    pub outbox: Arc<Outbox>,
    /// Requests whose dialog may still be open.
    pub open: Rc<RefCell<HashSet<u64>>>,
}

/// Handles to what the person gave, and what the program reads beside them.
/// `None` is what a page can't have.
pub fn received(
    chosen: impl Iterator<Item = Option<web_sys::File>>,
    filter: &Filter,
) -> (PageHandles, Vec<u8>) {
    let mut handles = PageHandles::default();
    let mut records = Vec::new();
    let mut refused = 0_u32;
    for file in chosen {
        let has_room = (handles.tokens().len() as u32) < MOST_ON_PAGE;
        let mut record = Vec::new();
        let is_held = has_room
            && file.is_some_and(|file| {
                let name = file.name();
                filter.takes(&name) && {
                    let data = files::file(name.clone(), mime(&name), file.into());
                    put_file(&mut record, &data);
                    let held = Held::File(Part::whole(Arc::new(data)));
                    handles.mint(&FILES, held).is_ok()
                }
            });
        if is_held {
            records.append(&mut record);
        } else {
            refused += 1;
        }
    }
    let mut body = (handles.tokens().len() as u32).to_le_bytes().to_vec();
    body.extend(refused.to_le_bytes());
    body.append(&mut records);
    (handles, body)
}

impl Service for Given {
    fn request(&self, id: u64, call: Call) -> Result<(), String> {
        if !self.access.files() {
            self.outbox.send(Answer::last(id, NOT_GRANTED, Vec::new()));
            return Ok(());
        }
        let mut body = Reader::new(&call.body);
        let multiple = body.u8()? == 1;
        let lines = body.string()?;
        let filter = Filter::parse(lines)?;
        if !body.done() {
            return Err("a pick of files has bytes after its end".into());
        }
        let accept: Vec<String> = lines
            .lines()
            .map(|line| match line.strip_prefix('.') {
                Some(_) => line.to_owned(),
                None => format!("{line}/*"),
            })
            .collect();
        let chosen = self.edges.pick(multiple, &accept.join(","));
        self.open.borrow_mut().insert(id);
        let (open, outbox) = (self.open.clone(), self.outbox.clone());
        spawn_local(async move {
            let chosen = JsFuture::from(chosen).await;
            if !open.borrow_mut().remove(&id) {
                return;
            }
            outbox.send(match chosen {
                Err(_) => Answer::last(id, FAILED, vec![UNAVAILABLE]),
                Ok(none) if none.is_null() => Answer::last(id, CANCELED, Vec::new()),
                Ok(chosen) => {
                    let chosen: js_sys::Array = chosen.unchecked_into();
                    let chosen = chosen.iter().map(|file| Some(file.unchecked_into()));
                    let (handles, body) = received(chosen, &filter);
                    Answer {
                        handles,
                        ..Answer::last(id, PICKED_FILES, body)
                    }
                }
            });
        });
        Ok(())
    }

    /// The dialog stays until the person closes it, and what they choose is
    /// left alone.
    fn cancel(&self, id: u64) {
        self.open.borrow_mut().remove(&id);
    }
}
