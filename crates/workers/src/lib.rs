//! Worker jobs that wait without holding a thread.
//!
//! A job runs compiled Roc code on a stack of its own. When it waits, for a
//! timer, a socket, a program or a call that blocks, its stack is set aside
//! and its thread runs other jobs. It goes on later, always on the thread that
//! it started on.
//!
//! - [`service`]: how a request of the page reaches a service and how its
//!   answers come back. Every service uses it, not only this one.
//! - [`requests`]: the worker service: tasks, streams and preparations.
//! - [`question`]: those requests as they are on the wire.
//! - [`calls`]: what the program's code can ask of the host in a job.
//! - [`pool`]: which job has a thread, and how a job stops.
//! - [`job`]: what a running job can do: wait, give way and end.
//! - [`reactor`]: the one thread that ends waits for time and for sockets.
//! - [`blocking`]: a few threads for calls that have no other form.
//! - [`handles`]: resources that Roc's reference counting releases.
//! - [`files`]: the files that the page and its jobs hold.
//! - [`heap`]: what a job has allocated, so that a stop can free it.
//!
//! In a browser jobs run in web workers, which JavaScript starts, so there only
//! the services' seam, the requests, the grants and the handles are built.
//!
//! The crate knows nothing of the user interface. The scheduler, the wait
//! latch and the handle heap are pure cores in crates of their own.

pub mod files;
pub mod grants;
pub mod handles;
pub mod question;
pub mod service;

#[cfg(not(target_family = "wasm"))]
pub mod blocking;
#[cfg(not(target_family = "wasm"))]
pub mod calls;
#[cfg(not(target_family = "wasm"))]
pub mod clock;
#[cfg(unix)]
mod cmd;
#[cfg(not(target_family = "wasm"))]
pub mod counters;
#[cfg(not(target_family = "wasm"))]
pub mod heap;
#[cfg(unix)]
mod incoming;
#[cfg(not(target_family = "wasm"))]
pub mod job;
#[cfg(not(target_family = "wasm"))]
pub mod net;
#[cfg(not(target_family = "wasm"))]
pub mod pool;
#[cfg(not(target_family = "wasm"))]
mod preempt;
#[cfg(not(target_family = "wasm"))]
pub mod reactor;
#[cfg(not(target_family = "wasm"))]
pub mod requests;
#[cfg(not(target_family = "wasm"))]
mod stack;
#[cfg(unix)]
mod tcp;
#[cfg(not(target_family = "wasm"))]
mod updates;

/// The text of a lock whose last holder panicked is still whole here: every
/// critical section leaves it consistent.
pub(crate) fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
