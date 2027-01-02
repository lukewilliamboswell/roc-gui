//! What a running job can do: allocate, wait, give way and end.
//!
//! These functions act on the job that has the calling thread. A job stays on
//! one thread for life, so what it knows of its thread is true after a wait.
//! It must hold no lock across one: the thread runs other jobs meanwhile.
//!
//! A job that stops, crashes or runs out of memory is never unwound, because
//! nothing can unwind Roc's frames. Its last hosted call gives up the thread
//! and is never resumed. So below Roc's frames nothing may need a drop, and
//! above them every host frame has returned by then.

use crate::clock;
use crate::heap::Heap;
use crate::pool::Shared;
pub use crate::question::Failure;
use corosensei::Yielder;
use roc_gui_reactor::latch::{Fire, Latch};
use roc_gui_reactor::time::Deadline;
use roc_gui_reactor::wait::{AttemptKey, FireCause, WaitToken};
use std::any::Any;
use std::cell::Cell;
use std::ptr::{NonNull, null};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering, compiler_fence};
use std::time::Duration;

pub use roc_gui_reactor::wait::WakeCause;

/// What a job runs, and who hears of its end.
pub trait Work: Any + Send + Sync {
    /// Where the job's allocations go.
    fn heap(&self) -> &Heap;

    /// Run on the job's own stack. Nothing that needs a drop may be alive
    /// here while Roc's code runs, because a stopped job never comes back.
    fn run(&self);

    /// The job has ended, and nothing of it runs any more. This is called
    /// once, for a job that never started too, on any thread and with no lock
    /// held.
    fn end(&self, ended: Ended, spent: Spent);
}

/// How often a job left its thread.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Spent {
    /// To wait.
    pub waits: u32,
    /// To let another job run.
    pub slices: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    Returned,
    Failed(Failure),
    Cancelled,
    TimedOut,
    /// Too many jobs wait for a turn already.
    Refused,
}

/// The job is being stopped. Return at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stopped;

/// What ended a job from outside.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Stop {
    Cancel = 1,
    Timeout = 2,
}

/// What a job tells its thread as it leaves it.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Step {
    /// Its slice is over.
    Slice,
    /// It waits on this registration of its latch.
    Park(u32),
    Failed(Failure),
    Stopped,
}

/// The part of a job that other threads reach.
pub struct Job {
    pub(crate) id: u32,
    pub(crate) work: Arc<dyn Work>,
    pub(crate) pool: Arc<Shared>,
    pub(crate) latch: Latch,
    stop: AtomicU8,
    pub(crate) waits: AtomicU32,
    pub(crate) slices: AtomicU32,
}

impl Job {
    pub(crate) fn new(id: u32, work: Arc<dyn Work>, pool: Arc<Shared>) -> Self {
        Self {
            id,
            work,
            pool,
            latch: Latch::new(),
            stop: AtomicU8::new(0),
            waits: AtomicU32::new(0),
            slices: AtomicU32::new(0),
        }
    }

    pub(crate) fn spent(&self) -> Spent {
        Spent {
            waits: self.waits.load(Ordering::Relaxed),
            slices: self.slices.load(Ordering::Relaxed),
        }
    }

    pub fn work(&self) -> &dyn Work {
        &*self.work
    }

    /// The first stop decides.
    pub(crate) fn set_stop(&self, stop: Stop) {
        let _ = self
            .stop
            .compare_exchange(0, stop as u8, Ordering::AcqRel, Ordering::Acquire);
    }

    pub(crate) fn stopped(&self) -> Option<Ended> {
        match self.stop.load(Ordering::Acquire) {
            0 => None,
            stop if stop == Stop::Timeout as u8 => Some(Ended::TimedOut),
            _ => Some(Ended::Cancelled),
        }
    }
}

/// Ends one wait of one job. Waking a wait that is over does nothing.
#[derive(Clone)]
pub struct Waker {
    job: Arc<Job>,
    seq: u32,
}

impl Waker {
    pub fn wake(&self) {
        self.fire(WakeCause::Ready);
    }

    pub(crate) fn fire(&self, cause: WakeCause) {
        if let Fire::Delivered { was_parked: true } =
            self.job.latch.fire(self.seq, FireCause::Wake(cause))
        {
            self.job.pool.woken(self.job.id);
        }
    }

