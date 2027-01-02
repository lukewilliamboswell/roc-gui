//! How the heap tells its reaper that there is work.
//!
//! The reaper is one thread, which runs the destructors of retired handles. A
//! slot is free for the next handle only when its destructor has finished.

/// Told that a retire stack went from empty to non-empty. It never blocks, and
/// is called from any thread.
pub trait ReaperSignal: Send + Sync {
    /// Wake the reaper if it sleeps.
    fn notify(&self);
}
