//! Small values that stay between launches, or until the application ends.
//!
//! The page's thread reads and writes them in memory, so a value that was set
//! is there for the next read. Each local value is also a file of its own,
//! which is written away from that thread and replaced whole.

use crate::lock;
use crate::order::Order;
use crate::place::{Folder, LONGEST_KEY, NotWritten, Place, file_name};
use roc_gui_wire::batch::Call;
use roc_gui_wire::boot::Declarations;
use roc_gui_wire::reader::Reader;
use roc_gui_workers::service::{Answer, Outbox, Service};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};

pub const KINDS: [u16; 6] = [2, 17, 102, 103, 104, 105];

const VALUE: u16 = 3;
const MISSING: u16 = 4;

/// The longest value, in bytes.
pub const MOST_VALUE: usize = 1 << 20;

/// Values by key, for the keys that the program declares.
struct Values {
    keys: Vec<String>,
    values: Mutex<HashMap<String, String>>,
}

impl Values {
    fn new(keys: &[String]) -> Self {
        Self {
            keys: keys.to_vec(),
            values: Mutex::default(),
        }
    }

    fn check(&self, what: &str, key: &str) -> Result<(), String> {
        if self.keys.iter().any(|known| known == key) {
            Ok(())
        } else {
            Err(format!("the {what} key {key:?} is not declared"))
        }
    }

    fn pairs(&self) -> Vec<(String, String)> {
        let values = lock(&self.values);
        let pair = |key: &String| Some((key.clone(), values.get(key)?.clone()));
        self.keys.iter().filter_map(pair).collect()
    }
}

pub struct Storage {
    local: Values,
    session: Values,
    /// `None` when no local key is declared.
    folder: Option<Arc<Folder>>,
    order: Arc<Order>,
    outbox: Arc<Outbox>,
}

impl Storage {
    /// Read what an earlier launch left.
    pub fn open(
        declared: &Declarations,
        place: &Place,
        order: Arc<Order>,
        outbox: Arc<Outbox>,
    ) -> Result<Self, String> {
        let local = Values::new(&declared.local_keys);
        if let Some(key) = local.keys.iter().find(|key| file_name(key).is_none()) {
            return Err(format!(
                "the storage key {key:?} has more than {LONGEST_KEY} bytes"
            ));
        }
        let folder = if local.keys.is_empty() {
            None
        } else {
            let folder = place.folder("storage");
            Some(Arc::new(folder.map_err(|error| {
                format!("can't open the application's storage: {error}")
            })?))
        };
        for key in &local.keys {
            let folder = folder.as_ref().expect("there are keys");
            match read(folder, key) {
                Ok(Some(value)) => {
                    lock(&local.values).insert(key.clone(), value);
                }
                Ok(None) => {}
                Err(reason) => {
                    roc_gui_observe::notice(&format!("the stored value of {key:?} {reason}"));
                }
            }
        }
        Ok(Self {
            local,
            session: Values::new(&declared.session_keys),
            folder,
            order,
            outbox,
        })
    }

    /// The local values that there are, in the order of their declaration.
    pub fn local(&self) -> Vec<(String, String)> {
        self.local.pairs()
    }

    pub fn session(&self) -> Vec<(String, String)> {
        self.session.pairs()
    }

    pub fn set_local(&self, key: String, value: String) -> Result<(), String> {
        self.local.check("storage", &key)?;
        check_length(&key, &value)?;
        lock(&self.local.values).insert(key.clone(), value.clone());
        self.save(key, Some(value));
        Ok(())
    }

    pub fn set_session(&self, key: String, value: String) -> Result<(), String> {
        self.session.check("session", &key)?;
        check_length(&key, &value)?;
        lock(&self.session.values).insert(key, value);
        Ok(())
    }

