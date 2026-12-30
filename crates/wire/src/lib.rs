//! Protocol 28 plus `UNLISTEN`: the bytes that cross between Roc and the
//! host, and the one node tree they describe.
//!
//! This crate knows nothing about GPUI, windows or services. Every decoder
//! returns an error for malformed input and leaves the tree as it was.

pub mod batch;
pub mod boot;
#[cfg(any(test, feature = "build"))]
pub mod build;
pub mod event;
pub mod keymap;
pub mod reader;
pub mod session;
pub mod tree;

/// The protocol version that the engine and the Tea runtime declare.
pub const VERSION: u32 = 28;

/// Why wire data was refused, as one sentence for a developer.
pub type Result<T> = std::result::Result<T, String>;
