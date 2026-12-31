//! One worker job, in an instance of the module that runs nothing else.
//!
//! A job has a web worker of its own while it runs, so it may take as long as
//! it likes. A stop ends the web worker or drops the instance, and with it all
//! that the job had. So nothing here is cleaned up.
//!
//! The page's instance uses this file too, for the boxes of its handles.

use crate::abi::{list, take, tokens};
use crate::roc_platform_abi as glue;
use roc_gui_handles::token::{Kind, Token};
use roc_gui_wire::reader::{Reader, put_str};
use sha2::{Digest, Sha256};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ptr::NonNull;
use std::rc::Rc;

// What `web/job.mjs` does for a job.
#[link(wasm_import_module = "job")]
unsafe extern "C" {
    /// Answers 0 after the time, or 1 at once where the browser can't wait.
    safe fn job_wait(ms: f64) -> u32;
    /// Milliseconds since 1970.
    safe fn job_now() -> f64;
    /// Milliseconds since the application started.
    safe fn job_elapsed() -> f64;
    fn job_random(to: *mut u8, length: usize);
    /// As for `job_wait`. It waits while the page has too much to read.
    fn job_emit(update: *const u8, length: usize) -> u32;
    /// A total below zero is not known.
    safe fn job_report(done: f64, total: f64);
    /// Answers 0 when all bytes were read.
    fn job_read(file: u32, start: f64, to: *mut u8, length: usize) -> u32;
    /// Fetches a file that the application ships, by its path. Answers how
    /// long its media type, a zero byte and its bytes are together, -1 when
    /// there is no such file, or -2 when it could not be fetched.
    fn job_asset(path: *const u8, length: usize) -> f64;
    /// Writes what the last fetch brought.
    fn job_take_asset(to: *mut u8);
    fn job_say(text: *const u8, length: usize);
}

/// The kind of a file's handle.
const FILE: Kind = Kind(1);

/// A preparation asked for something that only a task may have.
const NOT_IN_A_TASK: u8 = 254;

const MOST_FILES: usize = 4096;
const MOST_BUILT: u64 = 256 << 20;
const MOST_RANDOM: u64 = 65_536;
const MOST_UPDATE: usize = 65_536;
const PIECE: u64 = 1 << 20;
const PAGE_BYTES: usize = 65_536;

/// Why a job has no result, as the page's code numbers it.
#[derive(Clone, Copy)]
pub enum Failure {
    Contract = 1,
    ResourceLimit = 2,
    OutOfMemory = 3,
    Crash = 4,
    ExpectFailed = 5,
    Unavailable = 6,
    Internal = 8,
}

#[derive(Clone)]
enum Source {
    /// The file with this number among those that the job was sent.
    Given(u32),
    Built(Rc<Vec<u8>>),
}

#[derive(Clone)]
struct File {
    source: Source,
    name: String,
    mime: String,
    /// Of the whole file.
    size: u64,
    start: u64,
    len: u64,
}

struct Builder {
    name: String,
    mime: String,
    bytes: Vec<u8>,
}

enum Held {
    /// A fresh handle.
    Nothing,
    Builder(Builder),
    File(File),
}

/// What a job has asked for before it waits for it.
enum Asked {
    Read(File),
    Digest {
        file: File,
        report: Option<(u64, Option<u64>)>,
    },
    Append {
        file: Option<File>,
        builder: u64,
    },
}

pub struct Job {
    is_stream: bool,
    is_preparing: bool,
    held: Vec<Held>,
    asked: Option<Asked>,
    read: Vec<u8>,
    /// The path of an asset that is asked for, and then what came.
    path: Vec<u8>,
    asset: Option<File>,
    built: u64,
}

