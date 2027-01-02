//! Notices from File System Events. Each folder that is watched is one stream,
//! and all of them report on one queue.

use super::Notice;
use crate::lock;
use core_foundation::array::{CFArray, CFArrayRef};
use core_foundation::base::TCFType;
use core_foundation::string::CFString;
use std::collections::HashMap;
use std::ffi::{CStr, OsStr, c_char, c_void};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

/// A file is heard through the folder that it is in.
pub(super) const WATCHES_FILES: bool = false;

type Raw = *mut c_void;

#[repr(C)]
struct Context {
    version: isize,
    info: *const c_void,
    retain: Option<extern "C" fn(*const c_void) -> *const c_void>,
    release: Option<extern "C" fn(*const c_void)>,
    describe: Option<extern "C" fn(*const c_void) -> *const c_void>,
}

type Callback =
    extern "C" fn(Raw, *const Told, usize, *const *const c_char, *const u32, *const u64);

#[link(name = "CoreServices", kind = "framework")]
unsafe extern "C" {
    fn FSEventStreamCreate(
        allocator: *const c_void,
        callback: Callback,
        context: *const Context,
        paths: CFArrayRef,
        since: u64,
        latency: f64,
        flags: u32,
    ) -> Raw;
    fn FSEventStreamSetDispatchQueue(stream: Raw, queue: Raw);
    fn FSEventStreamStart(stream: Raw) -> u8;
    fn FSEventStreamStop(stream: Raw);
    fn FSEventStreamInvalidate(stream: Raw);
    fn FSEventStreamRelease(stream: Raw);
}

unsafe extern "C" {
    fn dispatch_queue_create(label: *const c_char, attributes: *const c_void) -> Raw;
    fn dispatch_release(object: Raw);
}

const SINCE_NOW: u64 = u64::MAX;

// How a stream reports: at once, each file, and when the folder itself moves.
const NO_DEFER: u32 = 0x02;
const WATCH_ROOT: u32 = 0x04;
const FILE_EVENTS: u32 = 0x10;

// What happened: some notices were lost, the folder went, or a file changed.
const LOST: u32 = 0x01 | 0x02 | 0x04;
const ROOT_CHANGED: u32 = 0x20;
const CREATED: u32 = 0x100;
const REMOVED: u32 = 0x200;
const RENAMED: u32 = 0x800;
const MODIFIED: u32 = 0x1000;

#[derive(Default)]
struct Heard {
    notices: Vec<Notice>,
    is_woken: bool,
}

type Ear = Arc<(Mutex<Heard>, Condvar)>;

/// What a stream's reports are for.
struct Told {
    watch: i32,
    /// The folder with every link resolved, as the reports name it.
    folder: PathBuf,
    ear: Ear,
}

struct Streams {
    next: i32,
    open: HashMap<i32, Raw>,
}

pub(super) struct Notices {
    queue: Raw,
    streams: Mutex<Streams>,
    ear: Ear,
}

// SAFETY: the system's calls on a queue and on a stream may come from any
// thread, and the lock keeps two from ending one stream.
unsafe impl Send for Notices {}
// SAFETY: as above.
unsafe impl Sync for Notices {}

extern "C" fn drop_told(told: *const c_void) {
    // SAFETY: the stream had this box from `add`, and gives it up once.
    drop(unsafe { Box::from_raw(told.cast::<Told>().cast_mut()) });
}

extern "C" fn hear(
    _: Raw,
    told: *const Told,
    count: usize,
    paths: *const *const c_char,
    flags: *const u32,
    _: *const u64,
) {
    // SAFETY: the stream keeps it until `drop_told`.
    let told = unsafe { &*told };
    let mut notices = Vec::new();
    for at in 0..count {
        // SAFETY: both hold `count` entries for the time of this call, and each
        // path ends with a zero.
        let (flags, path) = unsafe { (*flags.add(at), CStr::from_ptr(*paths.add(at))) };
        let path = Path::new(OsStr::from_bytes(path.to_bytes()));
        if flags & LOST != 0 {
            notices.push(Notice {
                watch: None,
                name: None,
            });
        } else if flags & ROOT_CHANGED != 0 {
            notices.push(Notice {
                watch: Some(told.watch),
                name: None,
            });
        } else if flags & (CREATED | REMOVED | RENAMED | MODIFIED) != 0
            // What is deeper in the folder does not count.
            && path.parent() == Some(&told.folder)
        {
            notices.push(Notice {
                watch: Some(told.watch),
                name: path.file_name().map(OsStr::to_owned),
            });
        }
    }
    if !notices.is_empty() {
        lock(&told.ear.0).notices.append(&mut notices);
        told.ear.1.notify_all();
    }
}

