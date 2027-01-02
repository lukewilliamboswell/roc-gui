//! Draws the node tree with GPUI and turns what a person does into events.
//!
//! There is one view. A window, a headless run and a captured image all
//! render the same `Session` through `AppView`.

pub mod assist;
mod canvas;
mod controls;
mod editor;
mod files;
mod frame;
mod list;
mod look;
pub mod observe;
mod overlay;
mod part;
pub mod prompt;
mod scroll;
pub mod semantics;
pub mod steps;
mod view;
pub mod vocabulary;

pub use files::{Files, Given, copied_files};
pub use part::Held;
pub use view::{AppView, Host, Typing, WindowRequest};
