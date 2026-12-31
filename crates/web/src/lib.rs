//! The host as a browser page runs it. GPUI draws on a canvas in this module,
//! and the application is a second module that JavaScript loads and hands to
//! [`start`].

#![cfg(target_family = "wasm")]

mod app;
mod mirror;
mod run;
