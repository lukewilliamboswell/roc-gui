//! What the program's code can ask of the host in a job.
//!
//! Each function runs for the job that has the thread and answers in the
//! numbers and bytes that the platform's Roc modules read.

use crate::blocking;
use crate::files::{Builder, FILES, FileData, Held, Part};
use crate::handles::{self, slot::Destroy, table::KindTable};
use crate::job::{self, Failure, Stopped};
use crate::lock;
use crate::requests::{Attempt, Facts};
use roc_gui_handles::token::Token;
use sha2::{Digest, Sha256};
use std::any::Any;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// A preparation asked for something that only a task may have.
pub const NOT_IN_A_TASK: u8 = 254;

/// The most bytes that a job may write to files.
const MOST_BUILT: u64 = 256 << 20;

/// The most random bytes in one draw.
const MOST_RANDOM: u64 = 65_536;

/// How much of a file is digested between two looks at the job.
const PIECE: u64 = 1 << 20;

/// What a job has asked for before it waits for it.
pub(crate) enum Asked {
    Read(Part),
    Digest {
        part: Part,
        /// The bytes to count before the first, and the total, for a job that
        /// says how far it is.
        report: Option<(u64, Option<u64>)>,
    },
    Append {
        part: Part,
        builder: Token,
    },
}

/// Do the host's part of a call of the running job. Answers `None` when no job
/// runs. The result must need no drop, because a job that is being stopped does
/// not return from here.
pub fn in_job<R>(f: impl FnOnce(&Call<'_>) -> Result<R, Stopped>) -> Option<R> {
    job::call(|job| {
        let work: &dyn Any = job.work();
        let attempt = work
            .downcast_ref::<Attempt>()
            .expect("the program's code runs only in attempts");
        let result = f(&Call { attempt });
        attempt.publish();
        result
    })
}

/// End the running job, because its code crashed with `message`. Returns when
/// no job runs.
pub fn crash(message: &str) {
    let failure = match message.split_once(':') {
        Some(("contract", _)) => Failure::Contract,
        Some(("resource_limit", _)) => Failure::ResourceLimit,
        Some(("internal", _)) => Failure::Internal,
        _ => Failure::Crash,
    };
    end(message, "crashed", failure);
}

/// End the running job, because an expectation in its code failed.
pub fn expect_failed(message: &str) {
    end(message, "failed an expectation", Failure::ExpectFailed);
}

fn end(message: &str, what: &str, failure: Failure) {
    if !job::is_running() {
        return;
    }
    job::call(|job| {
        let work: &dyn Any = job.work();
        if let Some(attempt) = work.downcast_ref::<Attempt>() {
            let task = &attempt.task;
            roc_gui_observe::notice(&format!("worker task {task:?} {what}: {message}"));
        }
        Ok(())
    });
    job::fail(failure);
}

/// The running job, inside of a call.
pub struct Call<'a> {
    pub(crate) attempt: &'a Attempt,
}

