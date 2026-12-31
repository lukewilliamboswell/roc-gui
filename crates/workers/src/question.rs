//! The requests for jobs as they are on the wire, and the numbers of their
//! answers.

use crate::files::KIND;
use roc_gui_handles::token::Token;
use roc_gui_wire::reader::Reader;

pub const TASK: u16 = 8;
pub const STREAM: u16 = 184;
pub const KEEP: u16 = 185;

/// The requests that the worker service answers.
pub const KINDS: [u16; 3] = [TASK, STREAM, KEEP];

pub const RESULT: u16 = 10;
pub const FAULT: u16 = 11;
pub const TIMEOUT: u16 = 7;
pub const REFUSED: u16 = 12;
pub const KEPT: u16 = 193;
pub const NOT_KEPT: u16 = 194;
pub const UNSENT: u16 = 195;

/// Why a job has no result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The program broke a rule of the platform.
    Contract,
    ResourceLimit,
    OutOfMemory,
    Crash,
    ExpectFailed,
    Unavailable,
    /// The system gave the job no stack.
    Executor,
    /// The platform broke a rule of its own.
    Internal,
    /// A handle that the job was sent is closed or not the page's.
    HandleUnavailable,
    ExclusiveInPreparation,
    TooManyHandles,
}

/// How the page's code numbers the reasons for having no result.
pub fn class(failure: Failure) -> u8 {
    match failure {
        Failure::Contract => 1,
        Failure::ResourceLimit => 2,
        Failure::OutOfMemory => 3,
        Failure::Crash => 4,
        Failure::ExpectFailed => 5,
        Failure::Unavailable => 6,
        Failure::Executor => 7,
        Failure::Internal => 8,
        Failure::HandleUnavailable => 24,
        Failure::ExclusiveInPreparation => 25,
        Failure::TooManyHandles => 26,
    }
}

/// What a request says about one of its handles.
#[derive(Clone, Copy, Debug)]
pub enum Record {
    Part { start: u64, len: u64 },
    Whole,
}

/// `count:u32 record*count`, for the last `count` of `tokens`.
pub fn records(reader: &mut Reader<'_>, tokens: &[u64]) -> Result<Vec<Record>, String> {
    let count = reader.u32()? as usize;
    let first = tokens
        .len()
        .checked_sub(count)
        .ok_or("a request has more records than handles")?;
    let record = |&token: &u64| {
        Ok(if Token(token).kind() == KIND {
            Record::Part {
                start: reader.u64()?,
                len: reader.u64()?,
            }
        } else {
            Record::Whole
        })
    };
    tokens[first..].iter().map(record).collect()
}

/// A request for a job, as it is on the wire.
pub struct Question<'a> {
    pub task: &'a str,
    pub input: &'a [u8],
    pub records: Vec<Record>,
    pub timeout_ms: u32,
    pub memory_mib: u32,
    pub finish_on_quit: bool,
    pub finish_on_cancel: bool,
    pub preparation: Preparation<'a>,
}

pub enum Preparation<'a> {
    None,
    /// The state is made of the first `input` bytes and `handles` handles.
    With {
        name: &'a str,
        input: usize,
        handles: usize,
    },
    /// The state is made of the kept input that the first handle names.
    Kept {
        name: &'a str,
    },
    /// The request could not be sent, for this reason.
    Unsent(u8),
}

impl<'a> Question<'a> {
    /// The error is a sentence about a request that the platform should not have
    /// made.
    pub fn decode(mut reader: Reader<'a>, tokens: &[u64]) -> Result<Self, String> {
        let finishes = |byte| match byte {
            1 => Ok(false),
            2 => Ok(true),
            byte => Err(format!("unknown rule {byte} for the end of a job")),
        };
        let task = reader.string()?;
        let length = reader.u32()? as usize;
        let question = Self {
            task,
            input: reader.raw(length)?,
            records: records(&mut reader, tokens)?,
            timeout_ms: reader.u32()?,
            memory_mib: reader.u32()?,
            finish_on_quit: finishes(reader.u8()?)?,
            finish_on_cancel: finishes(reader.u8()?)?,
            preparation: match reader.u8()? {
                0 => Preparation::None,
                1 => Preparation::With {
                    name: reader.string()?,
                    input: reader.u32()? as usize,
                    handles: reader.u32()? as usize,
                },
                2 => Preparation::Kept {
                    name: reader.string()?,
                },
                3 => Preparation::Unsent(reader.u8()?),
                form => return Err(format!("unknown form {form} of a preparation")),
            },
        };
        let is_kept = matches!(question.preparation, Preparation::Kept { .. });
        if question.records.len() + usize::from(is_kept) != tokens.len() {
            return Err("a request has more handles than records".into());
        }
        if !reader.done() {
            return Err("a worker request has bytes after its end".into());
        }
        Ok(question)
    }
}
