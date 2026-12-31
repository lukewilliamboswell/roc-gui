//! Which jobs have a thread, which have a slot, and which wait.
//!
//! A job takes a slot of one thread when it starts, and it stays on that thread
//! for life. The jobs with a slot are few, and those on one thread take turns.
//! One that waits for the outside world gives its slot up, so any number can
//! wait. Woken, it gets a slot again in the order of waking.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::time::{Duration, Instant};

/// Woken jobs that may take a slot in a row while a new request waits for one.
pub const READY_BURST: u32 = 4;

/// How long a cancelled job that has no timeout may take to finish.
pub const FINISH_BACKSTOP: Duration = Duration::from_secs(600);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub worker_threads: usize,
    /// Jobs that have a slot.
    pub slots: usize,
    /// Requests that wait for their first slot, and the bytes of their input.
    pub queue_count: usize,
    pub queue_bytes: u64,
    /// Jobs that wait without a slot. A further one keeps its slot.
    pub waiting_count: usize,
    /// How long a job may run while others want its thread.
    pub slice: Duration,
}

impl Limits {
    pub fn for_threads(worker_threads: usize) -> Self {
        let worker_threads = worker_threads.max(1);
        Self {
            worker_threads,
            slots: worker_threads.saturating_mul(3).div_ceil(2),
            queue_count: 10_000,
            queue_bytes: 256 << 20,
            waiting_count: 10_000,
            slice: Duration::from_millis(10),
        }
    }
}

#[derive(Clone, Debug)]
pub struct JobRequest {
    pub id: u32,
    pub input_bytes: u64,
    /// A cancel lets the job end by itself, behind all others on its thread.
    pub finish_on_cancel: bool,
    pub deadline: Option<Instant>,
}

/// A job has got a slot, and its thread must look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placed {
    pub id: u32,
    pub thread: usize,
}