    pub(crate) fn token(&self) -> WaitToken {
        WaitToken {
            attempt: AttemptKey(u64::from(self.job.id)),
            seq: self.seq,
        }
    }

    pub(crate) fn pool(&self) -> &Arc<Shared> {
        &self.job.pool
    }
}

/// The part of a job that only its own thread touches.
pub(crate) struct Frame {
    pub(crate) job: Arc<Job>,
    /// Set by the thread when the slice of its job is over.
    pub(crate) slice_over: Arc<AtomicBool>,
    pub(crate) yielder: Cell<*const Yielder<(), Step>>,
    /// Above zero while the job runs the host's code, not Roc's. A clock may
    /// interrupt the job only at zero.
    inside: AtomicU32,
    seq: Cell<u32>,
    /// It has dropped a handle that is not given up yet.
    drops: Cell<bool>,
}

thread_local! {
    static CURRENT: Cell<*const Frame> = const { Cell::new(null()) };
}

/// The thread is about to run `frame`, or has stopped running it.
pub(crate) fn set_current(frame: *const Frame) {
    CURRENT.set(frame);
}

fn current() -> Option<&'static Frame> {
    // SAFETY: the thread sets the pointer only while the frame lives and its
    // job runs, and the caller is that job. No caller keeps the reference
    // after the job's end.
    unsafe { CURRENT.get().as_ref() }
}

impl Frame {
    pub(crate) fn new(job: Arc<Job>, slice_over: Arc<AtomicBool>) -> Self {
        Self {
            job,
            slice_over,
            yielder: Cell::new(null()),
            inside: AtomicU32::new(1),
            seq: Cell::new(0),
            drops: Cell::new(false),
        }
    }

    fn leave(&self, step: Step) {
        // No clock may interrupt a change of stacks.
        self.enter();
        // SAFETY: the job's first frame set the yielder, and that frame lives
        // as long as the job runs.
        unsafe { (*self.yielder.get()).suspend(step) };
        self.exit();
    }

    fn end(&self, step: Step) -> ! {
        self.leave(step);
        unreachable!("a job that has ended was resumed")
    }

    /// Whether this was Roc's code until now.
    fn enter(&self) -> bool {
        // Only this thread, or a signal on it, reads the number. So it needs
        // no more than its place in the program's order.
        let inside = self.inside.load(Ordering::Relaxed);
        self.inside.store(inside + 1, Ordering::Relaxed);
        compiler_fence(Ordering::SeqCst);
        inside == 0
    }

    fn exit(&self) {
        compiler_fence(Ordering::SeqCst);
        let inside = self.inside.load(Ordering::Relaxed);
        self.inside.store(inside - 1, Ordering::Relaxed);
    }

    /// Between two steps of Roc's code, but in the host's: end the job if it
    /// must end, and let others run if its slice is over.
    fn between(&self) {
        loop {
            if self.job.stopped().is_some() {
                self.end(Step::Stopped);
            }
            if self.job.work.heap().is_over() {
                self.end(Step::Failed(Failure::OutOfMemory));
            }
            if !self.slice_over.swap(false, Ordering::Relaxed) {
                return;
            }
            self.leave(Step::Slice);
        }
    }
}

/// Whether a job has this thread.
pub fn is_running() -> bool {
    current().is_some()
}

/// Roc has freed the box of a handle on this thread.
pub(crate) fn dropped_handle() {
    if let Some(frame) = current() {
        frame.drops.set(true);
    }
}

/// Whether the running job has dropped handles since this was asked.
pub(crate) fn take_drops() -> bool {
    current().is_some_and(|frame| frame.drops.take())
}

/// Room in the memory of the running job, or `None` when no job runs. This is
/// one of the places where a job gives way.
pub fn alloc(size: usize, alignment: usize) -> Option<NonNull<u8>> {
    let frame = current()?;
    let was_roc = frame.enter();
    let address = frame.job.work.heap().alloc(size, alignment);
    allocated(frame, was_roc, address)
}

fn allocated(frame: &Frame, was_roc: bool, address: Option<NonNull<u8>>) -> Option<NonNull<u8>> {
    if address.is_none() {
        frame.end(Step::Failed(Failure::OutOfMemory));
    }
    if was_roc {
        frame.between();
    }
    frame.exit();
    address
}

