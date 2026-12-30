//! Event and answer payloads, as the frontends decode them.

use crate::reader::put_str;

/// What a listener declared that it wants (`LISTEN`'s kind byte).
pub mod kind {
    pub const TAP: u8 = 0;
    pub const TEXT: u8 = 1;
    pub const FILES: u8 = 2;
    pub const POINTER: u8 = 3;
    pub const KEY: u8 = 4;
    pub const BOOL: u8 = 5;
    pub const SCROLL: u8 = 6;
    pub const SIZE: u8 = 7;
    pub const SEEN: u8 = 8;
    pub const PASTE: u8 = 9;
    pub const CLICK: u8 = 10;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub meta: bool,
}

impl Modifiers {
    fn bits(self) -> u8 {
        u8::from(self.ctrl)
            | u8::from(self.alt) << 1
            | u8::from(self.shift) << 2
            | u8::from(self.meta) << 3
    }
}

/// A click on something that is not a link.
pub fn click(modifiers: Modifiers) -> Vec<u8> {
    vec![modifiers.bits(), 0]
}

pub fn size(width: u32, height: u32) -> Vec<u8> {
    [width.to_le_bytes(), height.to_le_bytes()].concat()
}

/// A chord as a keymap declares it. `primary` is Command on macOS and
/// Control elsewhere.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chord {
    pub key: String,
    pub modifiers: Modifiers,
    pub primary: bool,
}

pub struct KeyPress<'a> {
    pub key: &'a str,
    pub code: &'a str,
    pub modifiers: Modifiers,
    pub repeat: bool,
    pub composing: bool,
    pub heard: &'a Chord,
}

pub fn key(press: &KeyPress<'_>) -> Vec<u8> {
    let mut out =
        vec![press.modifiers.bits() | u8::from(press.repeat) << 4 | u8::from(press.composing) << 5];
    put_str(&mut out, press.key);
    put_str(&mut out, press.code);
    out.push(press.heard.modifiers.bits() | u8::from(press.heard.primary) << 4);
    put_str(&mut out, &press.heard.key);
    out
}

/// The answer to a service request. `last` closes its route.
pub fn answer(last: bool, tag: u16, handles: u32, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + body.len());
    out.push(32);
    out.push(u8::from(last));
    out.extend_from_slice(&tag.to_le_bytes());
    out.extend_from_slice(&handles.to_le_bytes());
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(body);
    out
}

/// The private node of the startup acknowledgement and deferred tasks.
pub const PRIVATE_NODE: u32 = u32::MAX;

/// Acknowledge the cold batch.
pub fn startup_ack() -> Vec<u8> {
    vec![254]
}

/// Deliver one deferred task.
pub fn opportunity(generation: u64) -> Vec<u8> {
    let mut out = vec![255];
    out.extend_from_slice(&generation.to_le_bytes());
    out
}
