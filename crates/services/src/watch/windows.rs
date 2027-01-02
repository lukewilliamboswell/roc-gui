//! Notices from `ReadDirectoryChangesW`. Each folder that is watched has one
//! read under way, and all of them end on one port.

use super::Notice;
use crate::lock;
use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::File;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;
use windows_sys::Win32::Foundation::{ERROR_NOTIFY_ENUM_DIR, INVALID_HANDLE_VALUE, WAIT_TIMEOUT};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY,
    FILE_NOTIFY_CHANGE_ATTRIBUTES, FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME,
    FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE, ReadDirectoryChangesW,
};
use windows_sys::Win32::System::IO::{
    CancelIoEx, CreateIoCompletionPort, GetQueuedCompletionStatus, OVERLAPPED,
    PostQueuedCompletionStatus,
};
use windows_sys::Win32::System::Threading::INFINITE;

/// A file is heard through the folder that it is in.
pub(super) const WATCHES_FILES: bool = false;

const KINDS: u32 = FILE_NOTIFY_CHANGE_FILE_NAME
    | FILE_NOTIFY_CHANGE_DIR_NAME
    | FILE_NOTIFY_CHANGE_ATTRIBUTES
    | FILE_NOTIFY_CHANGE_SIZE
    | FILE_NOTIFY_CHANGE_LAST_WRITE;

/// What the system keeps between two reads, in words, because its records are
/// aligned to those. A disk on the network allows no more than 64 KiB.
const WORDS: usize = 16 * 1024 / 4;

/// How long the drop waits for the reads that it ends.
const PATIENCE: Duration = Duration::from_secs(1);

/// A folder and the read under way. The system writes to the two boxes until
/// that read ends, so they live until its end came through the port.
struct Reading {
    folder: File,
    state: Box<OVERLAPPED>,
    records: Box<[u32]>,
    is_removed: bool,
}

// SAFETY: the pointers in the state are the system's own.
unsafe impl Send for Reading {}

struct Readings {
    next: i32,
    open: HashMap<i32, Reading>,
}

pub(super) struct Notices {
    port: OwnedHandle,
    readings: Mutex<Readings>,
}

impl Reading {
    fn start(&mut self) -> io::Result<()> {
        *self.state = OVERLAPPED::default();
        // SAFETY: the folder was opened for this, and both boxes stay where
        // they are until the read has ended.
        let has_started = unsafe {
            ReadDirectoryChangesW(
                self.folder.as_raw_handle(),
                self.records.as_mut_ptr().cast(),
                size_of_val(&*self.records) as u32,
                0,
                KINDS,
                std::ptr::null_mut(),
                &mut *self.state,
                None,
            )
        };
        if has_started == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn cancel(&mut self) {
        self.is_removed = true;
        // SAFETY: the read that has this state may be under way. If it has
        // ended, its end waits in the port, and there is nothing to cancel.
        unsafe { CancelIoEx(self.folder.as_raw_handle(), &*self.state) };
    }
}

/// The names in the first `len` bytes of the records.
fn names(records: &[u32], len: usize) -> Vec<OsString> {
    let bytes: Vec<u8> = records.iter().flat_map(|word| word.to_ne_bytes()).collect();
    let bytes = &bytes[..len.min(bytes.len())];
    let word = |at: usize| {
        let word = bytes.get(at..at + 4)?;
        Some(u32::from_ne_bytes(word.try_into().ok()?) as usize)
    };
    let mut names = Vec::new();
    let mut at = 0;
    // A record is where the next is, what happened, and the name.
    while let (Some(next), Some(len)) = (word(at), word(at + 8)) {
        let Some(name) = bytes.get(at + 12..at + 12 + len) else {
            break;
        };
        let units: Vec<u16> = name
            .as_chunks()
            .0
            .iter()
            .map(|unit| u16::from_ne_bytes(*unit))
            .collect();
        names.push(OsString::from_wide(&units));
        if next == 0 {
            break;
        }
        at += next;
    }
    names
}

impl Notices {
    pub(super) fn new() -> io::Result<Self> {
        // SAFETY: this makes a new port, which is owned from here.
        let port = unsafe {
            let port = CreateIoCompletionPort(INVALID_HANDLE_VALUE, std::ptr::null_mut(), 0, 1);
            if port.is_null() {
                return Err(io::Error::last_os_error());
            }
            OwnedHandle::from_raw_handle(port)
        };
        Ok(Self {
            port,
            readings: Mutex::new(Readings {
                next: 0,
                open: HashMap::new(),
            }),
        })
    }

