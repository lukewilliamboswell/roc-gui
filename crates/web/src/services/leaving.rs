//! The end of the application, and the question before it.

use roc_gui_wire::batch::Call;
use roc_gui_workers::service::Service;
use std::cell::Cell;
use wasm_bindgen::prelude::*;

/// Ask the application to end, and end it without the question.
pub const KINDS: [u16; 2] = [QUIT, QUIT_NOW];

const QUIT: u16 = 232;
const QUIT_NOW: u16 = 233;

pub struct Leaving {
    /// Has the browser ask, in its own words, before the page goes.
    ask: Closure<dyn Fn(web_sys::Event)>,
    asks: Cell<bool>,
}

impl Leaving {
    pub fn new() -> Self {
        Self {
            ask: Closure::new(|event: web_sys::Event| event.prevent_default()),
            asks: Cell::new(false),
        }
    }

    /// Whether the browser asks the person before the page goes.
    pub fn guard(&self, asks: bool) {
        self.asks.set(asks);
        self.listen(asks);
    }

    fn listen(&self, asks: bool) {
        let Some(window) = web_sys::window() else {
            return;
        };
        let ask = self.ask.as_ref().unchecked_ref();
        // Adding one twice is adding it once.
        let _ = if asks {
            window.add_event_listener_with_callback("beforeunload", ask)
        } else {
            window.remove_event_listener_with_callback("beforeunload", ask)
        };
    }
}

impl Service for Leaving {
    fn request(&self, _: u64, call: Call) -> Result<(), String> {
        Err(format!("kind {} is a command and not a request", call.kind))
    }

    fn command(&self, call: Call) -> Result<(), String> {
        let window = web_sys::window().ok_or("this module runs only in a page")?;
        if call.kind == QUIT_NOW {
            self.listen(false);
        }
        let closes = window.close().is_ok() && window.closed().unwrap_or(false);
        if !closes {
            self.listen(self.asks.get());
            crate::log(
                "the application asked to end, and the browser lets a page close only a window that a page opened",
            );
        }
        Ok(())
    }

    fn cancel(&self, _: u64) {}
}
