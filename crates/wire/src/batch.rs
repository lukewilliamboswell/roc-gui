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
    /// The target is `None` when the command names a node that is gone.
    Reference {
        op: RefOp,
        target: Option<Key>,
    },
    Notice(String),
    StartupAck,
    /// Run one deferred task of this generation, or cancel it.
    Opportunity {
        run: bool,
        generation: u64,
    },
}

/// What a batch did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Applied {
    pub bytes: usize,
    pub commands: u64,
    /// Commands by opcode.
    pub by_opcode: [u64; OPCODES],
    pub effects: Vec<Effect>,
}

impl Default for Applied {
    fn default() -> Self {
        Self {
            bytes: 0,
            commands: 0,
            by_opcode: [0; OPCODES],
            effects: Vec::new(),
        }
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
    let progress_ms = if with_progress { reader.u32()? } else { 0 };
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

/// Apply every command of `bytes`. An error stops at the failing command:
/// the caller must treat the application as faulted.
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
        if transition {
            return Err("a command follows the transition mark".into());
        }
        let opcode = reader.u8()?;
        let slot = out
            .by_opcode
            .get_mut(opcode as usize)
            .ok_or_else(|| format!("unknown opcode {opcode}"))?;
        *slot += 1;
        out.commands += 1;
        if tree
            .command(opcode, &mut reader)
            .map_err(|error| format!("opcode {opcode}: {error}"))?
        {
            continue;
        }
        let effect = match opcode {
            14 => Effect::Cancel { id: reader.u64()? },
            18 => {
                let op = reader.u8()?;
                let target = tree.target(reader.u32()?);
                let op = match op {
                    1 => RefOp::Focus,
                    2 => RefOp::Blur,
                    3 => RefOp::FocusSelect,
                    4 => RefOp::ApplyValue,
                    5 => RefOp::FocusWithoutScroll,
                    6 => RefOp::IntoView {
                        block: align(&mut reader)?,
                        inline: align(&mut reader)?,
                        smooth: smooth(&mut reader)?,
                    },
                    7 => RefOp::ScrollTo {
                        top: edge(&mut reader)?,
                        left: edge(&mut reader)?,
                        smooth: smooth(&mut reader)?,
                    },
                    other => return Err(format!("unknown reference command {other}")),
                };
                Effect::Reference { op, target }
            }
            24 => {
                for _ in 0..reader.u32()? {
                    reader.string()?;
                }
                transition = true;
                continue;
            }
            25 => Effect::Guard(flag(&mut reader, "the guard")?),
            28 => {
                flag(&mut reader, "the startup mode")?;
                reader.u32()?;
                continue;
            }
            29 => Effect::StartupAck,
            30 => continue,
            31 => Effect::Opportunity {
                run: flag(&mut reader, "the opportunity action")?,
                generation: reader.u64()?,
            },
            32 => Effect::Request {
                id: reader.u64()?,
                call: call(&mut reader, true)?,
            },
            33 => Effect::Command(call(&mut reader, false)?),
            34 => Effect::Wait {
                ticket: reader.u64()?,
                call: call(&mut reader, true)?,
            },
            35 => Effect::Send {
                ticket: reader.u64()?,
                id: reader.u64()?,
            },
            36 => Effect::Drop {
                ticket: reader.u64()?,
            },
            37 => Effect::Notice(reader.str()?),
            other => return Err(format!("unknown opcode {other}")),
        };
        out.effects.push(effect);
    }
    if marked != transition {
        return Err("the batch flag and the transition mark disagree".into());
    }
    Ok(out)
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
