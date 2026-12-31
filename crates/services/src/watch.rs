//! Hearing of changes to a file or a folder that the person gave.
//!
//! A program that saves often writes many times, so changes count as one until
//! the disk is quiet for a moment.

use crate::access::Access;
use crate::folders::FOLDERS;
use crate::given;
use crate::lock;
use crate::page_files::{FAILED, NOT_GRANTED, file_answer, page_file};
use roc_gui_wire::batch::Call;
use roc_gui_workers::files::identity_at;
use roc_gui_workers::handles::slot::Owner;
use roc_gui_workers::handles::token::Token;
use roc_gui_workers::service::{Answer, Outbox, Service};
use std::cell::OnceCell;
use std::collections::HashMap;
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};
use system::Notices;

#[cfg(target_os = "linux")]
#[path = "watch/linux.rs"]
mod system;
#[cfg(target_os = "macos")]
#[path = "watch/macos.rs"]
mod system;
#[cfg(windows)]
#[path = "watch/windows.rs"]
mod system;

pub const KINDS: [u16; 1] = [66];

const CHANGED: u16 = 77;

const UNAVAILABLE: u8 = 3;
const NOT_SAVED: u8 = 10;

/// How long the disk must be quiet.
const QUIET: Duration = Duration::from_millis(80);
/// A program that never pauses is still reported this often.
const LONGEST: Duration = Duration::from_millis(800);

/// One change, as the system tells it.
struct Notice {
    /// The watch that heard it, or `None` when the system lost some.
    watch: Option<i32>,
    /// What changed in a folder that is watched.
    name: Option<OsString>,
}

/// What is watched.
#[derive(Clone, Debug)]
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
    watcher: OnceCell<Option<Watcher>>,
}

impl Watching {
    pub fn new(access: Arc<Access>, outbox: Arc<Outbox>) -> Self {
        Self {
            access,
            outbox,
            watcher: OnceCell::new(),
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

    fn watch(&self, id: u64, watched: &Watched) -> bool {
        let start = || Watcher::start(self.outbox.clone()).ok();
        let watcher = self.watcher.get_or_init(start);
        watcher
            .as_ref()
            .is_some_and(|watcher| watcher.add(id, watched.clone()).is_ok())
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
        if let Some(Some(watcher)) = self.watcher.get() {
            watcher.remove(id);
        }
    }
}

struct Subscription {
    watched: Watched,
    /// The watch of the thing itself, which sees changes inside. Some systems
    /// have it only for a folder.
    inside: Option<i32>,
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
    notices: Notices,
    is_over: AtomicBool,
    subscriptions: Mutex<HashMap<u64, Subscription>>,
    outbox: Arc<Outbox>,
}

struct Watcher {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

fn facts(path: &Path) -> Option<([u64; 3], (u64, SystemTime))> {
    let facts = std::fs::metadata(path).ok()?;
    Some((
        identity_at(path).ok()?,
        (facts.len(), facts.modified().ok()?),
    ))
}

impl Watcher {
    fn start(outbox: Arc<Outbox>) -> io::Result<Self> {
        let shared = Arc::new(Shared {
            notices: Notices::new()?,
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

    fn add(&self, id: u64, watched: Watched) -> io::Result<()> {
        let shared = &self.shared;
        // No notice comes before the subscription is there to hear it.
        let mut subscriptions = lock(&shared.subscriptions);
        let has_inside = watched.is_folder || system::WATCHES_FILES;
        let inside = has_inside.then(|| shared.notices.add(&watched.path));
        let inside = inside.transpose()?;
        let around = watched.path.parent().zip(watched.path.file_name());
        let around = around.and_then(|(folder, name)| {
            let watch = shared.notices.add(folder).ok()?;
            Some((watch, name.to_owned()))
        });
        if inside.is_none() && around.is_none() {
            return Err(io::ErrorKind::Unsupported.into());
        }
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
        shared.notices.wake();
        Ok(())
    }

    fn remove(&self, id: u64) {
        let mut subscriptions = lock(&self.shared.subscriptions);
        if let Some(gone) = subscriptions.remove(&id) {
            self.shared.unwatch(&gone, &subscriptions);
        }
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.shared.is_over.store(true, Ordering::Relaxed);
        self.shared.notices.wake();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Subscription {
    fn watches(&self) -> impl Iterator<Item = i32> {
        let around = self.around.as_ref().map(|around| around.0);
        [self.inside, around].into_iter().flatten()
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
    /// Give up the watches that no other subscription has.
    fn unwatch(&self, gone: &Subscription, others: &HashMap<u64, Subscription>) {
        for watch in gone.watches() {
            let is_used = others
                .values()
                .any(|other| other.watches().any(|used| used == watch));
            if !is_used {
                self.notices.remove(watch);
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
            let Ok(notices) = self.notices.wait(left) else {
                return;
            };
            self.take(&notices);
            self.report();
        }
    }

    fn take(&self, notices: &[Notice]) {
        let mut subscriptions = lock(&self.subscriptions);
        let now = Instant::now();
        for Notice { watch, name } in notices {
            for subscription in subscriptions.values_mut() {
                let has_lost_some = watch.is_none();
                let is_inside = has_lost_some || subscription.inside == *watch;
                let is_around = subscription.around.as_ref().is_some_and(|(around, own)| {
                    Some(*around) == *watch && name.as_ref() == Some(own)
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
                if answer.tag == FAILED {
                    // The page holds too many files.
                    return Some(Answer::last(id, FAILED, vec![UNAVAILABLE]));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::access::tests::table;
    use crate::folders::HeldFolder;
    use crate::given::tests::give;
    use crate::place::Folder;
    use crate::tests::{Page, with_handles};
    use roc_gui_workers::handles::PageHandles;
    use std::rc::Rc;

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
