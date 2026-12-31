//! Worker job scheduling.
//!
//! This crate holds admission, memory, eviction and slices, and the jobs
//! that wait on the outside world: the active set, the detached waiting
//! set with its memory pool, the ready set and its re-admission
//! ([`scheduler`]). `wait_model.rs` drives it with the model's action names
//! and checks its invariants. It is a pure core: it calls no system function, starts
//! no thread, reads no clock and owns no global. Its shell
//! is `roc-gui-workers`.
//!
//! [`stream`] is a streaming task's delivery queue: the bounded buffer of
//! updates a job emitted and the page has not read, and the producer's wait
//! when it is full. Its model is the `stream_delivery` model.
//!
//! Ported from roc-native-windows `235419790947`,
//! `host/crates/host-scheduler`. The action names of its `worker_scheduler`
//! model match the public transitions of [`scheduler`].

pub mod scheduler;
pub mod stream;
#[cfg(test)]
mod stream_model;
#[cfg(test)]
mod wait_model;
