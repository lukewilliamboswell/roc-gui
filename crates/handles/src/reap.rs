//! The reaper's door for retired handles, seen from the heap.
//!
//! The reaper is one thread. It runs the destructors of retired handles. The heap only
//! ever needs to tell it there is work. A slot returns to its kind's free
//! list, with its generation bumped, only when its destructor has finished;
//! the reaper then wakes any job waiting at that kind's cap through
//! [`CapWake`].

/// Telling the reaper that a retire stack went from empty to non-empty.
/// Never blocks, callable from any thread,
/// inside the dealloc guard included.
pub trait ReaperSignal: Send + Sync {
    /// Wake the reaper if it sleeps.
    fn notify(&self);
}

/// The hook the reaper calls after freeing slots of a kind, so a job that
/// waits at that kind's cap can try again (through the wait
/// primitive's latch).
pub trait CapWake: Send + Sync {
    /// Slots of `kind` were freed.
    fn freed(&self, kind: crate::token::Kind);
}

/// A reaper with no jobs that wait at a cap, for tests of the heap alone.
#[derive(Debug, Default)]
pub struct NoCapWaiters;

impl CapWake for NoCapWaiters {
    fn freed(&self, _kind: crate::token::Kind) {}
}
