//! Timers and intervals of the page.
//!
//! One thread waits for the next that is due. A run with steps has no thread
//! and a clock of its own, which only a step moves.

use crate::lock;
use roc_gui_wire::batch::Call;
use roc_gui_wire::reader::Reader;
use roc_gui_workers::handles::PageHandles;
use roc_gui_workers::service::{Answer, Outbox, Pending, Service};
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const KINDS: [u16; 2] = [3, 4];

const INTERVAL: u16 = 4;
const TICK: u16 = 5;
const UNAVAILABLE: u16 = 84;

/// Where the page's time comes from.
#[derive(Clone, Copy, Debug)]
pub enum Time {
    System,
    /// Milliseconds since 1970, which stand until a step moves them.
    Fixed(i64),
}

struct Timer {
    /// `None` for one that ends.
    every: Option<Duration>,
    tick: Arc<Tick>,
}

/// A tick on its way to the page. Another that is due before the page has
/// taken it is left out, so a busy page does not catch up.
struct Tick {
    id: u64,
    last: bool,
    waits: AtomicBool,
    clock: Arc<Clock>,
}

impl Pending for Tick {
    fn take(self: Arc<Self>) -> Option<Answer> {
        self.waits.store(false, Ordering::Relaxed);
        let (tag, body) = match self.clock.wall_ms() {
            Some(now) => (TICK, now.to_le_bytes().to_vec()),
            None => (UNAVAILABLE, Vec::new()),
        };
        Some(Answer {
            id: self.id,
            last: self.last,
            tag,
            body,
            handles: PageHandles::default(),
        })
    }
}

struct Clock {
    start: Instant,
    /// The start and what has passed, in milliseconds, when only steps move it.
    fixed: Option<(i64, Mutex<u64>)>,
}

impl Clock {
    /// The time since the start.
    fn now(&self) -> Duration {
        match &self.fixed {
            Some((_, passed)) => Duration::from_millis(*lock(passed)),
            None => self.start.elapsed(),
        }
    }

    fn wall_ms(&self) -> Option<i64> {
        match &self.fixed {
            Some((start, passed)) => start.checked_add_unsigned(*lock(passed)),
            None => wall_ms(),
        }
    }
}

/// The system's time in milliseconds since 1970.
pub fn wall_ms() -> Option<i64> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    i64::try_from(now.as_millis()).ok()
}

#[derive(Default)]
struct Due {
    /// By time, and then in the order in which they were asked for.
    order: BTreeMap<(Duration, u64), Timer>,
    /// Where each request's timer is.
    of: HashMap<u64, (Duration, u64)>,
    next: u64,
    ended: bool,
}

impl Due {
    fn add(&mut self, at: Duration, timer: Timer) {
        self.next += 1;
        self.of.insert(timer.tick.id, (at, self.next));
        self.order.insert((at, self.next), timer);
    }
}

struct Shared {
    due: Mutex<Due>,
    changed: Condvar,
    clock: Arc<Clock>,
    outbox: Arc<Outbox>,
}

impl Shared {
    /// Fire everything that is due by `now`.
    fn fire(&self, due: &mut Due, now: Duration) {
        while due
            .order
            .first_key_value()
            .is_some_and(|((at, _), _)| *at <= now)
        {
            let ((at, _), timer) = due.order.pop_first().expect("just seen");
            due.of.remove(&timer.tick.id);
            if !timer.tick.waits.swap(true, Ordering::Relaxed) {
                self.outbox.offer(timer.tick.clone());
            }
            if let Some(every) = timer.every {
                // One that is late does not make up for it.
                let next = (at + every).max(now);
                due.add(if next == now { now + every } else { next }, timer);
            }
        }
    }

    fn wait(&self) {
        let mut due = lock(&self.due);
        while !due.ended {
            let now = self.clock.now();
            self.fire(&mut due, now);
            let next = due.order.first_key_value().map(|((at, _), _)| *at);
            due = match next {
                Some(at) => {
                    let left = at.saturating_sub(self.clock.now());
                    let waited = self.changed.wait_timeout(due, left);
                    waited.unwrap_or_else(std::sync::PoisonError::into_inner).0
                }
                None => {
                    let waited = self.changed.wait(due);
                    waited.unwrap_or_else(std::sync::PoisonError::into_inner)
                }
            };
        }
    }
}

pub struct Timers {
    shared: Arc<Shared>,
    /// The thread runs, or none is needed.
    started: AtomicBool,
}

impl Timers {
    pub fn new(time: Time, outbox: Arc<Outbox>) -> Self {
        let fixed = match time {
            Time::System => None,
            Time::Fixed(start) => Some((start, Mutex::new(0))),
        };
        Self {
            started: AtomicBool::new(fixed.is_some()),
            shared: Arc::new(Shared {
                due: Mutex::default(),
                changed: Condvar::new(),
                clock: Arc::new(Clock {
                    start: Instant::now(),
                    fixed,
                }),
                outbox,
            }),
        }
    }

