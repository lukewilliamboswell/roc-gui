//! The host as a browser page runs it. GPUI draws on a canvas in this module,
//! and the application is a second module that JavaScript loads and hands to
//! [`start`].

#![cfg(target_family = "wasm")]

mod app;
mod drops;
mod edges;
mod later;
mod mirror;
mod run;
mod services;

/// Tell a developer something, in the browser's console.
fn log(text: &str) {
    web_sys::console::error_1(&format!("roc-gui: {text}").into());
}