fn end(stream: Raw) {
    // SAFETY: the stream was started, and nothing else has it any more.
    unsafe {
        FSEventStreamStop(stream);
        FSEventStreamInvalidate(stream);
        FSEventStreamRelease(stream);
    }
}

impl Notices {
    pub(super) fn new() -> io::Result<Self> {
        // SAFETY: the label ends with a zero, and no attributes make a queue
        // that does one thing at a time.
        let queue = unsafe { dispatch_queue_create(c"roc-gui-watch".as_ptr(), std::ptr::null()) };
        if queue.is_null() {
            return Err(io::ErrorKind::OutOfMemory.into());
        }
        Ok(Self {
            queue,
            streams: Mutex::new(Streams {
                next: 0,
                open: HashMap::new(),
            }),
            ear: Ear::default(),
        })
    }

    pub(super) fn add(&self, path: &Path) -> io::Result<i32> {
        let folder = std::fs::canonicalize(path)?;
        let text = folder.to_str().ok_or(io::ErrorKind::InvalidInput)?;
        let paths = CFArray::from_CFTypes(&[CFString::new(text)]);
        let mut streams = lock(&self.streams);
        streams.next += 1;
        let watch = streams.next;
        let told = Box::new(Told {
            watch,
            folder,
            ear: self.ear.clone(),
        });
        let context = Context {
            version: 0,
            info: Box::into_raw(told).cast_const().cast(),
            retain: None,
            release: Some(drop_told),
            describe: None,
        };
        // SAFETY: the context is copied, and its box is the stream's from here.
        let stream = unsafe {
            FSEventStreamCreate(
                std::ptr::null(),
                hear,
                &context,
                paths.as_concrete_TypeRef(),
                SINCE_NOW,
                0.0,
                NO_DEFER | WATCH_ROOT | FILE_EVENTS,
            )
        };
        if stream.is_null() {
            drop_told(context.info);
            return Err(io::ErrorKind::Other.into());
        }
        // SAFETY: the stream is new, and the queue is there until the drop.
        let has_started = unsafe {
            FSEventStreamSetDispatchQueue(stream, self.queue);
            FSEventStreamStart(stream) != 0
        };
        if !has_started {
            // SAFETY: a stream that never started is not stopped.
            unsafe {
                FSEventStreamInvalidate(stream);
                FSEventStreamRelease(stream);
            }
            return Err(io::ErrorKind::Other.into());
        }
        streams.open.insert(watch, stream);
        Ok(watch)
    }

    pub(super) fn remove(&self, watch: i32) {
        if let Some(stream) = lock(&self.streams).open.remove(&watch) {
            end(stream);
        }
    }

    pub(super) fn wake(&self) {
        lock(&self.ear.0).is_woken = true;
        self.ear.1.notify_all();
    }

    /// The notices so far, or those that come before `left` has passed.
    pub(super) fn wait(&self, left: Option<Duration>) -> io::Result<Vec<Notice>> {
        let (heard, signal) = &*self.ear;
        let is_idle = |heard: &mut Heard| heard.notices.is_empty() && !heard.is_woken;
        let heard = lock(heard);
        let mut heard = match left {
            None => signal.wait_while(heard, is_idle),
            Some(left) => signal
                .wait_timeout_while(heard, left, is_idle)
                .map(|(heard, _)| heard)
                .map_err(|error| PoisonError::new(error.into_inner().0)),
        }
        .unwrap_or_else(PoisonError::into_inner);
        heard.is_woken = false;
        Ok(std::mem::take(&mut heard.notices))
    }
}

impl Drop for Notices {
    fn drop(&mut self) {
        for (_, stream) in lock(&self.streams).open.drain() {
            end(stream);
        }
        // SAFETY: the queue is ours, and no stream reports on it any more.
        unsafe { dispatch_release(self.queue) };
    }
}
