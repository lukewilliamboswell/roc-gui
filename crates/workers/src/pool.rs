//! The threads that run jobs.
//!
//! The scheduler decides which job has a thread. Each thread looks at its
//! decision and resumes that job, until the job leaves the thread. Every change
//! of the scheduler's state happens under one lock, and no job runs under it.

use crate::clock;
use crate::counters::COUNTERS;
use crate::job::{Ended, Failure, Frame, Job, Spent, Step, Stop, Work, set_current};
use crate::lock;
use crate::preempt::Clock;
use crate::reactor::Reactor;
use crate::stack::{self, Stack};
use corosensei::{Coroutine, CoroutineResult};
use roc_gui_reactor::latch::ParkCas;
use roc_gui_reactor::time::Deadline;
use roc_gui_scheduler::scheduler::{
    CancelAction, DeadlineAction, FINISH_BACKSTOP, JobRequest, Limits, MemoryExpect, MemoryLimit,
    Priority, ReleaseActions, RequestDecision, Scheduler, WaitPlacement, WokenWait,
};
use std::collections::HashMap;
use std::collections::hash_map::Entry::{Occupied, Vacant};
use std::io;
use std::ptr::null;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The scheduler can hold jobs back until others free memory. Here only a
/// job's own limit bounds it, and the system's memory bounds them all.
const NO_BUDGET: u64 = u64::MAX / 4;

/// How a job runs, beside what it runs.
#[derive(Clone, Debug, Default)]
pub struct Terms {
    /// Names the kind of job.
    pub task: String,
    pub input_bytes: u64,
    pub timeout: Option<Duration>,
    /// A cancel lets the job end by itself.
    pub finish_on_cancel: bool,
    /// Quitting waits for the job.
    pub finish_on_quit: bool,
}

pub(crate) struct Shared {
    state: Mutex<State>,
    /// One for each thread: it has something to do.
    work: Vec<Condvar>,
    slice_over: Vec<Arc<AtomicBool>>,
    clocks: Vec<Clock>,
    /// No job is left.
    empty: Condvar,
    pub(crate) reactor: Reactor,
}

struct State {
    scheduler: Scheduler,
    jobs: HashMap<u32, Entry>,
    /// Stopped jobs that their threads must take apart.
    stopped: Vec<Vec<u32>>,
    next_id: u32,
    /// The reactor looks regularly whether a slice is over.
    ticking: bool,
    closed: bool,
}

struct Entry {
    job: Arc<Job>,
    finish_on_quit: bool,
}

/// A fixed number of threads and any number of jobs.
pub struct Pool {
    shared: Arc<Shared>,
    threads: Mutex<Vec<JoinHandle<()>>>,
}

