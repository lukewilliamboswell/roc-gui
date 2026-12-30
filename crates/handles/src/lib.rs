//! Host-owned handles: a typed heap of resources
//! released through Roc's reference counting.
//!
//! The crate is a pure core: it calls no system function, starts no
//! thread, reads no clock and owns no global. Its shell (the reserved address range, the
//! `roc_dealloc` hook and the reaper thread) is in `roc-gui-workers`.
//!
//! - [`token`]: `generation | kind | index`, checked on every use.
//! - [`table`]: one kind's slots, owners and resources, and its caps.
//! - [`heap`]: the registered kinds, the lock-free drop, publication past
//!   the engine's batch and a job's answer, and the retire stack.
//! - [`ledger`]: the per-owner lists retired when an owner ends.
//! - [`guard`], [`reap`], [`memory`], [`slot`]: the seams shared with the
//!   rest of the host.
//!
//! Ported from roc-native-windows `235419790947`, `host/crates/host-handles`.
//! `tests/model.rs` drives the core with the actions and invariants of its
//! `host_handles` model, and `tests/loom.rs` checks the
//! lock-free protocols under `--cfg loom`.

mod cell;
pub mod guard;
pub mod heap;
pub mod ledger;
pub mod memory;
pub mod reap;
pub mod slot;
mod sync;
pub mod table;
pub mod token;
