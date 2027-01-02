//! One command batch: tree commands applied in order, and the effects the
//! host performs after them.

use crate::Result;
use crate::reader::Reader;
use crate::tree::{Key, Tree};

/// The number of opcodes a batch can count, including the unused zero.
pub const OPCODES: usize = 39;

/// Each opcode's name in the protocol. Those without one are rejected.
pub const NAMES: [&str; OPCODES] = [
    "",
    "INST",
    "TEXT",
    "HATTR",
    "MOVE",
    "REMOVE",
    "CLEAR",
    "TEMPLATE",
    "ELEM",
    "ATTR",
    "TEXTNODE",
    "LISTEN",
    "SETTEXT",
    "",
    "CANCEL",
    "",
    "",
    "",
    "REF",
    "",
    "",
    "PROP",
    "HPROP",
    "RELEASE",
    "TRANSITION",
    "GUARD",
    "COMMENT",
    "",
    "STARTUP",
    "STARTUP_ACK",
    "STARTUP_COMPLETE",
    "OPPORTUNITY",
    "SERVICE_FX",
    "SERVICE_CMD",
    "SERVICE_WAIT",
    "SERVICE_SEND",
    "SERVICE_DROP",
    "NOTICE",
    "UNLISTEN",
];

/// What a service does for this kind of request or command, for a recording.
pub fn service(kind: u16) -> &'static str {
    match kind {
        1 => "http",
        2 | 102 | 103 => "storage",
        3 | 4 => "timer",
        8 => "worker job",
        12 => "http upload",
        13 => "file digest",
        16 => "media changes",
        17 | 104 | 105 => "session storage",
        19 => "copy text",
        22 => "environment",
        59 => "choose files",
        60 => "choose a folder",
        61 => "store a file",
        62 => "stored file",
        63 => "remove a file",
        64 => "copy a picture",
        65 => "save a file",
        66 => "file changes",
        184 => "worker stream",
        185 => "worker preparation",
        204 => "asset",
        205 => "remember a file",
        206 => "remembered file",
        207 => "forget a file",
        228 => "open a URL",
        229 => "open a file",
        230 => "show a file",
        232 | 233 => "quit",
        _ => "unnamed",
    }
}

/// A service request or command before the host gives it to a service.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    pub kind: u16,
    /// How often the caller wants progress, or 0 for never.
    pub progress_ms: u32,
    pub handles: Vec<u64>,
    pub body: Vec<u8>,
}

/// An edge of a scroll request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Keep,
    Start,
    End,
    At(u32),
}

/// What a `REF` command asks of its target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefOp {
    Focus,
    Blur,
    FocusSelect,
    ApplyValue,
    FocusWithoutScroll,
    /// Alignments are 0 start, 1 center, 2 end and 3 nearest.
    IntoView {
        block: u8,
        inline: u8,
        smooth: bool,
    },
    ScrollTo {
        top: Edge,
        left: Edge,
        smooth: bool,
    },
}

/// Work that a batch asks for once its tree commands are in place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    Request {
        id: u64,
        call: Call,
    },
    Command(Call),
    /// Hold a request until a slot is free.
    Wait {
        ticket: u64,
        call: Call,
    },
    Send {
        ticket: u64,
        id: u64,
    },
    Drop {
        ticket: u64,
    },
    Cancel {
        id: u64,
    },
    /// Whether closing the window asks the application first.
    Guard(bool),
    /// Something for one element: the one that the command named when it was
    /// read, even when a later command used its id again. It may be gone by
    /// the time that the effect is performed.
    Reference {
        op: RefOp,
        target: Option<Key>,
    },
    Notice(String),
    /// Run one deferred task of this generation, or cancel it.
    Opportunity {
        run: bool,
        generation: u64,
    },
}

/// Where a batch stands in the start of a program whose first page comes
/// from a catalogue.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stage {
    #[default]
    Ordinary,
    /// The first page, which waits for the host's acknowledgement.
    Cold,
    /// The answer to the acknowledgement. The program takes events from now.
    Complete,
}

/// What a batch did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Applied {
    pub bytes: usize,
    pub commands: u64,
    /// Commands by opcode.
    pub by_opcode: [u64; OPCODES],
    pub effects: Vec<Effect>,
    pub stage: Stage,
}

impl Default for Applied {
    fn default() -> Self {
        Self {
            bytes: 0,
            commands: 0,
            by_opcode: [0; OPCODES],
            effects: Vec::new(),
            stage: Stage::Ordinary,
        }
    }
}

/// Request ids and tickets are counted from 1 and stay exact in JavaScript.
fn request_id(reader: &mut Reader<'_>, what: &str) -> Result<u64> {
    match reader.u64()? {
        id @ 1..=0x1f_ffff_ffff_ffff => Ok(id),
        other => Err(format!("{what} {other} is out of range")),
    }
}

fn handles(reader: &mut Reader<'_>) -> Result<Vec<u64>> {
    let count = reader.u32()? as usize;
    if count > reader.rest().len() / 8 {
        return Err("truncated wire data".into());
    }
    (0..count).map(|_| reader.u64()).collect()
}