thread_local! {
    static JOB: RefCell<Option<Job>> = const { RefCell::new(None) };
    static IS_JOB: Cell<bool> = const { Cell::new(false) };
    static FAILURE: Cell<u32> = const { Cell::new(0) };
    /// The bytes of memory that the job may bring this instance to.
    static LIMIT: Cell<usize> = const { Cell::new(usize::MAX) };
    /// The page's handles by the addresses of their boxes, and those that Roc
    /// has freed.
    static BOXES: RefCell<HashMap<usize, u64>> = RefCell::default();
    static FREED: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

// -- What Roc's code needs from the host while it runs --

fn memory() -> usize {
    core::arch::wasm32::memory_size(0) * PAGE_BYTES
}

/// A job has the memory of the whole instance, so this only watches the limit.
pub fn alloc(size: usize, _: usize) -> Option<NonNull<u8>> {
    if IS_JOB.get() {
        let limit = LIMIT.get();
        if size > limit || memory() > limit {
            fail(Failure::OutOfMemory);
        }
    }
    None
}

/// # Safety
/// Nothing is asked of the caller.
pub unsafe fn free(address: NonNull<u8>) -> bool {
    let token = BOXES.with_borrow_mut(|boxes| match boxes.is_empty() {
        true => None,
        false => boxes.remove(&address.addr().get()),
    });
    if let Some(token) = token {
        FREED.with_borrow_mut(|freed| freed.push(token));
    }
    false
}

/// # Safety
/// Nothing is asked of the caller.
pub unsafe fn realloc(_: NonNull<u8>, size: usize, alignment: usize) -> Option<NonNull<u8>> {
    alloc(size, alignment)
}

/// The tokens of the page's handles that Roc has let go of since the last
/// call.
pub fn freed() -> Vec<u64> {
    FREED.take()
}

/// A box is a reference count and then its value.
pub fn boxed(token: u64) -> *mut u64 {
    const WORD: usize = size_of::<usize>();
    // SAFETY: the room has eight bytes for the count and eight for the token.
    unsafe {
        let room = crate::abi::roc_alloc(2 * size_of::<u64>(), align_of::<u64>()).cast::<u64>();
        // The files of a job go with it.
        if !IS_JOB.get() {
            BOXES.with_borrow_mut(|boxes| boxes.insert(room.addr(), token));
        }
        room.cast::<u8>()
            .add(size_of::<u64>() - WORD)
            .cast::<usize>()
            .write(1);
        room.add(1).write(token);
        room.add(1)
    }
}

fn say(text: &str) {
    // SAFETY: the text lives for this call, which only reads it.
    unsafe { job_say(text.as_ptr(), text.len()) }
}

/// End the job. The web worker reads why after the trap.
pub fn fail(failure: Failure) -> ! {
    FAILURE.set(failure as u32);
    std::process::abort()
}

pub fn failure() -> u32 {
    FAILURE.get()
}

pub fn is_running() -> bool {
    IS_JOB.get()
}

/// This host has nothing behind a function that the job called.
pub fn unavailable(name: &str) -> ! {
    say(&format!("this host has no service for {name}"));
    fail(Failure::Unavailable)
}

/// End the running job, if one runs here.
pub fn crashed(reason: &[u8]) {
    if !IS_JOB.get() {
        return;
    }
    let reason = String::from_utf8_lossy(reason);
    say(&format!("the job crashed: {reason}"));
    fail(match reason.split_once(':') {
        Some(("contract", _)) => Failure::Contract,
        Some(("resource_limit", _)) => Failure::ResourceLimit,
        Some(("internal", _)) => Failure::Internal,
        _ => Failure::Crash,
    })
}

/// End the running job, if one runs here.
pub fn expect_failed(message: &[u8]) {
    if IS_JOB.get() {
        let message = String::from_utf8_lossy(message);
        say(&format!("the job failed an expectation: {message}"));
        fail(Failure::ExpectFailed)
    }
}

// -- The run --

fn token(index: usize) -> u64 {
    Token::new(FILE, index as u32, 1).0
}

/// What `crates/web/src/services/jobs.rs` says of a job:
/// `memory_mib:u32 stream:u8 files:u32 (size:u64 start:u64 len:u64 name:str
/// mime:str)*files prepares:u8 (files:u32 length:u32 payload)?prepares payload`.
/// The files of the preparation come first.
struct Order<'a> {
    memory_mib: u32,
    is_stream: bool,
    files: Vec<Held>,
    prepare: Option<(usize, &'a [u8])>,
    payload: &'a [u8],
}

impl<'a> Order<'a> {
    fn decode(bytes: &'a [u8]) -> Result<Self, String> {
        let mut reader = Reader::new(bytes);
        let memory_mib = reader.u32()?;
        let is_stream = reader.u8()? == 1;
        let mut files = Vec::new();
        for number in 0..reader.u32()? {
            files.push(Held::File(File {
                source: Source::Given(number),
                size: reader.u64()?,
                start: reader.u64()?,
                len: reader.u64()?,
                name: reader.str()?,
                mime: reader.str()?,
            }));
        }
        let mut prepare = None;
        if reader.u8()? == 1 {
            let (count, length) = (reader.u32()? as usize, reader.u32()? as usize);
            if count > files.len() {
                return Err("a preparation has more files than its job".into());
            }
            prepare = Some((count, reader.raw(length)?));
        }
        Ok(Self {
            memory_mib,
            is_stream,
            files,
            prepare,
            payload: reader.rest(),
        })
    }
}

/// Run a job, and answer `count:u32 file*count output`. A file is
/// `0 number:u32 start:u64 len:u64` for one that the job was sent, and
/// `1 name:str mime:str length:u64 bytes` for one that it made.
pub fn run(order: &[u8]) -> Vec<u8> {
    let Order {
        memory_mib,
        is_stream,
        files,
        prepare,
        payload,
    } = Order::decode(order).unwrap_or_else(|reason| {
        say(&reason);
        fail(Failure::Internal)
    });
    let all: Vec<u64> = (0..files.len()).map(token).collect();
    IS_JOB.set(true);
    if memory_mib > 0 {
        LIMIT.set(memory().saturating_add((memory_mib as usize).saturating_mul(1 << 20)));
    }
    JOB.set(Some(Job {
        is_stream,
        is_preparing: prepare.is_some(),
        held: files,
        asked: None,
        read: Vec::new(),
        path: Vec::new(),
        asset: None,
        built: 0,
    }));
    // SAFETY: the lists are fresh and move into Roc. The answers are ours.
    let output = unsafe {
        match prepare {
            None => take(glue::roc_engine_work(list(payload), tokens(&all))),
            Some((count, first)) => {
                let made = glue::roc_engine_prepare(list(first), tokens(&all[..count]));
                with(|job| job.is_preparing = false);
                let answered =
                    glue::roc_engine_ask(made.held, list(payload), tokens(&all[count..]));
                take(answered.out)
            }
        }
    };
    IS_JOB.set(false);
    result(&output).unwrap_or_else(|failure| fail(failure))
}

fn result(output: &[u8]) -> Result<Vec<u8>, Failure> {
    let mut reader = Reader::new(output);
    let broken = |_| Failure::Internal;
    let count = reader.u32().map_err(broken)?;
    let mut out = count.to_le_bytes().to_vec();
    for _ in 0..count {
        let token = reader.u64().map_err(broken)?;
        let file = with(|job| match job.at(token) {
            Some(Held::File(file)) => Some(file.clone()),
            _ => None,
        });
        let Some(file) = file else {
            say("the job answered with a file that it has not finished");
            return Err(Failure::Contract);
        };
        match file.source {
            Source::Given(number) => {
                out.push(0);
                out.extend(number.to_le_bytes());
                out.extend(file.start.to_le_bytes());
                out.extend(file.len.to_le_bytes());
            }
            Source::Built(bytes) => {
                out.push(1);
                put_str(&mut out, &file.name);
                put_str(&mut out, &file.mime);
                out.extend((bytes.len() as u64).to_le_bytes());
                out.extend_from_slice(&bytes);
            }
        }
    }
    out.extend_from_slice(reader.rest());
    Ok(out)
}

// -- What the program's code can ask of the host --

pub fn with<R>(f: impl FnOnce(&mut Job) -> R) -> R {
    JOB.with_borrow_mut(|job| f(job.as_mut().expect("a job runs")))
}

fn is_preparing() -> bool {
    with(|job| job.is_preparing)
}

/// An answer that says that it worked, and `value`.
fn done(value: &[u8]) -> Vec<u8> {
    [&[0], value].concat()
}

pub fn sleep(ms: u64) -> u8 {
    if is_preparing() {
        return NOT_IN_A_TASK;
    }
    if job_wait(ms as f64) != 0 {
        unavailable("a wait in a job");
    }
    0
}

fn time(ms: f64) -> Vec<u8> {
    if is_preparing() {
        return vec![NOT_IN_A_TASK];
    }
    done(&(ms as u64).to_le_bytes())
}

pub fn clock_now() -> Vec<u8> {
    time(job_now())
}

pub fn clock_monotonic() -> Vec<u8> {
    time(job_elapsed())
}

pub fn random(count: u64) -> Vec<u8> {
    if is_preparing() {
        return vec![NOT_IN_A_TASK];
    }
    if count > MOST_RANDOM {
        return vec![108];
    }
    let mut answer = vec![0; 1 + count as usize];
    // SAFETY: the bytes after the first are ours to fill.
    unsafe { job_random(answer[1..].as_mut_ptr(), count as usize) };
    answer
}

pub fn emit(update: &[u8]) -> u8 {
    match with(|job| (job.is_preparing, job.is_stream)) {
        (true, _) => return NOT_IN_A_TASK,
        (_, false) => return 144,
        _ => {}
    }
    if update.len() > MOST_UPDATE {
        return 145;
    }
    // SAFETY: the update lives for this call, which only reads it.
    if unsafe { job_emit(update.as_ptr(), update.len()) } != 0 {
        unavailable("a wait for the page");
    }
    0
}

pub fn report(done: u64, total: Option<u64>) -> u8 {
    match with(|job| (job.is_preparing, job.is_stream)) {
        (true, _) => NOT_IN_A_TASK,
        (_, true) => 144,
        _ => {
            job_report(done as f64, total.map_or(-1., |total| total as f64));
            0
        }
    }
}

impl Job {
    fn at(&mut self, token: u64) -> Option<&mut Held> {
        let token = Token(token);
        let is_file = token.kind() == FILE;
        self.held
            .get_mut(token.index() as usize)
            .filter(|_| is_file)
    }

    fn file(&mut self, token: u64) -> Option<&mut File> {
        match self.at(token)? {
            Held::File(file) => Some(file),
            _ => None,
        }
    }

    fn part(&mut self, token: u64, start: u64, len: u64) -> Option<File> {
        let file = self.file(token)?;
        let end = start.checked_add(len)?;
        (start >= file.start && end <= file.start + file.len).then(|| File {
            start,
            len,
            ..file.clone()
        })
    }

    fn builder(&mut self, token: u64) -> Result<&mut Builder, u8> {
        match self.at(token) {
            Some(Held::Builder(builder)) => Ok(builder),
            _ => Err(2),
        }
    }

    pub fn ask_read(&mut self, token: u64, start: u64, len: u64) -> u8 {
        self.asked = self.part(token, start, len).map(Asked::Read);
        u8::from(self.asked.is_none())
    }

    /// `report` is what to add to each count, and the total if it is known.
    pub fn ask_digest(
        &mut self,
        token: u64,
        start: u64,
        len: u64,
        report: Option<(u64, Option<u64>)>,
    ) -> u8 {
        if report.is_some() && (self.is_preparing || self.is_stream) {
            return 144;
        }
        let file = self.part(token, start, len);
        self.asked = file.map(|file| Asked::Digest { file, report });
        u8::from(self.asked.is_none())
    }

    pub fn ask_append(&mut self, builder: u64, token: u64, start: u64, len: u64) -> u8 {
        if let Err(status) = self.builder(builder) {
            return status;
        }
        // The answer has no number for a missing part. The wait then says it.
        let file = self.part(token, start, len);
        self.asked = Some(Asked::Append { file, builder });
        0
    }

    pub fn ask_asset(&mut self, path: Vec<u8>) -> u8 {
        self.path = path;
        0
    }

    /// Put the asset behind a fresh handle. Answers 3 when it could not be
    /// fetched.
    pub fn take_asset(&mut self, token: u64) -> u8 {
        let Some(asset) = self.asset.take() else {
            return 3;
        };
        match self.at(token) {
            Some(held @ Held::Nothing) => *held = Held::File(asset),
            _ => fail(Failure::Internal),
        }
        0
    }

    pub fn take_read(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.read)
    }

    pub fn size(&mut self, token: u64) -> u64 {
        match self.file(token) {
            Some(file) => file.size,
            None => fail(Failure::Internal),
        }
    }

    pub fn mime(&mut self, token: u64) -> Vec<u8> {
        let mime = self.file(token).map(|file| file.mime.clone());
        mime.unwrap_or_default().into_bytes()
    }

    /// A fresh handle.
    pub fn mint(&mut self) -> u64 {
        if self.held.len() >= MOST_FILES {
            fail(Failure::ResourceLimit);
        }
        self.held.push(Held::Nothing);
        token(self.held.len() - 1)
    }

    /// Make a fresh handle a builder. False when it is none.
    pub fn open(&mut self, token: u64, name: Vec<u8>, mime: Vec<u8>) -> bool {
        let (Ok(name), Ok(mime)) = (String::from_utf8(name), String::from_utf8(mime)) else {
            return false;
        };
        match self.at(token) {
            Some(held @ Held::Nothing) => {
                *held = Held::Builder(Builder {
                    name,
                    mime,
                    bytes: Vec::new(),
                });
                true
            }
            _ => false,
        }
    }

    pub fn append(&mut self, token: u64, bytes: &[u8]) -> u8 {
        let built = self.built.saturating_add(bytes.len() as u64);
        let builder = match self.builder(token) {
            Ok(builder) => builder,
            Err(status) => return status,
        };
        if built > MOST_BUILT {
            return 1;
        }
        builder.bytes.extend_from_slice(bytes);
        self.built = built;
        0
    }

    pub fn finish(&mut self, token: u64) -> u8 {
        let builder = match self.builder(token) {
            Ok(builder) => builder,
            Err(status) => return status,
        };
        let len = builder.bytes.len() as u64;
        let file = File {
            name: std::mem::take(&mut builder.name),
            mime: std::mem::take(&mut builder.mime),
            source: Source::Built(Rc::new(std::mem::take(&mut builder.bytes))),
            size: len,
            start: 0,
            len,
        };
        *self.at(token).expect("just seen") = Held::File(file);
        0
    }
}