impl Pool {
    pub fn start(threads: usize) -> io::Result<Self> {
        let threads = threads.max(1);
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                scheduler: Scheduler::new(NO_BUDGET, Limits::for_threads(threads)),
                jobs: HashMap::new(),
                stopped: vec![Vec::new(); threads],
                next_id: 1,
                ticking: false,
                closed: false,
            }),
            work: (0..threads).map(|_| Condvar::new()).collect(),
            slice_over: (0..threads).map(|_| Arc::default()).collect(),
            clocks: (0..threads).map(|_| Clock::default()).collect(),
            empty: Condvar::new(),
            reactor: Reactor::new()?,
        });
        let pool = Self {
            shared,
            threads: Mutex::default(),
        };
        for index in 0..threads {
            let shared = pool.shared.clone();
            pool.spawn(format!("worker {index}"), move || run(&shared, index))?;
        }
        let shared = pool.shared.clone();
        pool.spawn("worker waits".into(), move || shared.reactor.run(&shared))?;
        Ok(pool)
    }

    fn spawn(&self, name: String, run: impl FnOnce() + Send + 'static) -> io::Result<()> {
        let thread = std::thread::Builder::new().name(name).spawn(run)?;
        COUNTERS.threads.add(1);
        lock(&self.threads).push(thread);
        Ok(())
    }

    /// Run `work` as soon as a thread has time. The answer names the job for
    /// [`Pool::cancel`].
    pub fn ask(&self, terms: Terms, work: Arc<dyn Work>) -> u32 {
        COUNTERS.asked.add(1);
        let now = Instant::now();
        let deadline = terms.timeout.and_then(|timeout| now.checked_add(timeout));
        let mut state = self.shared.lock();
        let id = state.next_id;
        state.next_id = id.checked_add(1).expect("jobs are fewer than 2^32");
        let decision = state.scheduler.request(
            JobRequest {
                id,
                task: terms.task,
                input_bytes: terms.input_bytes,
                memory_expect: MemoryExpect::Bytes(0),
                memory_limit: MemoryLimit::Unlimited,
                finish_on_cancel: terms.finish_on_cancel,
                priority: Priority::Foreground,
                deadline,
            },
            now,
        );
        match decision {
            RequestDecision::Refused => {
                drop(state);
                work.end(Ended::Refused, Spent::default());
            }
            RequestDecision::Accepted { admitted, .. } => {
                let job = Arc::new(Job::new(id, work, self.shared.clone()));
                let finish_on_quit = terms.finish_on_quit;
                state.jobs.insert(
                    id,
                    Entry {
                        job,
                        finish_on_quit,
                    },
                );
                if let Some(admitted) = admitted {
                    self.shared.work[admitted.owner_thread].notify_one();
                }
                if let Some(timeout) = terms.timeout {
                    self.shared.reactor.time_job(clock::after(timeout), id);
                }
            }
        }
        id
    }

    /// Stop a job, unless its terms let it finish.
    pub fn cancel(&self, id: u32) {
        self.shared.stop(id, Scheduler::cancel);
    }

    /// Whether a job with this much input would be refused now.
    pub fn is_full(&self, input_bytes: u64) -> bool {
        self.shared.lock().scheduler.is_full(input_bytes)
    }

    /// Call `f` at `at`, on the thread that ends waits. It must not block.
    pub fn at(&self, at: Deadline, f: impl FnOnce() + Send + 'static) {
        self.shared.reactor.call(at, Box::new(f));
    }

    /// Jobs that have not ended.
    pub fn jobs(&self) -> usize {
        self.shared.lock().jobs.len()
    }

    /// Jobs that quitting waits for and that have not ended.
    pub fn must_finish(&self) -> usize {
        let state = self.shared.lock();
        let jobs = state.jobs.values();
        jobs.filter(|entry| entry.finish_on_quit).count()
    }

    /// Stop every job but those that quitting waits for.
    pub fn stop_others(&self) {
        self.stop_where(|entry| !entry.finish_on_quit);
    }

    /// Stop every job.
    pub fn stop_all(&self) {
        self.stop_where(|_| true);
    }

    fn stop_where(&self, is_over: impl Fn(&Entry) -> bool) {
        let ids: Vec<u32> = {
            let state = self.shared.lock();
            let over = state.jobs.iter().filter(|(_, entry)| is_over(entry));
            over.map(|(&id, _)| id).collect()
        };
        for id in ids {
            self.shared.stop(id, Scheduler::stop);
        }
    }

    /// Stop every job but those that quitting waits for, and wait until all
    /// have ended.
    pub fn close(&self) {
        self.shared.lock().closed = true;
        self.stop_others();
        let mut state = self.shared.lock();
        while !state.jobs.is_empty() {
            state = wait(&self.shared.empty, state);
        }
        drop(state);
        for thread in &self.shared.work {
            thread.notify_all();
        }
        self.shared.reactor.wake();
        for thread in std::mem::take(&mut *lock(&self.threads)) {
            assert!(thread.join().is_ok(), "a thread of the pool panicked");
        }
    }
}

