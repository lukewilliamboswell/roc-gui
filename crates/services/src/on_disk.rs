//! Local values on the disk. Each is a file of its own, which is written away
//! from the page's thread and replaced whole.

use crate::order::Order;
use crate::place::{Folder, NotWritten, Place, Refusal, file_name};
use crate::storage::{Keep, MOST_VALUE, NAMELESS};
use std::io::{Read, Write};
use std::sync::Arc;

pub struct OnDisk {
    /// `None` when no local key is declared.
    folder: Option<Arc<Folder>>,
    order: Arc<Order>,
}

impl OnDisk {
    pub fn open(has_keys: bool, place: Option<&Place>, order: Arc<Order>) -> Result<Self, String> {
        let folder = if has_keys {
            let folder = place.ok_or(NAMELESS)?.folder("storage");
            let failed = |error| format!("can't open the application's storage: {error}");
            Some(Arc::new(folder.map_err(failed)?))
        } else {
            None
        };
        Ok(Self { folder, order })
    }
}

impl Keep for OnDisk {
    fn read(&self, key: &str) -> Option<String> {
        let folder = self.folder.as_ref().expect("a declared key has a folder");
        read(folder, key).unwrap_or_else(|reason| {
            roc_gui_observe::notice(&format!("the stored value of {key:?} {reason}"));
            None
        })
    }

    fn save(&self, key: String, value: Option<String>) {
        let folder = self.folder.clone().expect("a declared key has a folder");
        self.order.submit(format!("storage {key}"), move || {
            let name = file_name(&key).expect("checked at the start");
            let saved = match value {
                Some(value) => folder.write(&name, |file| {
                    let written = file.write_all(value.as_bytes());
                    written.map_err(|error| NotWritten::of(&error))
                }),
                None => folder.remove(&name).map_err(|error| NotWritten::of(&error)),
            };
            if let Err(why) = saved {
                let why = match why {
                    NotWritten::DiskFull => "the disk is full",
                    NotWritten::NotPermitted => "the system does not permit it",
                    _ => "the disk refused",
                };
                roc_gui_observe::notice(&format!("the value of {key:?} is not saved: {why}"));
            }
        });
    }
}

/// The error continues the sentence "the stored value of …".
fn read(folder: &Folder, key: &str) -> Result<Option<String>, String> {
    let name = file_name(key).expect("checked before");
    let file = match folder.open_file(&name) {
        Ok(file) => file,
        Err(Refusal::NotFound) => return Ok(None),
        Err(refusal) => return Err(format!("can't be opened: {refusal:?}")),
    };
    let mut value = String::new();
    let read = file.take(MOST_VALUE as u64 + 1).read_to_string(&mut value);
    match read {
        Ok(count) if count <= MOST_VALUE => Ok(Some(value)),
        Ok(_) => Err("is too long".into()),
        Err(error) => Err(format!("can't be read: {error}")),
    }
}
