//! Timers and intervals of the page, by the browser's own.

use crate::later::{Alarm, after};
use roc_gui_wire::batch::Call;
use roc_gui_wire::reader::Reader;
use roc_gui_workers::handles::PageHandles;
use roc_gui_workers::service::{Answer, Outbox, Service};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

pub const KINDS: [u16; 2] = [TIMER, INTERVAL];

const TIMER: u16 = 3;
const INTERVAL: u16 = 4;
const TICK: u16 = 5;

/// The time in milliseconds since 1970.
pub fn wall_ms() -> i64 {
    js_sys::Date::now() as i64
}

pub struct Timers(Rc<Shared>);

struct Shared {
    alarms: RefCell<HashMap<u64, Alarm>>,
    outbox: Arc<Outbox>,
}

impl Timers {
    pub fn new(outbox: Arc<Outbox>) -> Self {
        Self(Rc::new(Shared {
            alarms: RefCell::default(),
            outbox,
        }))
    }
}

impl Shared {
    /// Ring at `due`, on the clock that nobody sets, and again after each
    /// `every`.
    fn set(self: &Rc<Self>, id: u64, due: f64, every: Option<f64>) {
        let shared = self.clone();
        let alarm = after(due - crate::later::now(), move || {
            shared.alarms.borrow_mut().remove(&id);
            shared.outbox.send(Answer {
                id,
                last: every.is_none(),
                tag: TICK,
                body: wall_ms().to_le_bytes().to_vec(),
                handles: PageHandles::default(),
            });
            if let Some(every) = every {
                // One that is late does not make up for it.
                let next = due + every;
                let now = crate::later::now();
                shared.set(id, if next > now { next } else { now + every }, Some(every));
            }
        });
        self.alarms.borrow_mut().insert(id, alarm);
    }
}

impl Service for Timers {
    fn request(&self, id: u64, call: Call) -> Result<(), String> {
        let delay = f64::from(Reader::new(&call.body).u32()?);
        let every = (call.kind == INTERVAL).then_some(delay);
        if every == Some(0.) {
            return Err("an interval needs a time between its ticks".into());
        }
        self.0.set(id, crate::later::now() + delay, every);
        Ok(())
    }

    fn cancel(&self, id: u64) {
        self.0.alarms.borrow_mut().remove(&id);
    }
}