fn wait<'a, T>(condvar: &Condvar, guard: MutexGuard<'a, T>) -> MutexGuard<'a, T> {
    condvar.wait(guard).unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    /// Tell the threads that a scheduler's step gave something to do.
    fn follow(&self, release: ReleaseActions) {
        debug_assert!(
            release.victims.is_empty()
                && release.woken.is_empty()
                && release.out_of_memory.is_empty(),
            "no budget holds a job back"
        );
        for job in release.admitted {
            self.work[job.owner_thread].notify_one();
        }
        for job in release.resumed {
            self.work[job.owner_thread].notify_one();
        }
    }

    /// The wait of a parked job is over.
    pub(crate) fn woken(&self, id: u32) {
        let mut state = self.lock();
        self.ready(&mut state, id);
    }

    fn ready(&self, state: &mut State, id: u32) {
        match state.scheduler.woken(id, Instant::now()) {
            WokenWait::NotWaiting => {}
            WokenWait::Resume(job, release) => {
                self.work[job.owner_thread].notify_one();
                self.follow(release);
            }
            WokenWait::Ready(release) => self.follow(release),
        }
    }

    /// Take a job off its thread until it is woken.
    fn set_aside(&self, state: &mut State, id: u32) -> bool {
        match state.scheduler.enter_wait(id, Instant::now()) {
            Some(WaitPlacement::Detached { release } | WaitPlacement::InSlot { release }) => {
                self.follow(release);
                true
            }
            None => false,
        }
    }

    fn stop(&self, id: u32, how: fn(&mut Scheduler, u32, Instant) -> CancelAction) {
        let mut state = self.lock();
        let ended = match how(&mut state.scheduler, id, Instant::now()) {
            CancelAction::NotFound => None,
            CancelAction::DroppedQueued { id } => state.jobs.remove(&id),
            CancelAction::ClaimAbandon { id, owner_thread } => {
                self.claim(&mut state, id, owner_thread, Stop::Cancel);
                None
            }
            CancelAction::PreemptAbandon { id, .. } => {
                interrupt(&state, id, Stop::Cancel);
                None
            }
            CancelAction::ContinueFinish { release } => {
                self.follow(release);
                self.reactor.time_job(clock::after(FINISH_BACKSTOP), id);
                None
            }
        };
        self.never_ran(state, ended, Ended::Cancelled);
    }

    /// End jobs whose time is over.
    pub(crate) fn expire(&self) {
        let mut state = self.lock();
        let mut ended = Vec::new();
        for action in state.scheduler.expire_deadlines(Instant::now()) {
            match action {
                DeadlineAction::DroppedQueued { id } => ended.extend(state.jobs.remove(&id)),
                DeadlineAction::ClaimAbandon { id, owner_thread } => {
                    self.claim(&mut state, id, owner_thread, Stop::Timeout);
                }
                DeadlineAction::PreemptAbandon { id, .. } => {
                    interrupt(&state, id, Stop::Timeout);
                }
            }
        }
        self.never_ran(state, ended, Ended::TimedOut);
    }

    /// Hand a stopped job that does not run to its thread.
    fn claim(&self, state: &mut State, id: u32, thread: usize, stop: Stop) {
        interrupt(state, id, stop);
        state.stopped[thread].push(id);
        self.work[thread].notify_one();
    }

    /// Tell those that waited for `jobs`, which never got a thread.
    fn never_ran(
        &self,
        state: MutexGuard<'_, State>,
        jobs: impl IntoIterator<Item = Entry>,
        ended: Ended,
    ) {
        drop(state);
        let mut any = false;
        for Entry { job, .. } in jobs {
            any = true;
            self.reactor.forget_job(job.id);
            COUNTERS.stopped.add(1);
            job.work.end(ended, job.spent());
        }
        if any && self.lock().jobs.is_empty() {
            self.empty.notify_all();
        }
    }

    /// Mark the jobs that have run long enough while others wait. Answers
    /// whether any job runs, or `None` when the pool is closed.
    pub(crate) fn tick(&self) -> Option<bool> {
        let mut state = self.lock();
        if state.closed && state.jobs.is_empty() {
            return None;
        }
        if !state.ticking {
            return Some(false);
        }
        let now = Instant::now();
        state.ticking = false;
        for (thread, slice_over) in self.slice_over.iter().enumerate() {
            let Some(running) = state.scheduler.running_on(thread) else {
                continue;
            };
            state.ticking = true;
            let is_stopped = state.jobs[&running].job.stopped().is_some();
            if is_stopped
                || state.scheduler.should_preempt_slice(thread, now)
                || state.scheduler.should_give_slot(thread, now)
            {
                slice_over.store(true, Ordering::Relaxed);
                self.clocks[thread].interrupt();
            }
        }
        Some(state.ticking)
    }
}

fn interrupt(state: &State, id: u32, stop: Stop) {
    if let Some(Entry { job, .. }) = state.jobs.get(&id) {
        job.set_stop(stop);
        // Nothing but the stop ends its wait from now on.
        job.latch.fire_stop();
    }
}

/// One job that has a stack.
struct Started {
    coroutine: Coroutine<(), Step, (), Stack>,
    /// The coroutine points here.
    frame: Box<Frame>,
}

/// One thread of the pool.
fn run(shared: &Arc<Shared>, thread: usize) {
    shared.clocks[thread].begin();
    let mut started: HashMap<u32, Started> = HashMap::new();
    let mut state = shared.lock();
    loop {
        let next = state.stopped[thread].pop().or_else(|| {
            let running = state.scheduler.running_on(thread);
            running.or_else(|| state.scheduler.dispatch_thread(thread, Instant::now()))
        });
        let Some(id) = next else {
            if state.closed && state.jobs.is_empty() {
                return;
            }
            state = wait(&shared.work[thread], state);
            continue;
        };
        let job = state.jobs[&id].job.clone();
        if !state.ticking {
            state.ticking = true;
            shared.reactor.wake();
        }
        drop(state);
        state = resume(shared, thread, &mut started, job);
    }
}

