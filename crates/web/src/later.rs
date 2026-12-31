//! Doing something once the browser is done with what it does now.

use std::cell::Cell;
use std::rc::Rc;
use wasm_bindgen::prelude::*;

/// Milliseconds on a clock that nobody sets.
pub fn now() -> f64 {
    let clock = web_sys::window().and_then(|window| window.performance());
    clock.map_or_else(js_sys::Date::now, |clock| clock.now())
}

/// The longest time that a browser counts at once.
const LONGEST: f64 = i32::MAX as f64;

/// Something that happens in a while, unless this is dropped before.
pub struct Alarm(Rc<Cell<Option<i32>>>);

impl Drop for Alarm {
    fn drop(&mut self) {
        if let (Some(id), Some(window)) = (self.0.take(), web_sys::window()) {
            window.clear_timeout_with_handle(id);
        }
    }
}

/// Do something after so many milliseconds.
pub fn after(ms: f64, act: impl FnOnce() + 'static) -> Alarm {
    let id = Rc::new(Cell::new(None));
    set(&id, ms, act);
    Alarm(id)
}

fn set(id: &Rc<Cell<Option<i32>>>, ms: f64, act: impl FnOnce() + 'static) {
    let step = ms.clamp(0., LONGEST);
    // A strong count here would be a circle: the browser holds the closure
    // until it runs.
    let own = Rc::downgrade(id);
    let act = Closure::once_into_js(move || {
        let Some(id) = own.upgrade() else { return };
        id.set(None);
        if ms > LONGEST {
            set(&id, ms - LONGEST, act);
        } else {
            act();
        }
    });
    let window = web_sys::window().expect("this module runs only in a page");
    let set = window
        .set_timeout_with_callback_and_timeout_and_arguments_0(act.unchecked_ref(), step as i32);
    id.set(set.ok());
}

/// Do something that nothing calls off, as soon as the browser can.
pub fn soon(act: impl FnOnce() + 'static) {
    wasm_bindgen_futures::spawn_local(async move { act() });
}
