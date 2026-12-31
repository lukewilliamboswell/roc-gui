//! Requests to the web servers that the grants list.
//!
//! Every request has a connection and a thread of its own while it is under
//! way. The body of the answer goes into a file as it comes, so it never has to
//! fit into memory.
//!
//! [`dial`] is the outer edge. A run with steps replaces only that, with
//! [`stand_in`], so the same code writes the request, checks the grants, reads
//! the answer's bytes and follows redirects.

pub mod dial;
mod exchange;
mod incoming;
mod request;
pub mod stand_in;
#[cfg(test)]
mod tests;

use crate::access::Access;
use crate::desktop::NOT_GRANTED;
use crate::given::file_answer;
use crate::lock;
use dial::{Cancel, Dial};
use exchange::Response;
use request::Request;
use roc_gui_wire::batch::Call;
use roc_gui_wire::reader::put_str;
use roc_gui_workers::handles::PageHandles;
use roc_gui_workers::service::{Answer, Outbox, Pending, Service};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const KINDS: [u16; 2] = [1, 12];

const FAILED: u16 = 2;
const TIMED_OUT: u16 = 7;
const RESPONSE: u16 = 21;
const PROGRESS: u16 = 26;

/// Requests under way at one time. Others wait for their turn.
const MOST_AT_ONCE: usize = 16;

/// Why there is no response.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    NotGranted,
    InvalidUrl,
    RefusedHeader(String),
    Offline,
    NameNotFound,
    Unreachable,
    ConnectionLost,
    UnknownIssuer,
    Expired,
    HandshakeFailed,
    TooManyRedirects,
    TooLarge,
    DiskFull,
    TooManyHandles,
    FileUnreadable,
    Timeout,
    Other { code: i64, domain: &'static str },
}

impl Failure {
    fn answer(&self, id: u64) -> Answer {
        let class = match self {
            Self::NotGranted => return Answer::last(id, NOT_GRANTED, Vec::new()),
            Self::Timeout => return Answer::last(id, TIMED_OUT, Vec::new()),
            Self::InvalidUrl => 1,
            Self::RefusedHeader(_) => 2,
            Self::Offline => 3,
            Self::NameNotFound => 4,
            Self::Unreachable => 5,
            Self::ConnectionLost => 6,
            Self::UnknownIssuer => 7,
            Self::Expired => 8,
            Self::HandshakeFailed => 9,
            Self::TooManyRedirects => 10,
            Self::TooLarge => 11,
            Self::DiskFull => 12,
            Self::TooManyHandles => 13,
            Self::Other { .. } => 14,
            Self::FileUnreadable => 15,
        };
        let mut body = vec![class];
        match self {
            Self::RefusedHeader(name) => put_str(&mut body, name),
            Self::Other { code, domain } => {
                body.extend(code.to_le_bytes());
                put_str(&mut body, domain);
            }
            _ => {}
        }
        Answer::last(id, FAILED, body)
    }
}

/// How far a request is. The page gets the newest when it comes for it.
struct Progress {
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

const SENDING: u8 = 1;
const RECEIVING: u8 = 2;

impl Progress {
    fn tell(self: &Arc<Self>, way: u8, done: u64, total: Option<u64>) {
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
        let mut body = vec![way];
        body.extend(done.to_le_bytes());
        body.push(u8::from(total.is_some()));
        body.extend(total.unwrap_or(0).to_le_bytes());
        Some(Answer {
            id: self.id,
            last: false,
            tag: PROGRESS,
            body,
            handles: PageHandles::default(),
        })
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
                    Ok(response) => response.answer(task.id),
                    // The grant went while the request was under way.
                    Err(_) if task.cancel.is_cancelled() => Failure::NotGranted.answer(task.id),
                    Err(failure) => failure.answer(task.id),
                });
            }
        }
    }
}

impl Response {
    fn answer(self, id: u64) -> Answer {
        let mut head = self.status.to_le_bytes().to_vec();
        head.extend((self.headers.len() as u32).to_le_bytes());
        for (name, value) in &self.headers {
            put_str(&mut head, name);
            put_str(&mut head, value);
        }
        let answer = file_answer(id, self.body);
        if !answer.body.is_empty() && answer.handles.tokens().is_empty() {
            return Failure::TooManyHandles.answer(id);
        }
        head.extend(&answer.body);
        Answer {
            tag: RESPONSE,
            body: head,
            ..answer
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
