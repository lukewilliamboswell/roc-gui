//! The shared atomic types the lock-free latch uses, switched to `loom`'s
//! under `--cfg loom` so `loom` can explore their interleavings
//!. Nothing else in the crate
//! names `std::sync::atomic` directly.

#[cfg(loom)]
pub(crate) use loom::sync::atomic::{AtomicU64, Ordering};

#[cfg(not(loom))]
pub(crate) use std::sync::atomic::{AtomicU64, Ordering};
