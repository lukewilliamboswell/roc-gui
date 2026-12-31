//! Which worker job has a thread, and what a stream has for its reader.
//!
//! [`scheduler`] holds the jobs that wait for a slot, take turns on a thread or
//! wait for the outside world. [`stream`] is the bounded queue of a streaming
//! task's updates. Both are pure: they call no system function, start no thread,
//! read no clock and own nothing global. `roc-gui-workers` drives them.
//!
//! Ported from roc-native-windows `235419790947`,
//! `host/crates/host-scheduler`, without its budget of memory.

pub mod scheduler;
#[cfg(test)]
mod scheduler_model;
pub mod stream;
#[cfg(test)]
mod stream_model;