/// Whether a job runs here. Then what it had at `address` is free.
///
/// # Safety
/// In a job, `address` came from [`alloc`] in this job and is freed once.
pub unsafe fn free(address: NonNull<u8>) -> bool {
    let Some(frame) = current() else {
        return false;
    };
    frame.enter();
    // SAFETY: the caller's promise.
    unsafe { frame.job.work.heap().free(address) };
    frame.exit();
    true
}

/// As [`alloc`], for more or less room for what lies at `address`.
///
/// # Safety
/// As for [`free`].
pub unsafe fn realloc(address: NonNull<u8>, size: usize, alignment: usize) -> Option<NonNull<u8>> {
    let frame = current()?;
    let was_roc = frame.enter();
    // SAFETY: the caller's promise.
    let address = unsafe { frame.job.work.heap().grow_to(address, size, alignment) };
    allocated(frame, was_roc, address)
}

/// Do the host's part of a call that Roc made, or answer `None` when no job
/// runs. A job that is being stopped does not return from here, so the result
/// must need no drop.
pub fn call<R>(f: impl FnOnce(&Job) -> Result<R, Stopped>) -> Option<R> {
    let frame = current()?;
    frame.enter();
    let Ok(result) = f(&frame.job) else {
        frame.end(Step::Stopped);
    };
    frame.between();
    frame.exit();
    Some(result)
}

/// Do a small step that must be whole, in a job or outside of one. It must not
/// wait.
pub fn whole<R>(f: impl FnOnce() -> R) -> R {
    let Some(frame) = current() else {
        return f();
    };
    frame.enter();
    let result = f();
    frame.exit();
    result
}

/// Run Roc's code in the running job. From here on the job may end at any
/// point, so nothing below may need a drop.
pub fn in_roc<R>(f: impl FnOnce() -> R) -> R {
    let Some(frame) = current() else {
        return f();
    };
    frame.exit();
    let result = f();
    frame.enter();
    result
}

/// A clock interrupted the thread at an instruction of the program itself. If
/// that was Roc's code, the job gives way or ends there.
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
pub(crate) fn interrupted() {
    let Some(frame) = current() else {
        return;
    };
    if frame.enter() {
        if frame.slice_over.load(Ordering::Relaxed) {
            crate::counters::COUNTERS.preempted.add(1);
        }
        frame.between();
    }
    frame.exit();
}

/// End the running job, or return when no job runs.
pub fn fail(failure: Failure) {
    if let Some(frame) = current() {
        frame.end(Step::Failed(failure));
    }
}

/// Leave the thread until the waker that `start` gets is used or the deadline
/// passes. `start` runs at once, on this thread. It may use the waker already.
pub fn wait(deadline: Option<Deadline>, start: impl FnOnce(Waker)) -> Result<WakeCause, Stopped> {
    let frame = current().expect("only a job waits");
    let job = &frame.job;
    if job.stopped().is_some() {
        return Err(Stopped);
    }
    let seq = frame.seq.get().wrapping_add(1);
    frame.seq.set(seq);
    job.latch
        .arm(seq)
        .expect("a job waits for one thing at a time");
    let waker = Waker {
        job: job.clone(),
        seq,
    };
    let due = deadline.map(|at| job.pool.reactor.due(at, waker.clone()));
    start(waker);
    frame.leave(Step::Park(seq));
    drop(due);
    let cause = job.latch.consume(seq).or_else(|| {
        // The thread did not let a stopped job park.
        job.latch.fire_stop();
        job.latch.consume(seq)
    });
    match cause {
        Some(FireCause::Wake(cause)) if job.stopped().is_none() => Ok(cause),
        _ => Err(Stopped),
    }
}

/// Let other jobs run if this one has had its slice, in the middle of a long
/// call.
pub fn give_way() -> Result<(), Stopped> {
    let frame = current().expect("only a job gives way");
    if frame.job.stopped().is_some() {
        return Err(Stopped);
    }
    if frame.slice_over.swap(false, Ordering::Relaxed) {
        frame.leave(Step::Slice);
    }
    Ok(())
}

/// Wait this long.
pub fn sleep(time: Duration) -> Result<(), Stopped> {
    wait(Some(clock::after(time)), drop).map(|_| ())
}
