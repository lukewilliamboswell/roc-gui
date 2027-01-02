//! Requests on threads of this host, each with a connection of its own.

use super::dial::{Cancel, Dial};
use super::request::Request;
use super::{Failure, exchange};
use crate::access::Access;
use crate::lock;
use roc_gui_wire::batch::Call;
use roc_gui_workers::service::{Answer, Outbox, Pending, Service};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Requests under way at one time. Others wait for their turn.
const MOST_AT_ONCE: usize = 16;

/// How far a request is. The page gets the newest when it comes for it.
pub(super) struct Progress {
    id: u64,
    every: Duration,
    outbox: Arc<Outbox>,
    state: Mutex<Way>,
}

#[derive(Default)]
struct Way {
    told: Option<Instant>,
    /// Which way the bytes go, how many did, and how many there are.
    news: Option<(u8, u64, Option<u64>)>,
    waits: bool,
}

impl Progress {
    pub(super) fn tell(self: &Arc<Self>, way: u8, done: u64, total: Option<u64>) {
        if self.every.is_zero() {
            return;
        }
        let mut state = lock(&self.state);
        state.news = Some((way, done, total));
        let is_early = state.told.is_some_and(|told| told.elapsed() < self.every);
        if is_early || state.waits {
            return;
        }
        state.waits = true;
        state.told = Some(Instant::now());
        drop(state);
        self.outbox.offer(self.clone());
    }
}

impl Pending for Progress {
    fn take(self: Arc<Self>) -> Option<Answer> {
        let mut state = lock(&self.state);
        state.waits = false;
        let (way, done, total) = state.news.take()?;
        Some(super::progress(self.id, way, done, total))
    }
}

/// A request that waits for its turn or is under way.
struct Task {
    id: u64,
    request: Request,
    cancel: Arc<Cancel>,
    progress: Arc<Progress>,
}

#[derive(Default)]
struct Queue {
    waiting: VecDeque<Task>,
    threads: usize,
    /// How to end each request that is not answered.
    open: HashMap<u64, Arc<Cancel>>,
}

struct Shared {
    access: Arc<Access>,
    dial: Arc<dyn Dial>,
    outbox: Arc<Outbox>,
    queue: Mutex<Queue>,
}

pub struct Web(Arc<Shared>);

impl Web {
    pub fn new(access: Arc<Access>, dial: Arc<dyn Dial>, outbox: Arc<Outbox>) -> Self {
        Self(Arc::new(Shared {
            access,
            dial,
            outbox,
            queue: Mutex::default(),
        }))
    }

    /// End every request, because the person took the grant back.
    pub fn withdraw(&self) {
        for cancel in lock(&self.0.queue).open.values() {
            cancel.cancel();
        }
    }
}

impl Shared {
    fn work(&self) {
        loop {
            let task = {
                let mut queue = lock(&self.queue);
                let Some(task) = queue.waiting.pop_front() else {
                    queue.threads -= 1;
                    return;
                };
                task
            };
            let result = exchange::run(
                &task.request,
                &self.access,
                &*self.dial,
                &task.cancel,
                &task.progress,
            );
            if lock(&self.queue).open.remove(&task.id).is_some() {
                self.outbox.send(match result {
                    // The grant went while the request was under way. A body
                    // without a length then looks as if it had ended.
                    _ if task.cancel.is_cancelled() => Failure::NotGranted.answer(task.id),
                    Ok(response) => response.answer(task.id),
                    Err(failure) => failure.answer(task.id),
                });
            }
        }
    }
}

impl Service for Web {
    fn request(&self, id: u64, call: Call) -> Result<(), String> {
        let request = match Request::decode(&call)? {
            Ok(request) => request,
            Err(failure) => {
                self.0.outbox.send(failure.answer(id));
                return Ok(());
            }
        };
        if !self.0.access.origin(&request.target.origin) {
            self.0.outbox.send(Failure::NotGranted.answer(id));
            return Ok(());
        }
        let cancel = Arc::new(Cancel::default());
        let progress = Arc::new(Progress {
            id,
            every: Duration::from_millis(call.progress_ms.into()),
            outbox: self.0.outbox.clone(),
            state: Mutex::default(),
        });
        let mut queue = lock(&self.0.queue);
        queue.open.insert(id, cancel.clone());
        queue.waiting.push_back(Task {
            id,
            request,
            cancel,
            progress,
        });
        if queue.threads < MOST_AT_ONCE {
            let shared = self.0.clone();
            let thread = std::thread::Builder::new().name("http".into());
            match thread.spawn(move || shared.work()) {
                Ok(_) => queue.threads += 1,
                // The threads that there are come to it later.
                Err(_) if queue.threads > 0 => {}
                Err(error) => {
                    queue.waiting.pop_back();
                    queue.open.remove(&id);
                    let code = error.raw_os_error().unwrap_or(0).into();
                    let failure = Failure::Other { code, domain: "os" };
                    self.0.outbox.send(failure.answer(id));
                }
            }
        }
        Ok(())
    }

    fn cancel(&self, id: u64) {
        let mut queue = lock(&self.0.queue);
        queue.waiting.retain(|task| task.id != id);
        if let Some(cancel) = queue.open.remove(&id) {
            cancel.cancel();
        }
    }
}