    pub(super) fn add(&self, path: &Path) -> io::Result<i32> {
        // Others may still rename and remove the folder.
        let folder = File::options()
            .access_mode(FILE_LIST_DIRECTORY)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED)
            .open(path)?;
        let mut readings = lock(&self.readings);
        readings.next += 1;
        let watch = readings.next;
        // SAFETY: both handles are open.
        let joined = unsafe {
            CreateIoCompletionPort(
                folder.as_raw_handle(),
                self.port.as_raw_handle(),
                watch as usize,
                0,
            )
        };
        if joined.is_null() {
            return Err(io::Error::last_os_error());
        }
        let mut reading = Reading {
            folder,
            state: Box::default(),
            records: vec![0; WORDS].into(),
            is_removed: false,
        };
        reading.start()?;
        readings.open.insert(watch, reading);
        Ok(watch)
    }

    pub(super) fn remove(&self, watch: i32) {
        if let Some(reading) = lock(&self.readings).open.get_mut(&watch) {
            reading.cancel();
        }
    }

    pub(super) fn wake(&self) {
        // SAFETY: the port is open. No folder has the key 0.
        unsafe { PostQueuedCompletionStatus(self.port.as_raw_handle(), 0, 0, std::ptr::null()) };
    }

    /// The notices that came first, or none when `left` has passed.
    pub(super) fn wait(&self, left: Option<Duration>) -> io::Result<Vec<Notice>> {
        // A part of a millisecond counts as one, or the thread would not rest.
        let left = left.map_or(INFINITE, |left| {
            left.as_micros().div_ceil(1000).min(INFINITE as u128 - 1) as u32
        });
        let (mut len, mut key, mut state) = (0, 0, std::ptr::null_mut());
        // SAFETY: the port is open, and what it writes to is ours.
        let is_done = unsafe {
            GetQueuedCompletionStatus(
                self.port.as_raw_handle(),
                &mut len,
                &mut key,
                &mut state,
                left,
            )
        } != 0;
        let error = (!is_done).then(io::Error::last_os_error);
        if state.is_null() {
            return match error {
                Some(error) if error.raw_os_error() != Some(WAIT_TIMEOUT as i32) => Err(error),
                _ => Ok(Vec::new()),
            };
        }
        let watch = key as i32;
        let mut readings = lock(&self.readings);
        let Some(reading) = readings.open.get_mut(&watch) else {
            return Ok(Vec::new());
        };
        if reading.is_removed {
            readings.open.remove(&watch);
            return Ok(Vec::new());
        }
        let has_too_many = Some(ERROR_NOTIFY_ENUM_DIR as i32);
        let lost_some = match &error {
            Some(error) => error.raw_os_error() == has_too_many,
            None => len == 0,
        };
        let mut heard = Vec::new();
        if lost_some {
            heard.push(Notice {
                watch: None,
                name: None,
            });
        } else if error.is_none() {
            let names = names(&reading.records, len as usize);
            heard.extend(names.into_iter().map(|name| Notice {
                watch: Some(watch),
                name: Some(name),
            }));
        }
        let has_failed = error.is_some() && !lost_some;
        if has_failed || reading.start().is_err() {
            // The folder is gone, and so is its watch.
            readings.open.remove(&watch);
            heard.push(Notice {
                watch: Some(watch),
                name: None,
            });
        }
        Ok(heard)
    }
}

impl Drop for Notices {
    fn drop(&mut self) {
        for reading in lock(&self.readings).open.values_mut() {
            reading.cancel();
        }
        let until = std::time::Instant::now() + PATIENCE;
        while !lock(&self.readings).open.is_empty() && std::time::Instant::now() < until {
            if self.wait(Some(PATIENCE)).is_err() {
                break;
            }
        }
        // The system may still write to what is left.
        std::mem::forget(std::mem::take(&mut lock(&self.readings).open));
    }
}