/// How to stop a job.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopAction {
    /// It never had a slot, and is gone.
    Dropped { id: u32 },
    /// It does not run. Its thread must take it apart.
    Claim { id: u32, thread: usize },
    /// It runs, and ends when it sees the stop.
    Interrupt { id: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CancelAction {
    /// The job has ended or is being stopped.
    Nothing,
    /// It goes on until it ends by itself or at [`FINISH_BACKSTOP`].
    Finishes,
    Stops(StopAction),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// It has its thread.
    Running,
    /// It has a slot and waits for its thread.
    Paused,
    /// It waits for the outside world.
    Waiting,
    /// It was woken and has no slot.
    Ready,
}

#[derive(Clone, Debug)]
struct Job {
    id: u32,
    thread: usize,
    state: State,
    /// When it became `Paused` or `Ready`, as a number that only grows.
    turn: u64,
    /// When it began to run, while it is `Running`.
    since: Instant,
    finish_on_cancel: bool,
    /// It was cancelled and may finish.
    is_background: bool,
    /// It is being stopped, and nothing else moves it any more.
    is_stopping: bool,
    deadline: Option<Instant>,
}

/// The state of all jobs. It calls nothing, and each step tells its caller what
/// to do.
pub struct Scheduler {
    limits: Limits,
    /// Oldest first.
    queue: VecDeque<JobRequest>,
    queued_bytes: u64,
    /// The jobs with a slot.
    active: Vec<Job>,
    /// The jobs without one that have had one: waiting, ready, or stopped
    /// there.
    waiting: HashMap<u32, Job>,
    /// The ready jobs by turn.
    ready: BTreeMap<u64, u32>,
    next_turn: u64,
    /// Ready jobs that took a slot in a row while requests were queued.
    ready_streak: u32,
}

impl Scheduler {
    pub fn new(limits: Limits) -> Self {
        Self {
            limits,
            queue: VecDeque::new(),
            queued_bytes: 0,
            active: Vec::new(),
            waiting: HashMap::new(),
            ready: BTreeMap::new(),
            next_turn: 0,
            ready_streak: 0,
        }
    }

    /// Jobs that have given up their slot.
    pub fn waiting_count(&self) -> usize {
        self.waiting.len()
    }

    /// Whether a request with this much input would be refused now. The first in
    /// the queue never is, whatever its size.
    pub fn is_full(&self, input_bytes: u64) -> bool {
        !self.queue.is_empty()
            && (self.queue.len() >= self.limits.queue_count
                || self.queued_bytes.saturating_add(input_bytes) > self.limits.queue_bytes)
    }

    /// Take a request in, or answer `None` when it is refused.
    pub fn request(&mut self, request: JobRequest, now: Instant) -> Option<Vec<Placed>> {
        if self.is_full(request.input_bytes) {
            return None;
        }
        self.queued_bytes = self.queued_bytes.saturating_add(request.input_bytes);
        self.queue.push_back(request);
        Some(self.fill(now))
    }

    /// Job `id` has ended.
    pub fn complete(&mut self, id: u32, now: Instant) -> Vec<Placed> {
        if let Some(at) = self.active.iter().position(|job| job.id == id) {
            self.active.swap_remove(at);
        } else if let Some(job) = self.waiting.remove(&id) {
            self.ready.remove(&job.turn);
        }
        self.fill(now)
    }

    /// The running job `id` waits for the outside world. Answers `None` when it
    /// does not run or is being stopped.
    pub fn enter_wait(&mut self, id: u32, now: Instant) -> Option<Vec<Placed>> {
        let at = self
            .active
            .iter()
            .position(|job| job.id == id && job.state == State::Running && !job.is_stopping)?;
        self.active[at].state = State::Waiting;
        if self.waiting.len() < self.limits.waiting_count {
            let job = self.active.swap_remove(at);
            self.waiting.insert(id, job);
        }
        Some(self.fill(now))
    }

    /// The wait of job `id` is over.
    pub fn woken(&mut self, id: u32, now: Instant) -> Vec<Placed> {
        let turn = self.next_turn;
        self.next_turn += 1;
        if let Some(job) = self.active.iter_mut().find(|job| job.id == id) {
            if !job.can_wake() {
                return Vec::new();
            }
            job.state = State::Paused;
            job.turn = turn;
            let thread = job.thread;
            let mut placed = self.fill(now);
            placed.push(Placed { id, thread });
            return placed;
        }
        let job = self.waiting.get_mut(&id).filter(|job| job.can_wake());
        let Some(job) = job else {
            return Vec::new();
        };
        job.state = State::Ready;
        job.turn = turn;
        self.ready.insert(turn, id);
        self.fill(now)
    }

    /// Nobody wants the answer of job `id` any more.
    pub fn cancel(&mut self, id: u32, now: Instant) -> CancelAction {
        self.end(id, now, true)
    }

    /// Stop job `id`, whatever it says about being cancelled.
    pub fn stop(&mut self, id: u32, now: Instant) -> CancelAction {
        self.end(id, now, false)
    }

    fn end(&mut self, id: u32, now: Instant, may_finish: bool) -> CancelAction {
        if let Some(at) = self.queue.iter().position(|job| job.id == id) {
            return CancelAction::Stops(self.unqueue(at));
        }
        let mut active = self.active.iter_mut();
        let job = active.find(|job| job.id == id);
        let Some(job) = job.or_else(|| self.waiting.get_mut(&id)) else {
            return CancelAction::Nothing;
        };
        if job.is_stopping {
            return CancelAction::Nothing;
        }
        if may_finish && job.finish_on_cancel {
            job.is_background = true;
            job.deadline.get_or_insert(now + FINISH_BACKSTOP);
            return CancelAction::Finishes;
        }
        CancelAction::Stops(stop(job, &mut self.ready))
    }

    fn unqueue(&mut self, at: usize) -> StopAction {
        let job = self.queue.remove(at).expect("the caller has just seen it");
        self.queued_bytes = self.queued_bytes.saturating_sub(job.input_bytes);
        StopAction::Dropped { id: job.id }
    }

    /// Stop every job whose deadline has passed.
    pub fn expire_deadlines(&mut self, now: Instant) -> Vec<StopAction> {
        let is_over = |deadline: Option<Instant>| deadline.is_some_and(|at| now >= at);
        let mut actions = Vec::new();
        let mut at = 0;
        while at < self.queue.len() {
            if is_over(self.queue[at].deadline) {
                actions.push(self.unqueue(at));
            } else {
                at += 1;
            }
        }
        for job in self.active.iter_mut().chain(self.waiting.values_mut()) {
            if is_over(job.deadline) && !job.is_stopping {
                actions.push(stop(job, &mut self.ready));
            }
        }
        actions
    }

    /// The job that has `thread` now.
    pub fn running_on(&self, thread: usize) -> Option<u32> {
        self.running(thread).map(|job| job.id)
    }

    fn running(&self, thread: usize) -> Option<&Job> {
        let mut active = self.active.iter();
        active.find(|job| job.thread == thread && job.state == State::Running)
    }

    fn has_used_slice(&self, job: &Job, now: Instant) -> bool {
        now.saturating_duration_since(job.since) >= self.limits.slice
    }

    /// Whether the job on `thread` must let another one of the same thread run.
    pub fn should_preempt_slice(&self, thread: usize, now: Instant) -> bool {
        let Some(running) = self.running(thread) else {
            return false;
        };
        let mut others = self.active.iter().filter(|job| job.can_run_on(thread));
        if running.is_background {
            others.any(|job| !job.is_background || self.has_used_slice(running, now))
        } else {
            others.next().is_some() && self.has_used_slice(running, now)
        }
    }

    /// Whether the job on `thread` has used its slice while others wait for a
    /// slot. It then gives up its own: every slot could otherwise go to a job
    /// that never ends.
    pub fn should_give_slot(&self, thread: usize, now: Instant) -> bool {
        (!self.ready.is_empty() || !self.queue.is_empty())
            && self
                .running(thread)
                .is_some_and(|job| self.has_used_slice(job, now))
    }

    /// Put the job on `thread` behind the others there, and let the next run.
    pub fn yield_slice(&mut self, thread: usize, now: Instant) -> Option<u32> {
        let mut active = self.active.iter_mut();
        let running = active.find(|job| job.thread == thread && job.state == State::Running);
        if let Some(job) = running {
            job.state = State::Paused;
            job.turn = self.next_turn;
            self.next_turn += 1;
        }
        self.dispatch_thread(thread, now)
    }

    /// Give `thread` to the next job there, if none has it.
    pub fn dispatch_thread(&mut self, thread: usize, now: Instant) -> Option<u32> {
        if self.running(thread).is_some() {
            return None;
        }
        let there = self.active.iter_mut().filter(|job| job.can_run_on(thread));
        let job = there.min_by_key(|job| (job.is_background, job.turn))?;
        job.state = State::Running;
        job.since = now;
        Some(job.id)
    }

    /// Give every free slot to a job, and every free thread to one with a slot.
    /// Woken jobs come first, but let a new one in from time to time.
    fn fill(&mut self, now: Instant) -> Vec<Placed> {
        let mut placed = Vec::new();
        while self.active.len() < self.limits.slots {
            let is_ready_turn = self.queue.is_empty() || self.ready_streak < READY_BURST;
            if is_ready_turn && let Some((_, id)) = self.ready.pop_first() {
                self.ready_streak += u32::from(!self.queue.is_empty());
                let mut job = self.waiting.remove(&id).expect("a ready job waits");
                job.state = State::Paused;
                let thread = job.thread;
                self.active.push(job);
                placed.push(Placed { id, thread });
            } else if let Some(request) = self.queue.pop_front() {
                self.ready_streak = 0;
                self.queued_bytes = self.queued_bytes.saturating_sub(request.input_bytes);
                let thread = self.pick_thread();
                self.active.push(Job {
                    id: request.id,
                    thread,
                    state: State::Paused,
                    turn: self.next_turn,
                    since: now,
                    finish_on_cancel: request.finish_on_cancel,
                    is_background: false,
                    is_stopping: false,
                    deadline: request.deadline,
                });
                self.next_turn += 1;
                placed.push(Placed {
                    id: request.id,
                    thread,
                });
                self.dispatch_thread(thread, now);
            } else {
                break;
            }
        }
        for thread in 0..self.limits.worker_threads {
            self.dispatch_thread(thread, now);
        }
        placed
    }

    /// A thread that no job has, or else the one with the fewest jobs.
    fn pick_thread(&self) -> usize {
        let count = |thread| {
            self.active
                .iter()
                .filter(|job| job.thread == thread)
                .count()
        };
        (0..self.limits.worker_threads)
            .min_by_key(|&thread| (self.running(thread).is_some(), count(thread)))
            .expect("there is a thread")
    }
}

impl Job {
    fn can_wake(&self) -> bool {
        self.state == State::Waiting && !self.is_stopping
    }

    fn can_run_on(&self, thread: usize) -> bool {
        self.thread == thread && self.state == State::Paused && !self.is_stopping
    }
}

fn stop(job: &mut Job, ready: &mut BTreeMap<u64, u32>) -> StopAction {
    job.is_stopping = true;
    let (id, thread) = (job.id, job.thread);
    match job.state {
        State::Running => return StopAction::Interrupt { id },
        State::Ready => _ = ready.remove(&job.turn),
        State::Paused | State::Waiting => {}
    }
    StopAction::Claim { id, thread }
}

#[cfg(test)]
impl Scheduler {
    /// Whether job `id` has its thread and nothing stops it.
    pub fn runs(&self, id: u32) -> bool {
        let mut active = self.active.iter();
        active.any(|job| job.id == id && job.state == State::Running && !job.is_stopping)
    }

    /// Jobs that have not ended.
    pub fn known(&self) -> usize {
        self.queue.len() + self.active.len() + self.waiting.len()
    }

    /// What is true after every step.
    pub fn check(&self) {
        assert!(self.active.len() <= self.limits.slots);
        assert!(self.waiting.len() <= self.limits.waiting_count);
        let bytes: u64 = self.queue.iter().map(|job| job.input_bytes).sum();
        assert_eq!(bytes, self.queued_bytes);
        for thread in 0..self.limits.worker_threads {
            let there = self.active.iter().filter(|job| job.thread == thread);
            let running = there.filter(|job| job.state == State::Running).count();
            assert!(running <= 1, "thread {thread} has {running} jobs");
            let idles = running == 0 && self.active.iter().any(|job| job.can_run_on(thread));
            assert!(!idles, "thread {thread} has no job, and one waits for it");
        }
        for job in &self.active {
            assert_ne!(job.state, State::Ready, "job {} has a slot", job.id);
        }
        for (&id, job) in &self.waiting {
            assert_eq!(job.id, id);
            assert!(matches!(job.state, State::Waiting | State::Ready));
            let is_listed = self.ready.get(&job.turn) == Some(&id);
            assert_eq!(is_listed, job.state == State::Ready && !job.is_stopping);
        }
        assert!(self.ready.values().all(|id| self.waiting.contains_key(id)));
        let someone_wants_a_slot = !self.ready.is_empty() || !self.queue.is_empty();
        assert!(
            !someone_wants_a_slot || self.active.len() == self.limits.slots,
            "a slot is free, and a job waits for one"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(id: u32, input_bytes: u64) -> JobRequest {
        JobRequest {
            id,
            input_bytes,
            finish_on_cancel: false,
            deadline: None,
        }
    }

    fn with(threads: usize, change: impl FnOnce(&mut Limits)) -> Scheduler {
        let mut limits = Limits::for_threads(threads);
        change(&mut limits);
        Scheduler::new(limits)
    }

    #[test]
    fn the_queue_has_limits_but_takes_a_first_request_of_any_size() {
        let now = Instant::now();
        let mut s = with(1, |limits| {
            limits.slots = 1;
            limits.queue_count = 2;
            limits.queue_bytes = 100;
        });
        assert_eq!(s.request(request(1, 0), now).unwrap().len(), 1);
        assert_eq!(s.request(request(2, 500), now), Some(vec![]));
        assert_eq!(s.request(request(3, 1), now), None);
        let dropped = CancelAction::Stops(StopAction::Dropped { id: 2 });
        assert_eq!(s.cancel(2, now), dropped);
        assert!(s.request(request(4, 10), now).is_some());
        assert!(s.request(request(5, 10), now).is_some());
        assert_eq!(s.request(request(6, 10), now), None);
        s.check();
    }

    #[test]
    fn jobs_that_never_end_let_every_other_job_in() {
        let mut now = Instant::now();
        let mut s = with(1, |limits| limits.slots = 2);
        for id in 1..=4 {
            s.request(request(id, 0), now);
        }
        let mut seen = std::collections::HashSet::new();
        for _ in 0..12 {
            let id = s.running_on(0).unwrap();
            seen.insert(id);
            assert!(!s.should_give_slot(0, now));
            now += Duration::from_millis(11);
            assert!(s.should_give_slot(0, now));
            assert!(s.enter_wait(id, now).is_some());
            s.woken(id, now);
            s.check();
        }
        assert_eq!(seen.len(), 4);
    }

    #[test]
    fn a_new_request_gets_a_slot_among_woken_jobs() {
        let now = Instant::now();
        let mut s = with(1, |limits| limits.slots = 1);
        let woken = READY_BURST + 3;
        for id in 1..=woken {
            s.request(request(id, 0), now);
            s.enter_wait(id, now);
        }
        s.request(request(100, 0), now);
        for id in 1..=woken {
            s.woken(id, now);
        }
        s.request(request(101, 0), now);
        let mut order = Vec::new();
        while let Some(id) = s.running_on(0) {
            order.push(id);
            s.complete(id, now);
            s.check();
        }
        assert_eq!(order, [100, 1, 2, 3, 4, 101, 5, 6, 7]);
    }

    #[test]
    fn a_cancelled_job_that_finishes_runs_behind_the_others() {
        let now = Instant::now();
        let mut s = with(1, |limits| limits.slots = 3);
        let finishes = JobRequest {
            finish_on_cancel: true,
            ..request(1, 0)
        };
        s.request(finishes, now);
        assert_eq!(s.cancel(1, now), CancelAction::Finishes);
        assert!(!s.should_preempt_slice(0, now));
        s.request(request(2, 0), now);
        s.request(request(3, 0), now);
        // It gives way at once, and not only after its slice.
        assert!(s.should_preempt_slice(0, now));
        assert_eq!(s.yield_slice(0, now), Some(2));
        assert!(!s.should_preempt_slice(0, now));
        assert!(s.should_preempt_slice(0, now + Duration::from_millis(11)));
        assert_eq!(s.yield_slice(0, now), Some(3));
        assert_eq!(s.yield_slice(0, now), Some(2));
        s.complete(2, now);
        s.complete(3, now);
        assert_eq!(s.running_on(0), Some(1));
        assert_eq!(s.expire_deadlines(now), []);
        let expired = s.expire_deadlines(now + FINISH_BACKSTOP);
        assert_eq!(expired, [StopAction::Interrupt { id: 1 }]);
        assert_eq!(s.stop(1, now), CancelAction::Nothing);
    }

    #[test]
    fn a_job_keeps_its_slot_when_too_many_wait() {
        let now = Instant::now();
        let mut s = with(2, |limits| {
            limits.slots = 2;
            limits.waiting_count = 1;
        });
        for id in 1..=3 {
            s.request(request(id, 0), now);
        }
        s.enter_wait(1, now);
        assert_eq!(s.enter_wait(2, now), Some(vec![]));
        s.check();
        assert_eq!(s.woken(2, now), [Placed { id: 2, thread: 1 }]);
        assert!(s.runs(2) && s.runs(3));
        s.check();
    }
}
