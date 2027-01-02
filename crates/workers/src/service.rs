//! How a request of the page reaches a service, and how answers come back.
//!
//! The page's thread owns the [`Services`]. A service works where it likes and
//! puts each [`Answer`] into the [`Outbox`] from any thread. The outbox then
//! wakes the page's thread once, and that thread takes everything that waits
//! and delivers it in one turn.

use crate::handles::PageHandles;
use crate::lock;
use roc_gui_wire::batch::{Call, Effect};
use roc_gui_wire::event;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

/// Something that answers requests. All calls come from the page's thread and
/// must not block it.
pub trait Service {
    /// Answer `call` through the outbox, with this id. Every request gets one
    /// last answer, unless it is cancelled. The error is a sentence about a
    /// malformed call, and ends the application. An id never comes again, also
    /// after its last answer.
    fn request(&self, id: u64, call: Call) -> Result<(), String>;

    /// Nobody waits for the answers of `id` any more. The service may give up
    /// the work, or finish it.
    fn cancel(&self, id: u64);

    /// Do something that has no answer. The error is a sentence about a call
    /// that the platform should not have made.
    fn command(&self, call: Call) -> Result<(), String> {
        Err(format!("command {} has no service", call.kind))
    }
}

/// One answer for the page.
#[derive(Debug)]
pub struct Answer {
    pub id: u64,
    /// Nothing follows it.
    pub last: bool,
    pub tag: u16,
    pub body: Vec<u8>,
    pub handles: PageHandles,
}

impl Answer {
    /// The only answer, or the last one, without handles.
    pub fn last(id: u64, tag: u16, body: Vec<u8>) -> Self {
        Self {
            id,
            last: true,
            tag,
            body,
            handles: PageHandles::default(),
        }
    }

    /// The answer as the page's code reads it, and the handles beside it.
    pub fn into_record(self) -> (u64, Vec<u8>, Vec<u64>) {
        let count = u32::try_from(self.handles.tokens().len()).expect("an answer has few handles");
        let record = event::answer(self.last, self.tag, count, &self.body);
        (self.id, record, self.handles.give())
    }
}

/// Something that makes its answer only when the page takes it, so that it can
/// hold everything that has come by then.
pub trait Pending: Send + Sync {
    fn take(self: Arc<Self>) -> Option<Answer>;
}

enum Item {
    Answer(Answer),
    Pending(Arc<dyn Pending>),
}

/// The answers that wait for the page's thread.
pub struct Outbox {
    items: Mutex<Vec<Item>>,
    wake: Box<dyn Fn() + Send + Sync>,
}

impl Outbox {
    /// `wake` lets the page's thread call [`Services::take`] soon. It is
    /// called from any thread when the first answer comes.
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self {
            items: Mutex::default(),
            wake: Box::new(wake),
        })
    }

    pub fn send(&self, answer: Answer) {
        self.put(Item::Answer(answer));
    }

    /// Ask `pending` for its answer when the page's thread comes.
    pub fn offer(&self, pending: Arc<dyn Pending>) {
        self.put(Item::Pending(pending));
    }

    fn put(&self, item: Item) {
        let first = {
            let mut items = lock(&self.items);
            items.push(item);
            items.len() == 1
        };
        if first {
            (self.wake)();
        }
    }
}

/// The services of one application, by the kinds of requests they answer.
pub struct Services {
    kinds: HashMap<u16, Rc<dyn Service>>,
    /// Requests without a last answer.
    open: HashMap<u64, Rc<dyn Service>>,
    /// Requests that the program holds back, by ticket.
    held: HashMap<u64, Call>,
    outbox: Arc<Outbox>,
    asked: u64,
}

impl Services {
    pub fn new(outbox: Arc<Outbox>) -> Self {
        Self {
            kinds: HashMap::new(),
            open: HashMap::new(),
            held: HashMap::new(),
            outbox,
            asked: 0,
        }
    }

    pub fn add(&mut self, kinds: &[u16], service: Rc<dyn Service>) {
        for &kind in kinds {
            let other = self.kinds.insert(kind, service.clone());
            assert!(other.is_none(), "two services answer kind {kind}");
        }
    }

    /// Perform one effect, or give it back when it asks no service. The error
    /// is a sentence that ends the application.
    pub fn perform(&mut self, effect: Effect) -> Result<Option<Effect>, String> {
        match effect {
            Effect::Request { id, call } => self.request(id, call)?,
            Effect::Command(call) => self.service(call.kind)?.command(call)?,
            Effect::Wait { ticket, call } => {
                if self.held.insert(ticket, call).is_some() {
                    return Err(format!("two requests wait with ticket {ticket}"));
                }
            }
            Effect::Send { ticket, id } => {
                let call = self.held.remove(&ticket);
                self.request(
                    id,
                    call.ok_or_else(|| format!("no request waits with ticket {ticket}"))?,
                )?;
            }
            Effect::Drop { ticket } => {
                self.held.remove(&ticket);
            }
            Effect::Cancel { id } => {
                if let Some(service) = self.open.remove(&id) {
                    service.cancel(id);
                }
            }
            other => return Ok(Some(other)),
        }
        Ok(None)
    }

    fn service(&self, kind: u16) -> Result<Rc<dyn Service>, String> {
        let service = self.kinds.get(&kind).cloned();
        service.ok_or_else(|| format!("this host has no service for requests of kind {kind}"))
    }

    fn request(&mut self, id: u64, call: Call) -> Result<(), String> {
        self.asked += 1;
        let service = self.service(call.kind)?;
        if self.open.insert(id, service.clone()).is_some() {
            return Err(format!("two requests have the id {id}"));
        }
        service.request(id, call)
    }

    /// Every answer that has come, in order. Those to cancelled requests are
    /// left out, and their handles closed.
    pub fn take(&mut self) -> Vec<Answer> {
        let items = std::mem::take(&mut *lock(&self.outbox.items));
        let answers = items.into_iter().filter_map(|item| match item {
            Item::Answer(answer) => Some(answer),
            Item::Pending(pending) => pending.take(),
        });
        answers
            .filter(|answer| {
                if answer.last {
                    self.open.remove(&answer.id).is_some()
                } else {
                    self.open.contains_key(&answer.id)
                }
            })
            .collect()
    }

    /// Nobody asks or reads any more, because the page has ended or was stopped.
    /// Every open request is cancelled, and the handles in waiting answers are
    /// closed.
    pub fn close(&mut self) {
        self.held.clear();
        for (id, service) in std::mem::take(&mut self.open) {
            service.cancel(id);
        }
        // No request is open, so this keeps none of the answers.
        self.take();
    }

    /// Requests that the page has made.
    pub fn asked(&self) -> u64 {
        self.asked
    }

    /// Whether a request of this kind still has an answer to come.
    pub fn waits_for(&self, kind: u16) -> bool {
        self.kinds.get(&kind).is_some_and(|service| {
            let mut open = self.open.values();
            open.any(|other| Rc::ptr_eq(other, service))
        })
    }

    /// Requests that still have an answer to come.
    pub fn open(&self) -> usize {
        self.open.len()
    }
}
