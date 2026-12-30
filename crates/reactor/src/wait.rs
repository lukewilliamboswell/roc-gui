//! The wait protocol's shared types.
//!
//! "Park this job until its token is woken, a deadline passes, or it must
//! stop", plus a wake call. Nothing in it is specific to sockets, and it is
//! not "wait on a set of handles". Every effect that waits (`sleep!`, a
//! connect, a read, a name lookup, a process exit, an open at a handle cap)
//! registers a wait, starts its operation, and parks.
//!
//! # The protocol
//!
//! Registration and park are two steps so the operation can be started in
//! between, with the token as its completion key. A wake can then arrive
//! before the job has yielded. The latch ([`crate::latch::Latch`]) makes
//! that safe, following the memory gate's early-grant latch:
//!
//! 1. The job, inside a host call with no owned values on the host frame,
//!    registers a wait. The latch is [`LatchState::Armed`]. The first
//!    registration of a run marks the run: from then on it is never re-run.
//! 2. The job starts its operation and parks, which yields to the worker
//!    thread's own loop with the wait reason.
//! 3. The loop, after the switch, moves the latch from `Armed` to
//!    [`LatchState::Parked`] in one compare-and-swap. If that fails, the
//!    latch has fired: the job resumes at once and keeps its slot. If it
//!    succeeds, the job is waiting and its slot is released.
//! 4. A waker moves the latch from `Armed` or `Parked` to
//!    [`LatchState::Fired`] in one compare-and-swap. Only the first fire
//!    wins: exactly one wake per registration. A waker that fires a
//!    `Parked` latch hands the job to the scheduler as ready.
//! 5. A stop fires the latch with [`FireCause::Stop`]. A stopped job is
//!    claimed and handed to the reaper; it is resumed once more, to release what its host
//!    frames own, and its Roc frames never run again.
//!
//! The token carries a sequence number, so a wake meant for an earlier
//! registration of the same attempt is [`crate::latch::Fire::Stale`] and
//! changes nothing.

/// The job attempt a wait belongs to. Opaque to the reactor: the host
/// crate maps it to its own job record. It is never reused within a
/// process, so a token outlives its attempt harmlessly.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AttemptKey(pub u64);

/// One registration of one attempt. A token is unique for the life of the
/// process: a later registration of the same attempt has a later `seq`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WaitToken {
    /// The attempt that registered.
    pub attempt: AttemptKey,
    /// This attempt's registration count, from 1.
    pub seq: u32,
}

/// Why a parked job resumed. A stop is not among them: a stopped job does
/// not resume.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WakeCause {
    /// Its token was woken: the operation completed, or failed, or the
    /// thing it waited for became available.
    Ready,
    /// The registration's deadline passed first.
    Deadline,
}

/// What fired a latch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FireCause {
    /// The job resumes with this cause.
    Wake(WakeCause),
    /// The job is being stopped (cancel, timeout or shutdown). It is claimed
    /// and handed to the reaper.
    Stop,
}

/// The states of one registration's latch. Exactly one transition into
/// [`LatchState::Fired`] happens per registration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LatchState {
    /// Registered; the job has not yet yielded.
    Armed,
    /// The job has yielded and holds no slot while it waits.
    Parked,
    /// Fired. If it fired while `Armed`, the job resumes without leaving its
    /// slot.
    Fired(FireCause),
}

/// Why arming a registration latch was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitRefused {
    /// The attempt already has a registration that has not fired. A job
    /// waits on one thing at a time.
    AlreadyRegistered,
}
