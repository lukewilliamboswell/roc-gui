//! The I/O reactor's core.
//!
//! This crate holds the deadline heap, the register-against-wake latch, and
//! the shared wait vocabulary. It is a pure core: it calls no system function, starts
//! no thread, reads no clock and owns no global. Its shell (the readiness loop
//! and the operations in flight) is in
//! `roc-gui-workers`.
//!
//! - [`wait`]: the wait token, latch states, and wake causes shared by every
//!   effect that waits.
//! - [`latch`]: the register-against-wake latch, one atomic word per
//!   attempt.
//! - [`deadline`]: the deadline heap the reactor thread takes its timeout
//!   from.
//! - [`time`]: time as a number.
//!
//! Ported from roc-native-windows `235419790947`, `host/crates/host-reactor`.
//! The property test in `tests/latch_model.rs` drives the latch with the
//! action names of its `host_reactor` model
//! and invariants; `loom` checks the latch races under `--cfg loom`.

pub mod deadline;
pub mod latch;
mod sync;
pub mod time;
pub mod wait;