    /// The page's time in milliseconds since 1970, if the system has one.
    /// How long the application has run.
    pub fn elapsed(&self) -> Duration {
        self.shared.clock.now()
    }

    pub fn wall_ms(&self) -> Option<i64> {
        self.shared.clock.wall_ms()
    }

    /// Move a fixed clock on to the next timer that is due within `left`, or by
    /// all of it. Answers what is left then. The page takes its turn between
    /// two calls, so that it sees each tick.
    pub fn advance(&self, left: u64) -> u64 {
        let Some((_, passed)) = &self.shared.clock.fixed else {
            return 0;
        };
        let mut due = lock(&self.shared.due);
        let now = *lock(passed);
        let next = due
            .order
            .first_key_value()
            .map(|((at, _), _)| at.as_millis() as u64);
        let until = next
            .unwrap_or(u64::MAX)
            .clamp(now, now.saturating_add(left));
        *lock(passed) = until;
        self.shared.fire(&mut due, Duration::from_millis(until));
        left - (until - now)
    }

    fn start(&self) -> Result<(), String> {
        if self.started.swap(true, Ordering::Relaxed) {
            return Ok(());
        }
        let shared = self.shared.clone();
        std::thread::Builder::new()
            .name("timers".into())
            .spawn(move || shared.wait())
            .map(drop)
            .map_err(|error| format!("the system starts no thread for timers: {error}"))
    }
}

impl Drop for Timers {
    fn drop(&mut self) {
        lock(&self.shared.due).ended = true;
        self.shared.changed.notify_all();
    }
}

impl Service for Timers {
    fn request(&self, id: u64, call: Call) -> Result<(), String> {
        let delay = Duration::from_millis(Reader::new(&call.body).u32()?.into());
        let every = (call.kind == INTERVAL).then_some(delay);
        if every.is_some_and(|every| every.is_zero()) {
            return Err("an interval needs a time between its ticks".into());
        }
        self.start()?;
        let shared = &self.shared;
        let mut due = lock(&shared.due);
        let timer = Timer {
            every,
            tick: Arc::new(Tick {
                id,
                last: every.is_none(),
                waits: AtomicBool::new(false),
                clock: shared.clock.clone(),
            }),
        };
        due.add(shared.clock.now() + delay, timer);
        drop(due);
        shared.changed.notify_all();
        Ok(())
    }

    fn cancel(&self, id: u64) {
        let mut due = lock(&self.shared.due);
        if let Some(at) = due.of.remove(&id) {
            due.order.remove(&at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{Page, call};
    use std::rc::Rc;

    fn page(time: Time) -> (Page, Rc<Timers>) {
        let page = Page::new();
        let timers = Rc::new(Timers::new(time, page.outbox.clone()));
        page.add(&KINDS, timers.clone());
        (page, timers)
    }

    fn ms(ms: u32) -> Vec<u8> {
        ms.to_le_bytes().to_vec()
    }

    #[test]
    fn a_fixed_clock_fires_each_timer_at_its_time() {
        let (page, timers) = page(Time::Fixed(1000));
        page.ask(1, call(3, ms(50)));
        page.ask(2, call(4, ms(20)));
        page.ask(3, call(3, ms(500)));
        page.ask(4, call(3, ms(0)));
        assert!(page.take().is_empty());
        let mut seen = Vec::new();
        let mut left = 60;
        loop {
            left = timers.advance(left);
            for answer in page.take() {
                let at = i64::from_le_bytes(answer.body[..].try_into().unwrap());
                seen.push((answer.id, at, answer.last));
            }
            if left == 0 {
                break;
            }
        }
        let (tick, once) = (|at| (2, at, false), |id, at| (id, at, true));
        assert_eq!(
            seen,
            [
                once(4, 1000),
                tick(1020),
                tick(1040),
                once(1, 1050),
                tick(1060)
            ]
        );
        page.cancel(2);
        assert_eq!(timers.advance(100), 0);
        assert!(page.take().is_empty());
        assert_eq!(timers.wall_ms(), Some(1160));
    }

    #[test]
    fn the_thread_fires_and_a_slow_page_gets_one_tick() {
        let (page, _timers) = page(Time::System);
        page.ask(1, call(4, ms(5)));
        page.ask(2, call(3, ms(30)));
        let mut has_fired = false;
        while !has_fired {
            // Several ticks are due by now, or more when the machine is busy.
            std::thread::sleep(Duration::from_millis(20));
            let answers = page.wait();
            assert!(answers.iter().filter(|answer| answer.id == 1).count() <= 1);
            has_fired = answers.iter().any(|answer| answer.id == 2);
        }
        page.cancel(1);
        std::thread::sleep(Duration::from_millis(30));
        page.take();
        std::thread::sleep(Duration::from_millis(30));
        assert!(page.take().is_empty());
    }

    #[test]
    fn a_malformed_timer_is_an_error() {
        let (page, _) = page(Time::Fixed(0));
        assert!(page.try_ask(1, call(4, ms(0))).is_err());
        assert!(page.try_ask(2, call(3, vec![1])).is_err());
    }
}