fn call(reader: &mut Reader<'_>, with_progress: bool) -> Result<Call> {
    let kind = reader.u16()?;
    if kind == 0 {
        return Err("a service has no kind 0".into());
    }
    let progress_ms = if with_progress { reader.u32()? } else { 0 };
    if (1..16).contains(&progress_ms) {
        return Err(format!("progress every {progress_ms} ms is too often"));
    }
    let handles = handles(reader)?;
    let len = reader.u32()? as usize;
    Ok(Call {
        kind,
        progress_ms,
        handles,
        body: reader.raw(len)?.to_vec(),
    })
}

fn flag(reader: &mut Reader<'_>, what: &str) -> Result<bool> {
    match reader.u8()? {
        0 => Ok(false),
        1 => Ok(true),
        other => Err(format!("{what} is {other}, not 0 or 1")),
    }
}

fn smooth(reader: &mut Reader<'_>) -> Result<bool> {
    match reader.u8()? {
        0 | 1 => Ok(false),
        2 => Ok(true),
        other => Err(format!("unknown scroll behavior {other}")),
    }
}

fn align(reader: &mut Reader<'_>) -> Result<u8> {
    match reader.u8()? {
        value @ 0..=3 => Ok(value),
        other => Err(format!("unknown scroll alignment {other}")),
    }
}

fn edge(reader: &mut Reader<'_>) -> Result<Edge> {
    match reader.u8()? {
        0 => Ok(Edge::Keep),
        1 => Ok(Edge::Start),
        2 => Ok(Edge::End),
        3 => Ok(Edge::At(reader.u32()?)),
        other => Err(format!("unknown scroll edge {other}")),
    }
}

/// Apply every command of `bytes`. An error stops at the failing command,
/// which itself changes nothing. The commands before it stay applied, so the
/// tree is then in no state that the program meant: the caller must stop
/// using it, as `Session` does.
pub fn apply(tree: &mut Tree, bytes: &[u8]) -> Result<Applied> {
    let mut out = Applied {
        bytes: bytes.len(),
        ..Applied::default()
    };
    if bytes.is_empty() {
        return Ok(out);
    }
    let mut reader = Reader::new(bytes);
    let marked = flag(&mut reader, "the batch flag")?;
    let mut transition = false;
    while !reader.done() {
        let opcode = reader.u8()?;
        let named = NAMES.get(opcode as usize).filter(|name| !name.is_empty());
        let Some(name) = named else {
            return Err(format!("unknown opcode {opcode}"));
        };
        let effect = command(tree, opcode, &mut reader, &mut out, marked)
            .map_err(|error| format!("{name}: {error}"))?;
        out.by_opcode[opcode as usize] += 1;
        out.commands += 1;
        out.effects.extend(effect);
        transition |= opcode == 24;
    }
    if marked && !transition {
        return Err("a marked batch ends without a transition".into());
    }
    if out.stage == Stage::Cold && out.by_opcode[29] == 0 {
        return Err("the first page ends without STARTUP_ACK".into());
    }
    Ok(out)
}

