//! Draws the node tree with GPUI and turns what a person does into events.
//!
//! There is one view. A window, a headless run and a captured image all
//! render the same `Session` through `AppView`.

mod frame;
mod look;
mod part;
pub mod semantics;
pub mod steps;
mod view;
pub mod vocabulary;

pub use part::Drawn;
pub use view::{AppView, Host, WindowRequest};
