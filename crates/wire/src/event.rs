//! Event and answer payloads, as the frontends decode them.

use crate::Result;
use crate::reader::put_str;

/// What a listener declared that it wants (`LISTEN`'s kind byte).
pub mod kind {
    /// Tea's own: the handler wants no payload and ignores what it gets.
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

/// How a listener wants its event treated (`LISTEN`'s policy bits).
pub mod policy {
    pub const PREVENT: u32 = 1;
    pub const STOP: u32 = 2;
    /// The pressed element keeps the pointer until release.
    pub const CAPTURE: u32 = 4;
    /// Only the newest report counts, so older ones may be left out.
    pub const PACED: u32 = 8;
    /// The listener hears keys of the whole window.
    pub const DOCUMENT: u32 = 16;
    /// An element counts as seen one screen before it is.
    pub const AHEAD: u32 = 32;
    /// The program takes the text that it is sent as the attribute's value.
    pub const EDITED: u32 = 64;
    pub(super) const ALL: u32 = 127;
}

/// Refuse a listener that asks for what its event can't give.
pub fn check_listener(event: &str, kind: u8, policies: u32) -> Result<()> {
    use policy::*;
    let events: &[&str] = match kind {
        kind::TAP | kind::TEXT => &[],
        kind::FILES => &["change", "drop", "paste"],
        kind::POINTER => &["pointerdown", "pointermove", "pointerup", "pointercancel"],
        kind::KEY => &["keydown", "keyup"],
        kind::BOOL => &["change", "close", "toggle"],
        kind::SCROLL => &["scroll"],
        kind::SIZE => &["size"],
        kind::SEEN => &["seen"],
        kind::PASTE => &["paste"],
        kind::CLICK => &["click"],
        other => return Err(format!("unknown payload kind {other} for {event:?}")),
    };
    let fits = if events.is_empty() {
        !event.is_empty() && !matches!(event, "keydown" | "keyup")
    } else {
        events.contains(&event)
    };
    if !fits {
        return Err(format!("payload kind {kind} does not fit {event:?}"));
    }
    if policies & !ALL != 0 {
        return Err(format!("unknown policy bits {policies} for {event:?}"));
    }
    let layout = matches!(kind, kind::SCROLL | kind::SIZE | kind::SEEN);
    let allowed = match (kind, event) {
        (kind::TEXT, _) => PREVENT | STOP | EDITED,
        (kind::POINTER, "pointerdown") => PREVENT | STOP | CAPTURE,
        (kind::POINTER, "pointermove") => PREVENT | STOP | PACED,
        // A key's prevention belongs to its keymap.
        (kind::KEY, _) => STOP | DOCUMENT,
        (kind::SEEN, _) => PACED | AHEAD,
        _ if layout => PACED,
        _ => PREVENT | STOP,
    };
    if policies & !allowed != 0 {
        return Err(format!(
            "policy bits {} do not fit {event:?} with payload kind {kind}",
            policies & !allowed
        ));
    }
    if layout && policies & PACED == 0 {
        return Err(format!("a listener for {event:?} must be paced"));
    }
    Ok(())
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

/// One file or folder that a person gave, in the order of the handles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Given<'a> {
    File {
        size: u64,
        name: &'a str,
        mime: &'a str,
    },
    Folder {
        name: &'a str,
    },
}

/// The record beside the handles of `given`. `refused` counts what did not
/// arrive.
pub fn files(given: &[Given<'_>], refused: u32) -> Vec<u8> {
    let mut out = (given.len() as u32).to_le_bytes().to_vec();
    out.extend_from_slice(&refused.to_le_bytes());
    for one in given {
        match one {
            Given::File { size, name, mime } => {
                out.extend_from_slice(&size.to_le_bytes());
                put_str(&mut out, name);
                put_str(&mut out, mime);
            }
            Given::Folder { name } => put_str(&mut out, name),
        }
    }
    out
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

/// Whether nothing follows an answer.
pub fn is_last(answer: &[u8]) -> bool {
    answer.get(1) != Some(&0)
}

/// Which way a transfer's bytes go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Upload = 1,
    Download = 2,
}

/// How far a request's transfer has come. It is an answer that is not the
/// last one, to a request that asked for progress.
pub fn progress(direction: Direction, done: u64, total: Option<u64>) -> Vec<u8> {
    let mut body = vec![direction as u8];
    body.extend_from_slice(&done.to_le_bytes());
    body.push(u8::from(total.is_some()));
    body.extend_from_slice(&total.unwrap_or(0).to_le_bytes());
    answer(false, 26, 0, &body)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn text(bytes: &[u8]) -> Vec<u8> {
        let mut out = vec![bytes.len() as u8, 0, 0, 0];
        out.extend_from_slice(bytes);
        out
    }

    fn joined(parts: &[&[u8]]) -> Vec<u8> {
        parts.concat()
    }

    const NONE: Modifiers = Modifiers {
        ctrl: false,
        alt: false,
        shift: false,
        meta: false,
    };

    /// The bytes that `platform/TeaRuntime.roc` decodes in its own tests.
    #[test]
    fn payloads_are_the_bytes_that_the_roc_decoders_are_tested_with() {
        let held = Modifiers {
            ctrl: true,
            alt: true,
            ..NONE
        };
        assert_eq!(click(held), [3, 0]);
        let ctrl = Modifiers { ctrl: true, ..NONE };
        let press = KeyPress {
            key: "a",
            code: "KeyA",
            modifiers: ctrl,
            repeat: false,
            composing: false,
            heard: &Chord {
                key: "a".into(),
                modifiers: ctrl,
                primary: true,
            },
        };
        assert_eq!(
            key(&press),
            joined(&[&[1], &text(b"a"), &text(b"KeyA"), &[17], &text(b"a")])
        );
        assert_eq!(size(800, 600), [32, 3, 0, 0, 88, 2, 0, 0]);
        assert_eq!(files(&[], 2), [0, 0, 0, 0, 2, 0, 0, 0]);
        assert_eq!(
            progress(Direction::Download, 50, Some(100)),
            [
                32, 0, 26, 0, 0, 0, 0, 0, 18, 0, 0, 0, 2, 50, 0, 0, 0, 0, 0, 0, 0, 1, 100, 0, 0, 0,
                0, 0, 0, 0
            ]
        );
        // From the island test in `platform/StreamRemap.roc`.
        assert_eq!(
            answer(true, 5, 0, &1234_i64.to_le_bytes()),
            [
                32, 1, 5, 0, 0, 0, 0, 0, 8, 0, 0, 0, 210, 4, 0, 0, 0, 0, 0, 0
            ]
        );
        assert_eq!(startup_ack(), [254]);
        assert_eq!(opportunity(5), [255, 5, 0, 0, 0, 0, 0, 0, 0]);
    }

    /// The rest follow the payload table of the protocol by hand.
    #[test]
    fn payloads_follow_the_protocols_table() {
        assert_eq!(click(Modifiers { meta: true, ..NONE }), [8, 0]);
        let given = [
            Given::File {
                size: 3,
                name: "a.txt",
                mime: "",
            },
            Given::Folder { name: "b" },
        ];
        assert_eq!(
            files(&given, 1),
            joined(&[
                &[2, 0, 0, 0, 1, 0, 0, 0],
                &[3, 0, 0, 0, 0, 0, 0, 0],
                &text(b"a.txt"),
                &text(b""),
                &text(b"b")
            ])
        );
        assert_eq!(
            progress(Direction::Upload, 1, None)[12..],
            [1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
        );
    }

    #[test]
    fn a_listener_takes_only_the_events_and_policies_of_its_kind() {
        for (event, kind, policies) in [
            ("close", kind::TAP, 0),
            ("input", kind::TEXT, 64),
            ("submit", kind::TEXT, 3),
            ("drop", kind::FILES, 0),
            ("pointerdown", kind::POINTER, 4),
            ("pointermove", kind::POINTER, 8),
            ("pointercancel", kind::POINTER, 0),
            ("keydown", kind::KEY, 16),
            ("keyup", kind::KEY, 18),
            ("toggle", kind::BOOL, 0),
            ("scroll", kind::SCROLL, 8),
            ("size", kind::SIZE, 8),
            ("seen", kind::SEEN, 40),
            ("paste", kind::PASTE, 1),
            ("click", kind::CLICK, 3),
        ] {
            check_listener(event, kind, policies).unwrap();
        }
        for (event, kind, policies) in [
            ("click", 11, 0),
            ("", kind::TEXT, 0),
            ("keydown", kind::TEXT, 0),
            ("keyup", kind::TAP, 0),
            ("click", kind::POINTER, 0),
            ("change", kind::CLICK, 0),
            ("input", kind::TEXT, 128),
            ("click", kind::CLICK, 64),
            ("pointerup", kind::POINTER, 4),
            ("pointerdown", kind::POINTER, 8),
            ("keydown", kind::KEY, 1),
            ("click", kind::CLICK, 16),
            ("size", kind::SIZE, 0),
            ("size", kind::SIZE, 9),
            ("size", kind::SIZE, 40),
            ("scroll", kind::SCROLL, 10),
        ] {
            assert!(
                check_listener(event, kind, policies).is_err(),
                "{event} {kind} {policies}"
            );
        }
    }
}
