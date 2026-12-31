//! Hearing of changes to a file or a folder that the person gave.
//!
//! A program that saves often writes many times, so changes count as one until
//! the disk is quiet for a moment.

use crate::access::Access;
use crate::folders::FOLDERS;
use crate::page_files::NOT_GRANTED;
use crate::page_files::{FAILED, page_file};
use roc_gui_wire::batch::Call;
use roc_gui_workers::handles::slot::Owner;
use roc_gui_workers::handles::token::Token;
use roc_gui_workers::service::{Answer, Outbox, Service};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

pub const KINDS: [u16; 1] = [66];

#[cfg(target_os = "linux")]
const CHANGED: u16 = 77;

const UNAVAILABLE: u8 = 3;
const NOT_SAVED: u8 = 10;

/// What is watched.
#[derive(Clone, Debug)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
struct Watched {
    path: PathBuf,
    /// Tells it from another file or folder that has the path later.
    identity: [u64; 3],
    is_folder: bool,
    withdrawn: Arc<AtomicBool>,
}

pub struct Watching {
    access: Arc<Access>,
    outbox: Arc<Outbox>,
    #[cfg(target_os = "linux")]
    watcher: std::cell::OnceCell<Option<linux::Watcher>>,
}

impl Watching {
    pub fn new(access: Arc<Access>, outbox: Arc<Outbox>) -> Self {
        Self {
            access,
            outbox,
            #[cfg(target_os = "linux")]
            watcher: std::cell::OnceCell::new(),
        }
    }

    /// The error is the code of why it can't be watched.
    fn find(&self, token: u64) -> Result<Result<Watched, u8>, String> {
        let withdrawn = self.access.files_withdrawn();
        if Token(token).kind() != FOLDERS.spec().kind {
            let data = page_file(token)?.data;
            let whereabouts = match (data.is_own, data.path(), data.identity()) {
                (true, ..) => Err(NOT_SAVED),
                (_, Some(path), Some(identity)) => Ok((path, identity)),
                _ => Err(UNAVAILABLE),
            };
            return Ok(whereabouts.map(|(path, identity)| Watched {
                path,
                identity,
                is_folder: false,
                withdrawn,
            }));
        }
        let of_page = |owner| owner == Owner::Page;
        let folder = FOLDERS.with(Token(token), &of_page, |held| held.clone());
        let folder = folder.map_err(|_| "a request brings a folder that is closed")?;
        let whereabouts = folder.whereabouts().map_err(|_| UNAVAILABLE);
        Ok(whereabouts.map(|(path, identity)| Watched {
            path,
            identity,
            is_folder: true,
            withdrawn: folder.withdrawn().clone(),
        }))
    }

    #[cfg(target_os = "linux")]
    fn watch(&self, id: u64, watched: &Watched) -> bool {
        let start = || linux::Watcher::start(self.outbox.clone()).ok();
        let watcher = self.watcher.get_or_init(start);
        watcher
            .as_ref()
            .is_some_and(|watcher| watcher.add(id, watched.clone()).is_ok())
    }

    #[cfg(not(target_os = "linux"))]
    fn watch(&self, _: u64, _: &Watched) -> bool {
        false
    }
}

impl Service for Watching {
    fn request(&self, id: u64, call: Call) -> Result<(), String> {
        let (&[token], true) = (&call.handles[..], call.body.is_empty()) else {
            return Err("a request to watch is malformed".into());
        };
        if !self.access.files() {
            self.outbox.send(Answer::last(id, NOT_GRANTED, Vec::new()));
            return Ok(());
        }
        let failure = match self.find(token)? {
            Err(code) => code,
            Ok(watched) if self.watch(id, &watched) => return Ok(()),
            Ok(_) => UNAVAILABLE,
        };
        self.outbox.send(Answer::last(id, FAILED, vec![failure]));
        Ok(())
    }

    fn cancel(&self, id: u64) {
        #[cfg(target_os = "linux")]
        if let Some(Some(watcher)) = self.watcher.get() {
            watcher.remove(id);
        }
        #[cfg(not(target_os = "linux"))]
        let _ = id;
    }
}

#[cfg(target_os = "linux")]
mod linux {
    //! One thread waits for the system's notices about all that is watched.

