//! What a job tells the page while it runs: how far it is, or the updates of a
//! stream.

use crate::clock;
use crate::handles::PageHandles;
use crate::job::{Stopped, Waker, wait};
use crate::lock;
use crate::pool::Pool;
use crate::service::{Answer, Outbox, Pending};
use roc_gui_scheduler::stream::{Arm, Delivery, Emit, Keep, Limits};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

const UPDATES: u16 = 192;
const PROGRESS: u16 = 26;

/// The most bytes that one update may have.
const MOST_BYTES: usize = 65_536;

/// The page gets the updates at most once in this time, about one frame.
const PAUSE: Duration = Duration::from_millis(16);

fn before_the_last(id: u64, tag: u16, body: Vec<u8>) -> Answer {
    Answer {
        id,
        last: false,
        tag,
        body,
        handles: PageHandles::default(),
    }
}

/// Offers something to the page at most once in a certain time.
struct Pace {
    outbox: Arc<Outbox>,
    pool: Weak<Pool>,
    every: Duration,
}

/// When something was offered last, and whether it is again soon.
#[derive(Default)]
struct Turn {
    last: Option<Instant>,
    is_planned: bool,
}

impl Pace {
    fn offer(&self, turn: &mut Turn, pending: Arc<dyn Pending>) {
        if std::mem::replace(&mut turn.is_planned, true) {
            return;
        }
        let rest = turn.last.map_or(Duration::ZERO, |last| {
            self.every.saturating_sub(last.elapsed())
        });
        match self.pool.upgrade() {
            Some(pool) if !rest.is_zero() => {
                let outbox = self.outbox.clone();
                pool.at(clock::after(rest), move || outbox.offer(pending));
            }
            _ => self.outbox.offer(pending),
        }
    }
}

impl Turn {
    fn come(&mut self) {
        self.is_planned = false;
        self.last = Some(Instant::now());
    }
}

/// The updates of one stream that the page has not read.
pub(crate) struct Updates {
    id: u64,
    pace: Pace,
    state: Mutex<Stream>,
}

struct Stream {
    delivery: Delivery,
    turn: Turn,
    producer: Option<Waker>,
}

/// An update is larger than one may be.
pub(crate) struct TooLarge;

impl Updates {
    pub(crate) fn new(id: u64, outbox: Arc<Outbox>, pool: &Arc<Pool>) -> Arc<Self> {
        let limits = Limits {
            updates: 256,
            bytes: MOST_BYTES,
        };
        Arc::new(Self {
            id,
            pace: Pace {
                outbox,
                pool: Arc::downgrade(pool),
                every: PAUSE,
            },
            state: Mutex::new(Stream {
                delivery: Delivery::new(Keep::All, limits),
                turn: Turn::default(),
                producer: None,
            }),
        })
    }

    /// Give the page an update, and wait while it has too much to read.
    pub(crate) fn emit(self: &Arc<Self>, update: Vec<u8>) -> Result<Result<(), TooLarge>, Stopped> {
        let emitted = {
            let mut state = lock(&self.state);
            let emitted = state.delivery.emit(update);
            if matches!(emitted, Emit::Queued | Emit::Held) {
                self.pace.offer(&mut state.turn, self.clone());
            }
            emitted
        };
        match emitted {
            Emit::Queued | Emit::Replaced | Emit::Closed => {}
            Emit::TooLarge => return Ok(Err(TooLarge)),
            Emit::Held => {
                wait(None, |waker| {
                    let mut state = lock(&self.state);
                    match state.delivery.arm() {
                        Arm::Sleep => state.producer = Some(waker),
                        Arm::Wake => {
                            drop(state);
                            waker.wake();
                        }
                    }
                })?;
            }
        }
        Ok(Ok(()))
    }

    fn next(self: &Arc<Self>) -> Option<Answer> {
        let (updates, producer) = {
            let mut state = lock(&self.state);
            let taken = state.delivery.take();
            let producer = taken.wake.then(|| state.producer.take()).flatten();
            (taken.updates, producer)
        };
        if let Some(producer) = producer {
            producer.wake();
        }
        let count = u32::try_from(updates.len())
            .ok()
            .filter(|&count| count > 0)?;
        let mut body = count.to_le_bytes().to_vec();
        for update in updates {
            let length = u32::try_from(update.len()).expect("an update has a limit");
            body.extend_from_slice(&length.to_le_bytes());
            body.extend_from_slice(&update);
        }
        Some(before_the_last(self.id, UPDATES, body))
    }

    /// The job has ended. The page gets what is left now.
    pub(crate) fn finish(self: &Arc<Self>) {
        if let Some(answer) = self.next() {
            self.pace.outbox.send(answer);
        }
        self.close();
    }

    /// Nobody reads any more. A job that waits for its reader goes on, and what
    /// it says from now on is dropped.
    pub(crate) fn close(&self) {
        let producer = {
            let mut state = lock(&self.state);
            state.delivery.close();
            state.producer.take()
        };
        if let Some(producer) = producer {
            producer.wake();
        }
    }
}

impl Pending for Updates {
    fn take(self: Arc<Self>) -> Option<Answer> {
        let answer = self.next();
        let mut state = lock(&self.state);
        state.turn.come();
        // Only the next look says that the page has read these.
        if !state.delivery.quiet() {
            self.pace.offer(&mut state.turn, self.clone());
        }
        answer
    }
}

/// How far one job is.
pub(crate) struct Report {
    id: u64,
    pace: Pace,
    state: Mutex<(Turn, Option<Progress>)>,
}

struct Progress {
    done: u64,
    total: Option<u64>,
}

impl Report {
    pub(crate) fn new(
        id: u64,
        every: Duration,
        outbox: Arc<Outbox>,
        pool: &Arc<Pool>,
    ) -> Arc<Self> {
        Arc::new(Self {
            id,
            pace: Pace {
                outbox,
                pool: Arc::downgrade(pool),
                every,
            },
            state: Mutex::default(),
        })
    }

    /// The newest report replaces one that the page has not got.
    pub(crate) fn set(self: &Arc<Self>, done: u64, total: Option<u64>) {
        let mut state = lock(&self.state);
        state.1 = Some(Progress { done, total });
        self.pace.offer(&mut state.0, self.clone());
    }

    fn next(&self) -> Option<Answer> {
        let Progress { done, total } = lock(&self.state).1.take()?;
        // A job receives, as a download does.
        let mut body = vec![2];
        body.extend_from_slice(&done.to_le_bytes());
        body.push(u8::from(total.is_some()));
        body.extend_from_slice(&total.unwrap_or(0).to_le_bytes());
        Some(before_the_last(self.id, PROGRESS, body))
    }

    /// The job has ended. The page gets its last report now.
    pub(crate) fn finish(&self) {
        if let Some(answer) = self.next() {
            self.pace.outbox.send(answer);
        }
    }
}

impl Pending for Report {
    fn take(self: Arc<Self>) -> Option<Answer> {
        lock(&self.state).0.come();
        self.next()
    }
}
