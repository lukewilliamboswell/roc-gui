//! The one thread that ends waits: for a time, and for a socket or pipe that
//! has become ready. It also says when a job has run long enough.

use crate::clock;
use crate::job::{Stopped, WakeCause, Waker, wait};
use crate::lock;
use crate::pool::Shared;
use polling::{Event, Events, Poller};
use roc_gui_reactor::deadline::{DeadlineHeap, Due};
use roc_gui_reactor::time::Deadline;
use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How often it looks whether a job has used its slice, while one runs.
const TICK: Duration = Duration::from_millis(5);

#[cfg(unix)]
pub type Source<'a> = std::os::fd::BorrowedFd<'a>;
#[cfg(windows)]
pub type Source<'a> = std::os::windows::io::BorrowedSocket<'a>;

/// What a wait on a source is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ready {
    Read,
    Write,
}

type Call = Box<dyn FnOnce() + Send>;

pub(crate) struct Reactor {
    poller: Poller,
    waits: Mutex<Waits>,
}

#[derive(Default)]
struct Waits {
    due: DeadlineHeap,
    /// The entries of `due`. One that has fired is gone from both.
    pending: HashSet<Due>,
    wakers: HashMap<Due, Waker>,
    calls: HashMap<Due, Call>,
    next_call: u64,
    sources: HashMap<usize, Waker>,
    next_source: usize,
}

/// A deadline of the reactor. Dropping it forgets the deadline.
pub(crate) struct Entry {
    pool: Arc<Shared>,
    due: Due,
}

impl Drop for Entry {
    fn drop(&mut self) {
        self.pool.reactor.forget(self.due);
    }
}

impl Reactor {
    pub(crate) fn new() -> io::Result<Self> {
        Ok(Self {
            poller: Poller::new()?,
            waits: Mutex::default(),
        })
    }

    /// End the waker's wait at `at`.
    pub(crate) fn due(&self, at: Deadline, waker: Waker) -> Entry {
        let due = Due::Wait(waker.token());
        let entry = Entry {
            pool: waker.pool().clone(),
            due,
        };
        self.push(at, due, Some(waker));
        entry
    }

    /// Tell the pool at `at` that the time of job `id` is over.
    pub(crate) fn time_job(&self, at: Deadline, id: u32) {
        self.push(at, Due::Timer(id.into()), None);
    }

    pub(crate) fn forget_job(&self, id: u32) {
        self.forget(Due::Timer(id.into()));
    }

    pub(crate) fn call(&self, at: Deadline, call: Call) {
        let due = {
            let mut waits = lock(&self.waits);
            waits.next_call += 1;
            // The numbers of jobs have 32 bits.
            let due = Due::Timer(waits.next_call << 32);
            waits.calls.insert(due, call);
            due
        };
        self.push(at, due, None);
    }

    fn push(&self, at: Deadline, due: Due, waker: Option<Waker>) {
        let first = {
            let mut waits = lock(&self.waits);
            if !waits.pending.insert(due) {
                return;
            }
            if let Some(waker) = waker {
                waits.wakers.insert(due, waker);
            }
            waits.due.push(at, due)
        };
        if first {
            self.wake();
        }
    }

    fn forget(&self, due: Due) {
        let waker = {
            let mut waits = lock(&self.waits);
            if waits.pending.remove(&due) {
                waits.due.cancel(due);
            }
            waits.wakers.remove(&due)
        };
        drop(waker);
    }

    /// Let the thread look at its deadlines, or at its pool, again.
    pub(crate) fn wake(&self) {
        // It fails only when the poller is gone, with the thread.
        let _ = self.poller.notify();
    }

    pub(crate) fn run(&self, pool: &Arc<Shared>) {
        let mut events = Events::new();
        loop {
            let ticking = match pool.tick() {
                Some(ticking) => ticking,
                None => return,
            };
            let next = lock(&self.waits).due.next();
            let until_next = next.map(|at| {
                // A timeout in whole milliseconds must not end too early.
                Duration::from_nanos(at.0.0.saturating_sub(clock::now().0))
            });
            let timeout = match (until_next, ticking) {
                (Some(next), true) => Some(next.min(TICK)),
                (None, true) => Some(TICK),
                (next, false) => next,
            };
            events.clear();
            if let Err(error) = self.poller.wait(&mut events, timeout) {
                // Interrupted by a signal, the poller answers no event.
                assert_eq!(
                    error.kind(),
                    io::ErrorKind::Interrupted,
                    "the system's poller failed: {error}"
                );
            }
            let mut wakers = Vec::new();
            let mut jobs = Vec::new();
            let mut calls = Vec::new();
            {
                let mut waits = lock(&self.waits);
                for event in events.iter() {
                    if let Some(waker) = waits.sources.get(&event.key) {
                        wakers.push((waker.clone(), WakeCause::Ready));
                    }
                }
                for due in waits.due.pop_due(Deadline(clock::now())) {
                    waits.pending.remove(&due);
                    match due {
                        Due::Wait(_) => {
                            if let Some(waker) = waits.wakers.remove(&due) {
                                wakers.push((waker, WakeCause::Deadline));
                            }
                        }
                        Due::Timer(id) => match u32::try_from(id) {
                            Ok(id) => jobs.push(id),
                            Err(_) => calls.extend(waits.calls.remove(&due)),
                        },
                    }
                }
            }
            for (waker, cause) in wakers {
                waker.fire(cause);
            }
            for call in calls {
                call();
            }
            if !jobs.is_empty() {
                pool.expire();
            }
        }
    }

    fn watch(&self, source: Source<'_>, ready: Ready, waker: Waker) -> io::Result<usize> {
        let key = {
            let mut waits = lock(&self.waits);
            // The poller keeps the last key for itself.
            waits.next_source = (waits.next_source + 1) % usize::MAX;
            let key = waits.next_source;
            waits.sources.insert(key, waker);
            key
        };
        let event = match ready {
            Ready::Read => Event::readable(key),
            Ready::Write => Event::writable(key),
        };
        // SAFETY: `wait_for` takes the source out again before its borrow of
        // it ends.
        let added = unsafe { self.poller.add(&source, event) };
        added.map(|()| key).inspect_err(|_| {
            lock(&self.waits).sources.remove(&key);
        })
    }

    fn unwatch(&self, source: Source<'_>, key: usize) {
        let removed = self.poller.delete(source);
        debug_assert!(removed.is_ok(), "a watched source was not known");
        lock(&self.waits).sources.remove(&key);
    }
}

/// Leave the thread until one of the sources is ready or the deadline passes.
/// A source that has closed is ready. The caller tries its operation again
/// either way, and learns there what happened.
pub fn wait_for(
    sources: &[(Source<'_>, Ready)],
    deadline: Option<Deadline>,
) -> Result<io::Result<WakeCause>, Stopped> {
    let mut watched = Vec::with_capacity(sources.len());
    let mut refused = None;
    let mut pool = None;
    let cause = wait(deadline, |waker| {
        for &(source, ready) in sources {
            match waker.pool().reactor.watch(source, ready, waker.clone()) {
                Ok(key) => watched.push((source, key)),
                Err(error) => {
                    refused = Some(error);
                    waker.wake();
                    break;
                }
            }
        }
        pool = Some(waker.pool().clone());
    });
    if let Some(pool) = pool {
        for (source, key) in watched {
            pool.reactor.unwatch(source, key);
        }
    }
    Ok(match refused {
        Some(error) => Err(error),
        None => Ok(cause?),
    })
}
