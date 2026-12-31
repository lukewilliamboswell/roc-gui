//! The guard around `roc_dealloc` in a job.
//!
//! In a job, `roc_dealloc` runs with switches held off: no clock preemption
//! lands, and a stop waits until the drop has finished.
//!
//! The page's thread runs no job, so there the guard is the
//! identity.
//!
//! What runs inside the guard must not allocate from the job's arena, take a
//! lock, block, or switch coroutines.

/// Running a retire so that no switch, preemption or abandon can land
/// in the middle of it. Called by the `roc_dealloc` hook.
pub trait DeallocGuard {
    /// Run `f` with the depth guard raised. The outermost tail may then
    /// yield or abandon, but only after `f` has returned.
    fn without_switch<R>(&self, f: impl FnOnce() -> R) -> R;
}

/// What a drop did to a slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dropped {
    /// The slot was live: it is retired and on the retire stack. If
    /// `wake_reaper`, the stack was empty and the caller wakes the reaper.
    Retired {
        /// The stack was empty before this push.
        wake_reaper: bool,
    },
    /// Marked dropped, in one compare-and-swap; its owner publishes the
    /// drop to the retire stack once nothing can still name the slot: the
    /// page once the engine's batch has been applied (the batch rule), a
    /// job attempt at its next hosted effect or once its answer has been
    /// read (the answer rule), and a stop at once
    /// (`crate::heap`).
    Deferred,
    /// The slot was moved: only the slot is released. The resource lives on
    /// in the slot it moved to.
    SlotOnly,
    /// A request's slot, freed by one attempt: nothing changes. A re-run is
    /// handed the same box; the slot is retired when the request ends.
    Kept,
}
