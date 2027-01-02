//! Notices from inotify.

use super::Notice;
use rustix::event::{EventfdFlags, PollFd, PollFlags, Timespec, eventfd, poll};
use rustix::fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags};
use rustix::io::Errno;
use std::ffi::OsStr;
use std::io;
use std::mem::MaybeUninit;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::time::Duration;

/// A file can be watched itself, which also hears of a new link to it.
pub(super) const WATCHES_FILES: bool = true;

pub(super) struct Notices {
    notices: OwnedFd,
    /// Wakes the thread when there is less to wait for.
    wake: OwnedFd,
}

/// The system keeps one watch for one file, so all ask for the same.
fn flags() -> WatchFlags {
    WatchFlags::ATTRIB
        | WatchFlags::CLOSE_WRITE
        | WatchFlags::CREATE
        | WatchFlags::DELETE
        | WatchFlags::DELETE_SELF
        | WatchFlags::MODIFY
        | WatchFlags::MOVE
        | WatchFlags::MOVE_SELF
}

impl Notices {
    pub(super) fn new() -> io::Result<Self> {
        Ok(Self {
            notices: inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK)?,
            wake: eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK)?,
        })
    }

    pub(super) fn add(&self, path: &Path) -> io::Result<i32> {
        Ok(inotify::add_watch(&self.notices, path, flags())?)
    }

    pub(super) fn remove(&self, watch: i32) {
        // One whose file is gone is gone too.
        let _ = inotify::remove_watch(&self.notices, watch);
    }

    pub(super) fn wake(&self) {
        // A counter that is full already wakes the thread.
        let _ = rustix::io::write(&self.wake, &1u64.to_ne_bytes());
    }

    /// The notices so far, or those that come before `left` has passed.
    pub(super) fn wait(&self, left: Option<Duration>) -> io::Result<Vec<Notice>> {
        let left = left.map(|left| Timespec {
            tv_sec: left.as_secs() as i64,
            tv_nsec: left.subsec_nanos().into(),
        });
        let mut waits = [
            PollFd::new(&self.notices, PollFlags::IN),
            PollFd::new(&self.wake, PollFlags::IN),
        ];
        match poll(&mut waits, left.as_ref()) {
            Ok(_) | Err(Errno::INTR) => {}
            Err(error) => return Err(error.into()),
        }
        let _ = rustix::io::read(&self.wake, &mut [0; 8]);
        let mut buffer = [MaybeUninit::uninit(); 4096];
        let mut reader = inotify::Reader::new(&self.notices, &mut buffer);
        let mut heard = Vec::new();
        // It ends when there is no more for now.
        while let Ok(notice) = reader.next() {
            let has_lost_some = notice.events().contains(ReadFlags::QUEUE_OVERFLOW);
            let name = notice.file_name();
            heard.push(Notice {
                watch: (!has_lost_some).then(|| notice.wd()),
                name: name.map(|name| OsStr::from_bytes(name.to_bytes()).to_owned()),
            });
        }
        Ok(heard)
    }
}