impl Call<'_> {
    /// Whether the job runs a preparation, which may wait only for its files.
    pub fn is_preparing(&self) -> bool {
        self.attempt.is_preparing.load(Ordering::Relaxed)
    }

    /// Open a handle for the job, or answer `None` when it has too many. That is
    /// also the answer to a job that is being stopped, which then ends with the
    /// call. The call must have looked up all that it names.
    pub fn open_handle<T: Destroy + 'static>(
        &self,
        table: &KindTable<T>,
        resource: T,
    ) -> Option<Token> {
        self.attempt.mint(table, resource).ok()?.ok()
    }

    /// Give up a handle that the job never got.
    pub fn close_handle(&self, token: Token) {
        handles::heap().retire_owned(token.slot_ref(), self.attempt.instance.owner);
    }

    /// Keep something for a later call of the same job, in place of what was
    /// kept before.
    pub fn put_aside(&self, thing: Box<dyn Any + Send>) {
        *lock(&self.attempt.aside) = Some(thing);
    }

    /// What [`Call::put_aside`] kept, if it is of this type.
    pub fn take_aside<T: 'static>(&self) -> Option<T> {
        let thing = lock(&self.attempt.aside).take()?;
        thing.downcast().ok().map(|thing| *thing)
    }

    /// Put an open file behind a fresh handle. False when it is none.
    pub fn place(&self, token: u64, file: Part) -> bool {
        let place = |held: &mut Held| {
            let is_fresh = matches!(held, Held::Nothing);
            if is_fresh {
                *held = Held::File(file);
            }
            is_fresh
        };
        FILES.with(Token(token), &self.owned(), place) == Ok(true)
    }

    // -- Time and chance --

    pub fn sleep(&self, ms: u64) -> Result<u8, Stopped> {
        if self.is_preparing() {
            return Ok(NOT_IN_A_TASK);
        }
        // It names nothing, and may take long.
        self.attempt.publish();
        job::sleep(Duration::from_millis(ms))?;
        Ok(0)
    }

    /// The time since 1970.
    pub fn clock_now(&self) -> Vec<u8> {
        self.clock(match self.attempt.central.facts {
            Facts::System => SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, millis),
            Facts::Fixed { now_ms, .. } => {
                now_ms.saturating_add(millis(self.attempt.central.started.elapsed()))
            }
        })
    }

    /// The time since the application started.
    pub fn clock_monotonic(&self) -> Vec<u8> {
        self.clock(millis(self.attempt.central.started.elapsed()))
    }

    fn clock(&self, ms: u64) -> Vec<u8> {
        if self.is_preparing() {
            return vec![NOT_IN_A_TASK];
        }
        done(&ms.to_le_bytes())
    }

    pub fn random(&self, count: u64) -> Vec<u8> {
        if self.is_preparing() {
            return vec![NOT_IN_A_TASK];
        }
        if count > MOST_RANDOM {
            return vec![108];
        }
        let mut answer = vec![0; 1 + count as usize];
        match self.attempt.central.facts {
            Facts::System => {
                getrandom::fill(&mut answer[1..]).expect("a running system has entropy");
            }
            Facts::Fixed { seed, .. } => {
                for block in answer[1..].chunks_mut(32) {
                    let draw = self.attempt.random.fetch_add(1, Ordering::Relaxed);
                    let mut hash = Sha256::new();
                    hash.update(seed);
                    hash.update(self.attempt.id.to_le_bytes());
                    hash.update(draw.to_le_bytes());
                    block.copy_from_slice(&hash.finalize()[..block.len()]);
                }
            }
        }
        answer
    }

    // -- News for the page --

    pub fn emit(&self, update: Vec<u8>) -> Result<u8, Stopped> {
        if self.is_preparing() {
            return Ok(NOT_IN_A_TASK);
        }
        let Some(updates) = &self.attempt.updates else {
            return Ok(144);
        };
        // As for a sleep.
        self.attempt.publish();
        Ok(match updates.emit(update)? {
            Ok(()) => 0,
            Err(crate::updates::TooLarge) => 145,
        })
    }

    pub fn report(&self, done: u64, total: Option<u64>) -> u8 {
        if self.is_preparing() {
            return NOT_IN_A_TASK;
        }
        if self.attempt.updates.is_some() {
            return 144;
        }
        if let Some(report) = &self.attempt.report {
            report.set(done, total);
        }
        0
    }

    // -- Files --

    pub fn owned(&self) -> impl Fn(roc_gui_handles::slot::Owner) -> bool {
        let own = self.attempt.instance.owner;
        move |owner| owner == own
    }

    pub fn part(&self, token: u64, start: u64, len: u64) -> Option<Part> {
        let part = |held: &mut Held| held.file()?.part(start, len);
        FILES.with(Token(token), &self.owned(), part).ok()?
    }

    fn ask(&self, asked: Option<Asked>) -> u8 {
        let found = asked.is_some();
        *lock(&self.attempt.asked) = asked;
        u8::from(!found)
    }

    pub fn ask_read(&self, token: u64, start: u64, len: u64) -> u8 {
        self.ask(self.part(token, start, len).map(Asked::Read))
    }

    /// `report` is what to add to each count, and the total if it is known.
    pub fn ask_digest(
        &self,
        token: u64,
        start: u64,
        len: u64,
        report: Option<(u64, Option<u64>)>,
    ) -> u8 {
        if report.is_some() && (self.is_preparing() || self.attempt.updates.is_some()) {
            return 144;
        }
        let part = self.part(token, start, len);
        self.ask(part.map(|part| Asked::Digest { part, report }))
    }

    pub fn ask_append(&self, builder: u64, file: u64, start: u64, len: u64) -> u8 {
        let status = self.with_builder(builder, |_| ()).err();
        if let Some(status) = status {
            return status;
        }
        let part = self.part(file, start, len);
        let builder = Token(builder);
        if self.ask(part.map(|part| Asked::Append { part, builder })) != 0 {
            // The answer has no number for this. The wait then says it.
            *lock(&self.attempt.asked) = None;
        }
        0
    }

    /// Wait for what was asked for. The error is one that ends the job.
    pub fn wait_read(&self) -> Result<Result<u8, Failure>, Stopped> {
        let asked = lock(&self.attempt.asked).take();
        let read = match asked {
            None => None,
            Some(Asked::Read(part)) => read(part)?,
            Some(Asked::Digest { part, report }) => self.digest(part, report)?,
            Some(Asked::Append { part, builder }) => {
                let len = part.len;
                if !self.has_room(len) {
                    return Ok(Err(Failure::ResourceLimit));
                }
                let Some(bytes) = read(part)? else {
                    return Ok(Err(Failure::Unavailable));
                };
                return Ok(match self.append(builder.0, &bytes) {
                    0 => Ok(0),
                    _ => Err(Failure::Contract),
                });
            }
        };
        let is_read = read.is_some();
        *lock(&self.attempt.read) = read.unwrap_or_default();
        Ok(Ok(u8::from(!is_read)))
    }

    fn digest(
        &self,
        part: Part,
        report: Option<(u64, Option<u64>)>,
    ) -> Result<Option<Vec<u8>>, Stopped> {
        let mut hash = Sha256::new();
        let mut read = 0;
        while read < part.len {
            let len = PIECE.min(part.len - read);
            let piece = part.part(part.start + read, len).expect("within the part");
            let next = blocking::run(move || {
                let bytes = piece.read().ok()?;
                hash.update(&bytes);
                Some(hash)
            })?;
            match next {
                Some(next) => hash = next,
                None => return Ok(None),
            }
            read += len;
            if let Some((before, total)) = report {
                self.report(before.saturating_add(read), total);
            }
        }
        Ok(Some(hash.finalize().to_vec()))
    }

    /// What the last wait gave.
    pub fn take_read(&self) -> Vec<u8> {
        std::mem::take(&mut lock(&self.attempt.read))
    }

    pub fn size(&self, token: u64) -> Option<u64> {
        let size = |held: &mut Held| held.file().map(|file| file.data.size);
        FILES.with(Token(token), &self.owned(), size).ok()?
    }

    pub fn mime(&self, token: u64) -> Vec<u8> {
        let mime = |held: &mut Held| held.file().map(|file| file.data.mime.clone());
        let mime = FILES.with(Token(token), &self.owned(), mime);
        mime.ok().flatten().unwrap_or_default().into_bytes()
    }

    /// A fresh handle, or `None` when the job has too many.
    pub fn mint(&self) -> Option<Token> {
        self.open_handle(&FILES, Held::Nothing)
    }

    /// Make a fresh handle a builder. False when it is none.
    pub fn open(&self, token: u64, name: Vec<u8>, mime: Vec<u8>) -> bool {
        let (Ok(name), Ok(mime)) = (String::from_utf8(name), String::from_utf8(mime)) else {
            return false;
        };
        let opener = self.attempt.id;
        let open = |held: &mut Held| {
            let is_fresh = matches!(held, Held::Nothing);
            if is_fresh {
                *held = Held::Builder(Builder {
                    name,
                    mime,
                    bytes: Vec::new(),
                    opener,
                });
            }
            is_fresh
        };
        FILES.with(Token(token), &self.owned(), open) == Ok(true)
    }

    fn with_builder<R>(&self, token: u64, f: impl FnOnce(&mut Builder) -> R) -> Result<R, u8> {
        let own = self.attempt.id;
        let result = FILES.with(Token(token), &self.owned(), |held| match held {
            Held::Builder(builder) if builder.opener == own => Ok(f(builder)),
            Held::Builder(_) => Err(3),
            _ => Err(2),
        });
        result.unwrap_or(Err(2))
    }

    fn has_room(&self, len: u64) -> bool {
        let built = self.attempt.built.load(Ordering::Relaxed);
        built.saturating_add(len) <= MOST_BUILT
    }

    pub fn append(&self, token: u64, bytes: &[u8]) -> u8 {
        let len = bytes.len() as u64;
        let has_room = self.has_room(len);
        let appended = self.with_builder(token, |builder| {
            if has_room {
                builder.bytes.extend_from_slice(bytes);
            }
        });
        match appended {
            Ok(()) if has_room => {
                self.attempt.built.fetch_add(len, Ordering::Relaxed);
                0
            }
            Ok(()) => 1,
            Err(status) => status,
        }
    }

    pub fn finish(&self, token: u64) -> u8 {
        let taken = self.with_builder(token, |builder| {
            let take = std::mem::take::<String>;
            FileData::in_memory(
                take(&mut builder.name),
                take(&mut builder.mime),
                std::mem::take(&mut builder.bytes),
            )
        });
        let data = match taken {
            Ok(data) => data,
            Err(status) => return status,
        };
        let finished = FILES.with(Token(token), &self.owned(), |held| {
            *held = Held::File(Part::whole(Arc::new(data)));
        });
        if finished.is_ok() { 0 } else { 2 }
    }
}

/// The bytes, or `None` when they can't be read.
fn read(part: Part) -> Result<Option<Vec<u8>>, Stopped> {
    if part.data.is_in_memory() {
        return Ok(part.read().ok());
    }
    blocking::run(move || part.read().ok())
}

fn millis(time: Duration) -> u64 {
    u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
}

/// An answer that says that it worked, and `value`.
pub fn done(value: &[u8]) -> Vec<u8> {
    let mut answer = Vec::with_capacity(1 + value.len());
    answer.push(0);
    answer.extend_from_slice(value);
    answer
}

/// An answer that names a limit or a place.
#[cfg(unix)]
pub(crate) fn numbered(tag: u8, number: u64) -> Vec<u8> {
    let mut answer = vec![tag];
    answer.extend_from_slice(&number.to_le_bytes());
    answer
}

/// An answer with the system's own number of a failure.
#[cfg(unix)]
pub(crate) fn coded(tag: u8, kind: u8, code: i32) -> Vec<u8> {
    let mut answer = vec![tag, kind];
    answer.extend_from_slice(&code.to_le_bytes());
    answer
}
