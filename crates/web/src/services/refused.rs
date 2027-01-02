//! Files of a page are those that the person picks and those that answers and
//! jobs bring, and those that the application ships. Folders, places to save
//! to, files that stay between launches and news of changes are unavailable.
//!
//! The answer is the one of a desktop whose disk or dialogs are not there.

use roc_gui_services::access::Access;
use roc_gui_services::page_files::{FAILED, NOT_GRANTED, UNAVAILABLE};
use roc_gui_wire::batch::Call;
use roc_gui_workers::service::{Answer, Outbox, Service};
use std::rc::Rc;
use std::sync::Arc;

/// These ask for files of the person, and so for the grant.
const FILES: [u16; 6] = [60, 65, 66, 205, 206, 207];
/// These ask for files of the application.
const OWN: [u16; 3] = [61, 62, 63];

pub fn kinds() -> Vec<u16> {
    [&FILES[..], &OWN].concat()
}

pub struct Refused {
    pub access: Rc<Access>,
    pub outbox: Arc<Outbox>,
}

impl Service for Refused {
    fn request(&self, id: u64, call: Call) -> Result<(), String> {
        let is_granted = self.access.files() || !FILES.contains(&call.kind);
        self.outbox.send(if is_granted {
            Answer::last(id, FAILED, vec![UNAVAILABLE])
        } else {
            Answer::last(id, NOT_GRANTED, Vec::new())
        });
        Ok(())
    }

    fn cancel(&self, _: u64) {}
}