    /// Write a value to the disk, or remove it from there.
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

fn check_length(key: &str, value: &str) -> Result<(), String> {
    if value.len() <= MOST_VALUE {
        Ok(())
    } else {
        Err(format!(
            "the value of {key:?} has {} bytes and the limit is {MOST_VALUE}",
            value.len()
        ))
    }
}

/// The error continues the sentence "the stored value of …".
fn read(folder: &Folder, key: &str) -> Result<Option<String>, String> {
    use crate::place::Refusal;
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

impl Service for Storage {
    fn request(&self, id: u64, call: Call) -> Result<(), String> {
        let mut body = Reader::new(&call.body);
        let key = body.str()?;
        let (what, values) = match call.kind {
            2 => ("storage", &self.local),
            _ => ("session", &self.session),
        };
        values.check(what, &key)?;
        let value = lock(&values.values).get(&key).cloned();
        self.outbox.send(match value {
            Some(value) => Answer::last(id, VALUE, value.into_bytes()),
            None => Answer::last(id, MISSING, Vec::new()),
        });
        Ok(())
    }

    fn cancel(&self, _: u64) {}

    fn command(&self, call: Call) -> Result<(), String> {
        let mut body = Reader::new(&call.body);
        let key = body.str()?;
        match call.kind {
            102 => self.set_local(key, body.str()?),
            103 => {
                self.local.check("storage", &key)?;
                lock(&self.local.values).remove(&key);
                self.save(key, None);
                Ok(())
            }
            104 => self.set_session(key, body.str()?),
            105 => {
                self.session.check("session", &key)?;
                lock(&self.session.values).remove(&key);
                Ok(())
            }
            kind => Err(format!("kind {kind} is a request and not a command")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{call, outbox, text};
    use std::time::Duration;

    fn declared() -> Declarations {
        Declarations {
            local_keys: vec!["theme".into(), "Größe/x".into()],
            session_keys: vec!["draft".into()],
            ..Declarations::default()
        }
    }

    fn open(place: &Place) -> (Storage, Arc<Order>) {
        let order = Arc::new(Order::default());
        let storage = Storage::open(&declared(), place, order.clone(), outbox()).unwrap();
        (storage, order)
    }

    #[test]
    fn local_values_last_and_session_values_do_not() {
        let place = Place::for_this_run().unwrap();
        let (storage, order) = open(&place);
        let set = |kind, key: &str, value: &str| {
            storage.command(call(kind, [text(key), text(value)].concat()))
        };
        set(102, "theme", "light").unwrap();
        set(102, "theme", "dark").unwrap();
        set(102, "Größe/x", "").unwrap();
        set(104, "draft", "d").unwrap();
        assert_eq!(storage.session(), [("draft".into(), "d".into())]);
        assert!(order.settle(Duration::from_secs(10)));
        let (again, order) = open(&place);
        let all = [
            ("theme".into(), "dark".into()),
            ("Größe/x".into(), String::new()),
        ];
        assert_eq!(again.local(), all);
        assert!(again.session().is_empty());
        again.command(call(103, text("theme"))).unwrap();
        assert!(order.settle(Duration::from_secs(10)));
        assert_eq!(open(&place).0.local(), all[1..]);
    }

    #[test]
    fn what_is_not_declared_or_too_long_is_an_error() {
        let place = Place::for_this_run().unwrap();
        let (storage, _) = open(&place);
        let other = storage.command(call(102, [text("../a"), text("x")].concat()));
        assert_eq!(
            other.unwrap_err(),
            "the storage key \"../a\" is not declared"
        );
        assert!(storage.request(1, call(2, text("draft"))).is_err());
        let long = text(&"a".repeat(MOST_VALUE + 1));
        assert!(
            storage
                .command(call(102, [text("theme"), long].concat()))
                .is_err()
        );
        assert!(storage.command(call(102, vec![9, 0, 0, 0, 1])).is_err());
        let mut declared = declared();
        declared.local_keys.push("k".repeat(86));
        assert!(Storage::open(&declared, &place, Arc::default(), outbox()).is_err());
    }

    #[test]
    fn a_damaged_value_is_missing() {
        let place = Place::for_this_run().unwrap();
        drop(open(&place));
        std::fs::write(place.path("storage").join("theme"), [0xff, 0xfe]).unwrap();
        assert!(open(&place).0.local().is_empty());
    }
}
