//! A host without the `film` feature makes no films.

use crate::pace::Press;
use gpui::{Pixels, Point, Size};
use roc_gui_view::Held;
use roc_gui_wire::session::Session;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

pub enum Film {}

impl Film {
    pub fn begin(
        _: PathBuf,
        _: Rc<RefCell<Session>>,
        _: Held,
        _: Size<Pixels>,
    ) -> Result<Self, String> {
        Err("this host was built without the film feature; `blueprint run build -- --host-only --film` builds one with it".into())
    }

    pub fn see(&mut self, _: Rc<RefCell<Session>>, _: Held) -> Result<bool, String> {
        match *self {}
    }

    pub fn show(&mut self, _: u64) {
        match *self {}
    }

    pub fn glide(&mut self, _: Point<Pixels>) {
        match *self {}
    }

    pub fn follow(&mut self, _: Point<Pixels>) {
        match *self {}
    }

    pub fn press(&mut self, _: Press) {
        match *self {}
    }

    pub fn hide(&mut self) {
        match *self {}
    }

    pub fn read(&mut self) {
        match *self {}
    }

    pub fn end(self) -> Result<(), String> {
        match self {}
    }
}