fn resume<'a>(
    shared: &'a Arc<Shared>,
    thread: usize,
    started: &mut HashMap<u32, Started>,
    job: Arc<Job>,
) -> MutexGuard<'a, State> {
    let id = job.id;
    let entry = match started.entry(id) {
        Occupied(entry) => entry.into_mut(),
        Vacant(empty) => {
            if let Some(ended) = job.stopped() {
                return finish(shared, job, ended);
            }
            let Ok(stack) = stack::take() else {
                return finish(shared, job, Ended::Failed(Failure::Executor));
            };
            COUNTERS.started.add(1);
            empty.insert(begin(stack, job.clone(), shared.slice_over[thread].clone()))
        }
    };
    shared.slice_over[thread].store(false, Ordering::Relaxed);
    set_current(&raw const *entry.frame);
    let step = entry.coroutine.resume(());
    set_current(null());
    let ended = match step {
        CoroutineResult::Yield(Step::Slice) => {
            COUNTERS.slices.add(1);
            job.slices.fetch_add(1, Ordering::Relaxed);
            let mut state = shared.lock();
            // A stopped job goes on until it ends.
            if job.stopped().is_none() {
                let now = Instant::now();
                // Set aside and woken, it stands behind every ready job.
                if state.scheduler.should_give_slot(thread, now) && shared.set_aside(&mut state, id)
                {
                    shared.ready(&mut state, id);
                } else {
                    let _ = state.scheduler.yield_slice(thread, now);
                }
            }
            return state;
        }
        CoroutineResult::Yield(Step::Park(seq)) => {
            let mut state = shared.lock();
            // The lock makes the job wait before its waker can be here, and
            // keeps a stop from coming in between.
            if job.stopped().is_none()
                && job.latch.try_park(seq) == ParkCas::Parked
                && shared.set_aside(&mut state, id)
            {
                COUNTERS.parked.add(1);
                job.waits.fetch_add(1, Ordering::Relaxed);
                let waiting = state.scheduler.waiting_count();
                COUNTERS
                    .most_parked
                    .at_least(u64::try_from(waiting).unwrap_or(u64::MAX));
            }
            return state;
        }
        CoroutineResult::Yield(Step::Failed(failure)) => Ended::Failed(failure),
        CoroutineResult::Yield(Step::Stopped) => job.stopped().unwrap_or(Ended::Cancelled),
        CoroutineResult::Return(()) => job.stopped().unwrap_or(Ended::Returned),
    };
    let Started { mut coroutine, .. } = started.remove(&id).expect("the job has just run");
    // SAFETY: an ended job is not resumed. Its host frames have returned but
    // for those below Roc's, and they hold nothing that needs a drop.
    unsafe { coroutine.force_reset() };
    stack::give_back(coroutine.into_stack());
    finish(shared, job, ended)
}

fn begin(stack: Stack, job: Arc<Job>, slice_over: Arc<AtomicBool>) -> Started {
    let frame = Box::new(Frame::new(job, slice_over));
    let own = &raw const *frame;
    let coroutine = Coroutine::with_stack(stack, move |yielder, ()| {
        // SAFETY: the frame outlives the coroutine, which only runs while the
        // thread holds both.
        let frame = unsafe { &*own };
        frame.yielder.set(yielder);
        frame.job.work.run();
    });
    Started { coroutine, frame }
}

fn finish(shared: &Arc<Shared>, job: Arc<Job>, ended: Ended) -> MutexGuard<'_, State> {
    match ended {
        Ended::Returned => COUNTERS.returned.add(1),
        Ended::Failed(_) => COUNTERS.faulted.add(1),
        _ => COUNTERS.stopped.add(1),
    }
    shared.reactor.forget_job(job.id);
    job.work.end(ended, job.spent());
    let mut state = shared.lock();
    let now = Instant::now();
    let release = if ended == Ended::Returned {
        state.scheduler.complete_finish(job.id, now)
    } else {
        state.scheduler.complete_abandon(job.id, false, now)
    };
    shared.follow(release.unwrap_or_default());
    // A stop that came while the job ended has put it on this list.
    for stopped in &mut state.stopped {
        stopped.retain(|&id| id != job.id);
    }
    state.jobs.remove(&job.id);
    if state.jobs.is_empty() {
        shared.empty.notify_all();
        if state.closed {
            for thread in &shared.work {
                thread.notify_all();
            }
        }
    }
    state
}