/// Apply one command, or answer the effect that it asks for.
fn command(
    tree: &mut Tree,
    opcode: u8,
    reader: &mut Reader<'_>,
    out: &mut Applied,
    marked: bool,
) -> Result<Option<Effect>> {
    if tree.command(opcode, reader)? {
        return Ok(None);
    }
    let last = |reader: &Reader<'_>| {
        if reader.done() {
            Ok(())
        } else {
            Err("a command follows it".to_owned())
        }
    };
    let effect = match opcode {
        14 => Effect::Cancel {
            id: request_id(reader, "request")?,
        },
        18 => {
            let op = reader.u8()?;
            let id = reader.u32()?;
            let target = tree.target(id);
            if target.is_none() {
                return Err(format!("unknown node {id}"));
            }
            let op = match op {
                1 => RefOp::Focus,
                2 => RefOp::Blur,
                3 => RefOp::FocusSelect,
                4 => RefOp::ApplyValue,
                5 => RefOp::FocusWithoutScroll,
                6 => RefOp::IntoView {
                    block: align(reader)?,
                    inline: align(reader)?,
                    smooth: smooth(reader)?,
                },
                7 => RefOp::ScrollTo {
                    top: edge(reader)?,
                    left: edge(reader)?,
                    smooth: smooth(reader)?,
                },
                other => return Err(format!("unknown reference command {other}")),
            };
            Effect::Reference { op, target }
        }
        24 => {
            if !marked {
                return Err("the batch is not marked as one".into());
            }
            for _ in 0..reader.u32()? {
                reader.string()?;
            }
            last(reader)?;
            return Ok(None);
        }
        25 => Effect::Guard(flag(reader, "the guard")?),
        28 => {
            if out.commands != 0 || marked {
                return Err("it does not begin an unmarked batch".into());
            }
            if flag(reader, "the startup mode")? {
                return Err("the program adopts a page that this host did not give it".into());
            }
            reader.u32()?; // Which page of the catalogue.
            out.stage = Stage::Cold;
            return Ok(None);
        }
        29 => {
            if out.stage != Stage::Cold {
                return Err("no STARTUP began the batch".into());
            }
            last(reader)?;
            return Ok(None);
        }
        30 => {
            if out.stage != Stage::Ordinary || marked {
                return Err("it does not end an unmarked batch of its own".into());
            }
            last(reader)?;
            out.stage = Stage::Complete;
            return Ok(None);
        }
        31 => {
            if out.stage == Stage::Cold {
                return Err("the first page is not acknowledged yet".into());
            }
            let run = flag(reader, "the opportunity action")?;
            let generation = reader.u64()?;
            if generation == 0 {
                return Err("generation 0 names no task".into());
            }
            Effect::Opportunity { run, generation }
        }
        32 => Effect::Request {
            id: request_id(reader, "request")?,
            call: call(reader, true)?,
        },
        33 => Effect::Command(call(reader, false)?),
        34 => Effect::Wait {
            ticket: request_id(reader, "ticket")?,
            call: call(reader, true)?,
        },
        35 => Effect::Send {
            ticket: request_id(reader, "ticket")?,
            id: request_id(reader, "request")?,
        },
        36 => Effect::Drop {
            ticket: request_id(reader, "ticket")?,
        },
        37 => Effect::Notice(reader.str()?),
        other => return Err(format!("unknown opcode {other}")),
    };
    Ok(Some(effect))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::Commands;

    fn batch(commands: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0];
        bytes.extend_from_slice(commands);
        bytes
    }

    #[test]
    fn effects_keep_their_order_and_opcodes_are_counted() {
        let mut bytes = Commands::new()
            .element(1, 0, 0, "row")
            .element(2, 1, 0, "input")
            .bytes()
            .to_vec();
        bytes.push(32);
        bytes.extend(9_u64.to_le_bytes());
        bytes.extend(7_u16.to_le_bytes());
        bytes.extend(250_u32.to_le_bytes());
        bytes.extend(1_u32.to_le_bytes());
        bytes.extend(77_u64.to_le_bytes());
        bytes.extend(2_u32.to_le_bytes());
        bytes.extend([5, 6]);
        bytes.extend([18, 1, 2, 0, 0, 0]);
        bytes.push(14);
        bytes.extend(9_u64.to_le_bytes());
        let mut tree = Tree::new();
        let applied = apply(&mut tree, &batch(&bytes)).unwrap();
        assert_eq!(applied.commands, 5);
        assert_eq!((applied.by_opcode[8], applied.by_opcode[32]), (2, 1));
        assert_eq!(
            applied.effects,
            [
                Effect::Request {
                    id: 9,
                    call: Call {
                        kind: 7,
                        progress_ms: 250,
                        handles: vec![77],
                        body: vec![5, 6]
                    }
                },
                Effect::Reference {
                    op: RefOp::Focus,
                    target: tree.key(2)
                },
                Effect::Cancel { id: 9 },
            ]
        );
    }

    #[test]
    fn unlisten_removes_exactly_one_listener() {
        let mut tree = Tree::new();
        let mut commands = Commands::new();
        commands
            .element(1, 0, 0, "button")
            .listen(1, 3, "click")
            .listen(1, 4, "hover");
        apply(&mut tree, &batch(commands.bytes())).unwrap();
        tree.take_changes();
        let mut commands = Commands::new();
        commands.unlisten(1, "hover");
        apply(&mut tree, &batch(commands.bytes())).unwrap();
        let key = tree.key(1).unwrap();
        assert!(tree.node(key).listens("click") && !tree.node(key).listens("hover"));
        assert_eq!(
            tree.take_changes().changed.into_iter().collect::<Vec<_>>(),
            [key]
        );
        apply(&mut tree, &batch(commands.bytes())).unwrap();
        assert!(tree.take_changes().changed.is_empty());
    }

    #[test]
    fn every_truncation_and_every_changed_byte_is_an_error_or_a_valid_batch() {
        let mut commands = Commands::new();
        commands
            .element(1, 0, 0, "row")
            .text(2, 1, 0, "hello")
            .attr(1, "gap", Some("8"))
            .listen(1, 0, "click")
            .move_before(2, 0)
            .unlisten(1, "click")
            .set_text(2, "bye")
            .remove(2);
        let bytes = batch(commands.bytes());
        for end in 0..bytes.len() {
            let mut tree = Tree::new();
            let _ = apply(&mut tree, &bytes[..end]);
            tree.check_invariants().unwrap();
        }
        for at in 0..bytes.len() {
            for value in [0, 1, 2, 7, 0x7f, 0xff, bytes[at] ^ 1] {
                let mut changed = bytes.clone();
                changed[at] = value;
                let mut tree = Tree::new();
                let _ = apply(&mut tree, &changed);
                tree.check_invariants().unwrap();
            }
        }
    }
}