    use super::{CHANGED, NOT_GRANTED, Watched};
    use crate::given::{self};
    use crate::lock;
    use crate::page_files::file_answer;
    use roc_gui_workers::files::identity_at;
    use roc_gui_workers::service::{Answer, Outbox};
    use rustix::event::{EventfdFlags, PollFd, PollFlags, Timespec, eventfd, poll};
    use rustix::fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags};
    use rustix::io::Errno;
    use std::collections::HashMap;
    use std::ffi::{OsStr, OsString};
    use std::mem::MaybeUninit;
    use std::os::fd::OwnedFd;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread::JoinHandle;
    use std::time::{Duration, Instant, SystemTime};

    /// How long the disk must be quiet.
    const QUIET: Duration = Duration::from_millis(80);
    /// A program that never pauses is still reported this often.
    const LONGEST: Duration = Duration::from_millis(800);

    struct Subscription {
        watched: Watched,
        /// The watch of the thing itself, which sees changes inside.
        inside: i32,
        /// The watch of the folder that it is in, and its name there. Only this
        /// one hears that a folder that is held open is removed.
        around: Option<(i32, OsString)>,
        /// The size and time of a file as the page knows it.
        known: Option<(u64, SystemTime)>,
        /// The first and the last notice that were not reported.
        noticed: Option<(Instant, Instant)>,
        has_changed_inside: bool,
    }

    struct Shared {
        notices: OwnedFd,
        /// Wakes the thread when there is less to wait for.
        wake: OwnedFd,
        is_over: AtomicBool,
        subscriptions: Mutex<HashMap<u64, Subscription>>,
        outbox: Arc<Outbox>,
    }

    pub(super) struct Watcher {
        shared: Arc<Shared>,
        thread: Option<JoinHandle<()>>,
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

    fn facts(path: &Path) -> Option<([u64; 3], (u64, SystemTime))> {
        let facts = std::fs::metadata(path).ok()?;
        Some((
            identity_at(path).ok()?,
            (facts.len(), facts.modified().ok()?),
        ))
    }

    impl Watcher {
        pub(super) fn start(outbox: Arc<Outbox>) -> std::io::Result<Self> {
            let shared = Arc::new(Shared {
                notices: inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK)?,
                wake: eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK)?,
                is_over: AtomicBool::new(false),
                subscriptions: Mutex::default(),
                outbox,
            });
            let theirs = shared.clone();
            let thread = std::thread::Builder::new()
                .name("watch".into())
                .spawn(move || theirs.listen())?;
            Ok(Self {
                shared,
                thread: Some(thread),
            })
        }

        pub(super) fn add(&self, id: u64, watched: Watched) -> Result<(), Errno> {
            let shared = &self.shared;
            // No notice comes before the subscription is there to hear it.
            let mut subscriptions = lock(&shared.subscriptions);
            let inside = inotify::add_watch(&shared.notices, &watched.path, flags())?;
            let around = watched.path.parent().zip(watched.path.file_name());
            let around = around.and_then(|(folder, name)| {
                let watch = inotify::add_watch(&shared.notices, folder, flags()).ok()?;
                Some((watch, name.to_owned()))
            });
            let known = facts(&watched.path).filter(|_| !watched.is_folder);
            let is_same = known.is_none_or(|(identity, _)| identity == watched.identity);
            let subscription = Subscription {
                inside,
                around,
                known: known.map(|(_, known)| known),
                // It may be gone already.
                noticed: (!is_same).then(|| (Instant::now(), Instant::now())),
                has_changed_inside: false,
                watched,
            };
            subscriptions.insert(id, subscription);
            drop(subscriptions);
            shared.wake();
            Ok(())
        }

        pub(super) fn remove(&self, id: u64) {
            let mut subscriptions = lock(&self.shared.subscriptions);
            if let Some(gone) = subscriptions.remove(&id) {
                self.shared.unwatch(&gone, &subscriptions);
            }
        }
    }

    impl Drop for Watcher {
        fn drop(&mut self) {
            self.shared.is_over.store(true, Ordering::Relaxed);
            self.shared.wake();
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    impl Subscription {
        fn watches(&self) -> impl Iterator<Item = i32> {
            [
                Some(self.inside),
                self.around.as_ref().map(|around| around.0),
            ]
            .into_iter()
            .flatten()
        }

        fn is_due(&self, now: Instant) -> bool {
            self.due().is_some_and(|due| due <= now)
        }

        fn due(&self) -> Option<Instant> {
            let (first, last) = self.noticed?;
            Some((last + QUIET).min(first + LONGEST))
        }

        fn notice(&mut self, now: Instant) {
            let first = self.noticed.map_or(now, |(first, _)| first);
            self.noticed = Some((first, now));
        }
    }

    impl Shared {
        fn wake(&self) {
            // A counter that is full already wakes the thread.
            let _ = rustix::io::write(&self.wake, &1u64.to_ne_bytes());
        }

        /// Give up the watches that no other subscription has.
        fn unwatch(&self, gone: &Subscription, others: &HashMap<u64, Subscription>) {
            for watch in gone.watches() {
                let is_used = others
                    .values()
                    .any(|other| other.watches().any(|used| used == watch));
                if !is_used {
                    // One whose file is gone is gone too.
                    let _ = inotify::remove_watch(&self.notices, watch);
                }
            }
        }

        fn listen(&self) {
            while !self.is_over.load(Ordering::Relaxed) {
                let now = Instant::now();
                let next = lock(&self.subscriptions)
                    .values()
                    .filter_map(Subscription::due)
                    .min();
                let left = next.map(|due| due.saturating_duration_since(now));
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
                    Err(_) => return,
                }
                let _ = rustix::io::read(&self.wake, &mut [0; 8]);
                self.read();
                self.report();
            }
        }

        fn read(&self) {
            let mut buffer = [MaybeUninit::uninit(); 4096];
            let mut reader = inotify::Reader::new(&self.notices, &mut buffer);
            let mut subscriptions = lock(&self.subscriptions);
            let now = Instant::now();
            // It ends when there is no more for now.
            while let Ok(notice) = reader.next() {
                let has_lost_some = notice.events().contains(ReadFlags::QUEUE_OVERFLOW);
                let name = notice
                    .file_name()
                    .map(|name| OsStr::from_bytes(name.to_bytes()));
                for subscription in subscriptions.values_mut() {
                    let is_inside = has_lost_some || subscription.inside == notice.wd();
                    let is_around = subscription.around.as_ref().is_some_and(|(watch, own)| {
                        *watch == notice.wd() && name == Some(own.as_os_str())
                    });
                    if is_inside || is_around {
                        subscription.has_changed_inside |= is_inside;
                        subscription.notice(now);
                    }
                }
            }
        }

        fn report(&self) {
            let now = Instant::now();
            let mut subscriptions = lock(&self.subscriptions);
            let due: Vec<u64> = subscriptions
                .iter()
                .filter(|(_, subscription)| subscription.is_due(now))
                .map(|(id, _)| *id)
                .collect();
            for id in due {
                let subscription = subscriptions.get_mut(&id).expect("it was just there");
                subscription.noticed = None;
                let Some(answer) = subscription.answer(id) else {
                    continue;
                };
                // Nothing follows once it is gone.
                if (answer.last || answer.body == [0])
                    && let Some(gone) = subscriptions.remove(&id)
                {
                    self.unwatch(&gone, &subscriptions);
                }
                self.outbox.send(answer);
            }
        }
    }

    impl Subscription {
        /// What the page hears, if there is news.
        fn answer(&mut self, id: u64) -> Option<Answer> {
            let news = |body| Answer {
                last: false,
                ..Answer::last(id, CHANGED, body)
            };
            let watched = &self.watched;
            if watched.withdrawn.load(Ordering::Relaxed) {
                return Some(Answer::last(id, NOT_GRANTED, Vec::new()));
            }
            let known = match facts(&watched.path) {
                Some((identity, known)) if identity == watched.identity => known,
                _ => return Some(news(vec![0])),
            };
            if watched.is_folder {
                let has_changed = std::mem::take(&mut self.has_changed_inside);
                return has_changed.then(|| news(vec![1]));
            }
            if self.known == Some(known) {
                return None;
            }
            self.known = Some(known);
            let data = given::open(&watched.path, watched.withdrawn.clone());
            Some(match data {
                Ok(data) if data.identity() == Some(watched.identity) => {
                    let answer = file_answer(id, data);
                    if answer.tag == super::FAILED {
                        // The page holds too many files.
                        return Some(Answer::last(id, super::FAILED, vec![super::UNAVAILABLE]));
                    }
                    Answer {
                        last: false,
                        tag: CHANGED,
                        body: [vec![1], answer.body].concat(),
                        ..answer
                    }
                }
                _ => news(vec![0]),
            })
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::access::tests::table;
    use crate::folders::HeldFolder;
    use crate::given;
    use crate::given::tests::give;
    use crate::place::Folder;
    use crate::tests::{Page, with_handles};
    use roc_gui_workers::handles::PageHandles;
    use std::path::Path;
    use std::rc::Rc;
    use std::time::Duration;

    fn page(grants: &[(u8, Vec<u8>)]) -> (Page, Arc<Access>) {
        let page = Page::new();
        let access = Arc::new(Access::decode(&table(grants)).unwrap());
        let watching = Watching::new(access.clone(), page.outbox.clone());
        page.add(&KINDS, Rc::new(watching));
        (page, access)
    }

    fn file(path: &Path, access: &Access) -> Call {
        let data = given::open(path, access.files_withdrawn()).unwrap();
        with_handles(66, Vec::new(), give(data))
    }

    fn folder(path: &Path, access: &Access) -> Call {
        let held = HeldFolder::new(Folder::at(path).unwrap(), path.to_owned(), access);
        let mut handles = PageHandles::default();
        handles.mint(&FOLDERS, held).unwrap();
        with_handles(66, Vec::new(), handles.give())
    }

    fn quiet(page: &Page) -> bool {
        std::thread::sleep(Duration::from_millis(300));
        page.take().is_empty()
    }

    #[test]
    fn a_file_that_changes_comes_again_until_it_is_gone() {
        let (page, access) = page(&[(7, Vec::new())]);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        std::fs::write(&path, "one").unwrap();
        page.ask(1, file(&path, &access));
        std::fs::write(dir.path().join("other"), "").unwrap();
        assert!(quiet(&page));
        std::fs::write(&path, "three").unwrap();
        let answer = page.wait().pop().unwrap();
        assert_eq!((answer.tag, answer.last, answer.body[0]), (77, false, 1));
        let token = answer.handles.give()[0];
        assert_eq!(page_file(token).unwrap().read().unwrap(), b"three");
        // Another file with its name is not the one that the person gave.
        std::fs::write(dir.path().join("other"), "secret").unwrap();
        std::fs::rename(dir.path().join("other"), &path).unwrap();
        assert_eq!(page.wait().pop().unwrap().body, [0]);
        std::fs::write(&path, "more").unwrap();
        assert!(quiet(&page));
    }

    #[test]
    fn a_folder_says_that_something_in_it_changed() {
        let (page, access) = page(&[(7, Vec::new())]);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in");
        std::fs::create_dir(&path).unwrap();
        page.ask(1, folder(&path, &access));
        for name in ["a", "b", "c"] {
            std::fs::write(path.join(name), "").unwrap();
        }
        let answers = page.wait();
        assert_eq!(answers.len(), 1);
        assert_eq!(answers[0].body, [1]);
        std::fs::remove_dir_all(&path).unwrap();
        let mut last = page.wait().pop().unwrap();
        while last.body != [0] {
            last = page.wait().pop().unwrap();
        }
    }

    #[test]
    fn nothing_is_heard_after_a_cancel_or_without_the_grant() {
        let (page, access) = page(&[(7, Vec::new())]);
        let dir = tempfile::tempdir().unwrap();
        page.ask(1, folder(dir.path(), &access));
        page.ask(2, folder(dir.path(), &access));
        page.cancel(1);
        std::fs::write(dir.path().join("a"), "").unwrap();
        let ids: Vec<u64> = page.wait().iter().map(|answer| answer.id).collect();
        assert_eq!(ids, [2]);
        access.withdraw(crate::access::Feature::Files);
        std::fs::write(dir.path().join("b"), "").unwrap();
        let answer = page.wait().pop().unwrap();
        assert_eq!((answer.tag, answer.last), (NOT_GRANTED, true));
    }

    #[test]
    fn what_the_application_made_is_not_watched() {
        let (page, _) = page(&[(7, Vec::new())]);
        let made = give(given::tests::given("a", b"a"));
        let (tag, body, _) = page.answer(1, with_handles(66, Vec::new(), made));
        assert_eq!((tag, body), (FAILED, vec![NOT_SAVED]));
        assert!(
            page.try_ask(2, with_handles(66, Vec::new(), Vec::new()))
                .is_err()
        );
    }
}