/// The bytes, or `None` when they can't be read.
fn read(file: &File) -> Option<Vec<u8>> {
    let len = usize::try_from(file.len).ok()?;
    match &file.source {
        Source::Built(bytes) => {
            let start = file.start as usize;
            Some(bytes[start..start + len].to_vec())
        }
        &Source::Given(number) => {
            let mut bytes = Vec::new();
            bytes.try_reserve_exact(len).ok()?;
            bytes.resize(len, 0);
            // SAFETY: the bytes are ours to fill.
            let read = unsafe { job_read(number, file.start as f64, bytes.as_mut_ptr(), len) };
            (read == 0).then_some(bytes)
        }
    }
}

fn digest(file: &File, before: Option<(u64, Option<u64>)>) -> Option<Vec<u8>> {
    let mut hash = Sha256::new();
    let mut at = 0;
    while at < file.len {
        let len = PIECE.min(file.len - at);
        hash.update(read(&File {
            start: file.start + at,
            len,
            ..file.clone()
        })?);
        at += len;
        if let Some((before, total)) = before {
            report(before.saturating_add(at), total);
        }
    }
    Some(hash.finalize().to_vec())
}

/// Fetch the asset that was asked for. A path that leads to none is a mistake
/// in the application.
pub fn wait_asset() -> u8 {
    if is_preparing() {
        return NOT_IN_A_TASK;
    }
    let path = with(|job| std::mem::take(&mut job.path));
    // SAFETY: the path lives for this call, which only reads it.
    let length = unsafe { job_asset(path.as_ptr(), path.len()) };
    let path = String::from_utf8_lossy(&path);
    if length == -1. {
        say(&format!("the asset {path:?} does not exist"));
        fail(Failure::Contract);
    }
    if length < 0. {
        return 0;
    }
    let mut bytes = vec![0; length as usize];
    // SAFETY: the bytes are ours to fill, and as many as were announced.
    unsafe { job_take_asset(bytes.as_mut_ptr()) };
    let end = bytes.iter().position(|&byte| byte == 0).unwrap_or_default();
    let mime = String::from_utf8_lossy(&bytes[..end]).into_owned();
    bytes.drain(..=end);
    let len = bytes.len() as u64;
    let asset = File {
        name: path.rsplit('/').next().unwrap_or_default().to_owned(),
        mime,
        source: Source::Built(Rc::new(bytes)),
        size: len,
        start: 0,
        len,
    };
    with(|job| job.asset = Some(asset));
    0
}

/// Do what was asked for.
pub fn wait_read() -> u8 {
    let bytes = match with(|job| job.asked.take()) {
        None => None,
        Some(Asked::Read(file)) => read(&file),
        Some(Asked::Digest { file, report }) => digest(&file, report),
        Some(Asked::Append { file, builder }) => {
            let bytes = file.as_ref().and_then(read);
            let bytes = bytes.unwrap_or_else(|| fail(Failure::Unavailable));
            return match with(|job| job.append(builder, &bytes)) {
                0 => 0,
                1 => fail(Failure::ResourceLimit),
                _ => fail(Failure::Contract),
            };
        }
    };
    let is_read = bytes.is_some();
    with(|job| job.read = bytes.unwrap_or_default());
    u8::from(!is_read)
}
