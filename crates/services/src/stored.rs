//! Files that the application keeps: copies that it stores under a key, where
//! files of the person are that it remembers, and the files that it ships.
//!
//! The page and the jobs ask for them in the same way, and requests about one
//! key happen in the order in which they were made.

use crate::access::Access;
use crate::desktop::whereabouts;
use crate::elsewhere::NotOpened;
use crate::given::{self};
use crate::lock;
use crate::order::Order;
use crate::page_files::{FAILED, NOT_GRANTED, file_answer, mime, page_file, page_part};
use crate::place::{Folder, NotWritten, Place, Refusal, file_name};
use crate::storage::NAMELESS;
use roc_gui_wire::batch::Call as PageCall;
use roc_gui_wire::reader::Reader;
use roc_gui_workers::blocking;
use roc_gui_workers::calls::{Call, NOT_IN_A_TASK};
use roc_gui_workers::files::{FileData, Part};
use roc_gui_workers::job::{self, Stopped};
use roc_gui_workers::service::{Answer, Outbox, Service};
use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub const KINDS: [u16; 7] = [61, 62, 63, 204, 205, 206, 207];

const DONE: u16 = 40;

/// A record of a remembered file is a path and little more.
const MOST_RECORD: u64 = 64 << 10;

/// Why an operation failed, as the wire numbers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Unreadable = 1,
    Unavailable = 3,
    DiskFull = 5,
    Missing = 6,
    TooManyHandles = 7,
    KeyTooLong = 8,
    Gone = 9,
    NotSaved = 10,
    NotPermitted = 11,
}

impl From<NotWritten> for Failure {
    fn from(why: NotWritten) -> Self {
        match why {
            NotWritten::Unreadable => Self::Unreadable,
            NotWritten::DiskFull => Self::DiskFull,
            NotWritten::TooManyHandles => Self::TooManyHandles,
            NotWritten::NotPermitted | NotWritten::Unavailable => Self::Unavailable,
        }
    }
}

type Outcome = Result<Option<FileData>, Failure>;

/// What to do with a key.
pub enum Wanted {
    Store(Part),
    Stored,
    Remove,
    Remember(Part),
    Remembered,
    Forget,
}

impl Wanted {
    fn is_remembering(&self) -> bool {
        matches!(self, Self::Remember(_) | Self::Remembered | Self::Forget)
    }
}

/// A folder of the application's data that is opened when it is needed.
struct Shelf {
    name: &'static str,
    folder: Mutex<Option<Arc<Folder>>>,
}

impl Shelf {
    fn new(name: &'static str) -> Self {
        Self {
            name,
            folder: Mutex::default(),
        }
    }

    fn open(&self, place: &Place) -> Result<Arc<Folder>, Failure> {
        let mut folder = lock(&self.folder);
        if let Some(folder) = &*folder {
            return Ok(folder.clone());
        }
        let opened = place.folder(self.name);
        let opened = Arc::new(opened.map_err(|error| NotWritten::of(&error))?);
        *folder = Some(opened.clone());
        Ok(opened)
    }
}

/// Everything that the application keeps.
pub struct Keeper {
    /// `None` while the application has no identifier.
    place: Option<Arc<Place>>,
    /// Where its shipped files are, if it has any.
    assets: Option<PathBuf>,
    access: Arc<Access>,
    order: Arc<Order>,
    files: Shelf,
    remembered: Shelf,
}

/// A file of the person that the application remembers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Remembered {
    /// The name of its record.
    record: String,
    /// The name of the person's file.
    pub name: String,
}

impl Keeper {
    pub fn new(
        place: Option<Arc<Place>>,
        assets: Option<PathBuf>,
        access: Arc<Access>,
        order: Arc<Order>,
    ) -> Arc<Self> {
        Arc::new(Self {
            place,
            assets,
            access,
            order,
            files: Shelf::new("files"),
            remembered: Shelf::new("remembered"),
        })
    }

    fn shelf(&self, wanted: &Wanted) -> &Shelf {
        if wanted.is_remembering() {
            &self.remembered
        } else {
            &self.files
        }
    }

    /// Whether anything can be kept. The error is a sentence about a mistake in
    /// the application.
    fn can_keep(&self) -> Result<(), String> {
        self.place.as_ref().map(|_| ()).ok_or(NAMELESS.into())
    }

    /// Do something with a key after all that was asked for it before. `then`
    /// gets the outcome, on a thread that may block.
    pub fn ask(
        self: &Arc<Self>,
        key: String,
        wanted: Wanted,
        then: impl FnOnce(Outcome) + Send + 'static,
    ) {
        let Some(name) = file_name(&key) else {
            return then(Err(Failure::KeyTooLong));
        };
        let turn = format!("{} {key}", self.shelf(&wanted).name);
        let keeper = self.clone();
        self.order
            .submit(turn, move || then(keeper.work(&key, &name, wanted)));
    }

    fn work(&self, key: &str, name: &str, wanted: Wanted) -> Outcome {
        let place = self.place.as_ref().ok_or(Failure::Unavailable)?;
        let folder = self.shelf(&wanted).open(place)?;
        match wanted {
            Wanted::Store(part) => {
                folder.write(name, |file| given::copy(&part, file))?;
                Ok(None)
            }
            Wanted::Stored => {
                let file = folder.open_file(name).map_err(not_opened)?;
                let data = FileData::on_disk(key.to_owned(), mime(key), file);
                let data = data.map_err(|_| Failure::Unavailable)?;
                Ok(Some(data.of_the_application()))
            }
            Wanted::Remove | Wanted::Forget => match folder.remove(name) {
                Ok(()) => Ok(None),
                Err(_) => Err(Failure::Unavailable),
            },
            Wanted::Remember(part) => {
                let record = Record::of(&part)?.encode();
                folder.write(name, |file| {
                    let written = file.write_all(&record);
                    written.map_err(|error| NotWritten::of(&error))
                })?;
                Ok(None)
            }
            Wanted::Remembered => {
                let record = read_record(&folder, name)?;
                let data = given::open(&record.path, self.access.files_withdrawn());
                let data = data.map_err(|error| match Refusal::of(&error) {
                    Refusal::NotPermitted => Failure::NotPermitted,
                    Refusal::TooManyHandles => Failure::TooManyHandles,
                    _ => Failure::Gone,
                })?;
                // The person chose that file, and not whatever has its name now.
                if data.identity() == Some(record.identity) {
                    Ok(Some(data))
                } else {
                    Err(Failure::Gone)
                }
            }
        }
    }

    /// Open a shipped file. The error is a sentence about a name that leads to
    /// none, which is a mistake in the application.
    pub fn asset(&self, path: &str) -> Result<Result<FileData, Failure>, String> {
        let mistake = |why: &str| format!("the asset {path:?} {why}");
        if crate::place::names(path).is_none() {
            return Err(mistake("has no path inside the application's assets"));
        }
        let Some(assets) = &self.assets else {
            return Err(mistake(
                "does not exist, because the application ships none",
            ));
        };
        let opened = match Folder::at(assets) {
            Ok(folder) => folder.open_file(path),
            Err(error) => Err(Refusal::of(&error)),
        };
        let file = match opened {
            Ok(file) => file,
            Err(Refusal::NotFound) => return Err(mistake("does not exist")),
            Err(Refusal::NotAFile | Refusal::NotAFolder) => return Err(mistake("is no file")),
            Err(Refusal::IsLink) => return Err(mistake("is a link, which can lead elsewhere")),
            Err(Refusal::TooManyHandles) => return Ok(Err(Failure::TooManyHandles)),
            Err(_) => return Ok(Err(Failure::Unavailable)),
        };
        let name = path.rsplit('/').next().unwrap_or(path);
        let data = FileData::on_disk(name.to_owned(), mime(name), file);
        let data = data.map_err(|_| Failure::Unavailable);
        Ok(data.map(FileData::of_the_application))
    }

    /// The files that a later launch could open without asking. This may block.
    pub fn remembered(&self) -> Vec<Remembered> {
        let Some(place) = &self.place else {
            return Vec::new();
        };
        if !place.path(self.remembered.name).is_dir() {
            return Vec::new();
        }
        let Ok(folder) = self.remembered.open(place) else {
            return Vec::new();
        };
        let entries = folder.dir().entries().into_iter().flatten().flatten();
        let mut out: Vec<Remembered> = entries
            .filter_map(|entry| {
                let record = entry.file_name().into_string().ok()?;
                let path = read_record(&folder, &record).ok()?.path;
                let name = path.file_name()?.to_string_lossy().into_owned();
                Some(Remembered { record, name })
            })
            .collect();
        out.sort_by(|one, other| (&one.name, &one.record).cmp(&(&other.name, &other.record)));
        out
    }

    /// Forget a file for the person, whatever the application wants.
    pub fn forget(&self, file: &Remembered) {
        if let Some(place) = &self.place
            && let Ok(folder) = self.remembered.open(place)
        {
            let _ = folder.remove(&file.record);
        }
    }
}

fn not_opened(refusal: Refusal) -> Failure {
    match refusal {
        Refusal::NotFound => Failure::Missing,
        Refusal::TooManyHandles => Failure::TooManyHandles,
        _ => Failure::Unavailable,
    }
}

fn read_record(folder: &Folder, name: &str) -> Result<Record, Failure> {
    let file = folder.open_file(name).map_err(not_opened)?;
    let mut bytes = Vec::new();
    let read = file.take(MOST_RECORD).read_to_end(&mut bytes);
    read.map_err(|_| Failure::Unavailable)?;
    Record::decode(&bytes).ok_or(Failure::Unavailable)
}

/// Where a file of the person is, and what tells it from another one there.
struct Record {
    identity: [u64; 3],
    path: PathBuf,
}

impl Record {
    fn of(part: &Part) -> Result<Self, Failure> {
        let path = whereabouts(part).map_err(|nowhere| match nowhere {
            NotOpened::NotSaved => Failure::NotSaved,
            _ => Failure::Gone,
        })?;
        Ok(Self {
            identity: part.data.identity().ok_or(Failure::Gone)?,
            path,
        })
    }

    /// A byte for the form, three numbers and the path.
    fn encode(&self) -> Vec<u8> {
        let mut out = vec![1];
        for number in self.identity {
            out.extend(number.to_le_bytes());
        }
        out.extend(self.path.as_os_str().as_encoded_bytes());
        out
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        let mut reader = Reader::new(bytes);
        if reader.u8().ok()? != 1 {
            return None;
        }
        let mut number = || reader.u64().ok();
        let identity = [number()?, number()?, number()?];
        #[cfg(unix)]
        let path: &std::ffi::OsStr = std::os::unix::ffi::OsStrExt::from_bytes(reader.rest());
        #[cfg(not(unix))]
        let path = std::str::from_utf8(reader.rest()).ok()?;
        let path = PathBuf::from(path);
        path.is_absolute().then_some(Self { identity, path })
    }
}

/// The page's side.
pub struct Stored {
    keeper: Arc<Keeper>,
    outbox: Arc<Outbox>,
    open: Arc<Mutex<HashSet<u64>>>,
}

impl Stored {
    pub fn new(keeper: Arc<Keeper>, outbox: Arc<Outbox>) -> Self {
        Self {
            keeper,
            outbox,
            open: Arc::default(),
        }
    }
}

fn answer(id: u64, outcome: Outcome) -> Answer {
    match outcome {
        Ok(None) => Answer::last(id, DONE, Vec::new()),
        Ok(Some(data)) => file_answer(id, data),
        Err(failure) => Answer::last(id, FAILED, vec![failure as u8]),
    }
}

impl Service for Stored {
    fn request(&self, id: u64, call: PageCall) -> Result<(), String> {
        let mut body = Reader::new(&call.body);
        if call.kind >= 205 && !self.keeper.access.files() {
            self.outbox.send(Answer::last(id, NOT_GRANTED, Vec::new()));
            return Ok(());
        }
        let wanted = match call.kind {
            61 => {
                let (start, len) = (body.u64()?, body.u64()?);
                Wanted::Store(page_part(&call.handles, start, len)?)
            }
            62 => Wanted::Stored,
            63 => Wanted::Remove,
            205 => {
                let &[token] = &call.handles[..] else {
                    return Err("a request about a file brings one handle".into());
                };
                Wanted::Remember(page_file(token)?)
            }
            206 => Wanted::Remembered,
            207 => Wanted::Forget,
            _ => {
                let path = body.str()?;
                let data = self.keeper.asset(&path)?;
                self.outbox.send(answer(id, data.map(Some)));
                return Ok(());
            }
        };
        self.keeper.can_keep()?;
        let key = body.str()?;
        if !body.done() {
            return Err("a request about a stored file has bytes after its end".into());
        }
        lock(&self.open).insert(id);
        let (outbox, open) = (self.outbox.clone(), self.open.clone());
        self.keeper.ask(key, wanted, move |outcome| {
            if lock(&open).remove(&id) {
                outbox.send(answer(id, outcome));
            }
        });
        Ok(())
    }

    /// The work goes on. Only its answer is dropped.
    fn cancel(&self, id: u64) {
        lock(&self.open).remove(&id);
    }
}

// -- For jobs --

/// What a job has asked for and not waited for, and then what came of it.
enum Aside {
    Asked(String, Wanted),
    Asset(String),
    Came(Outcome),
    /// The application is wrong to ask, and the job ends.
    Mistake,
}

impl Keeper {
    pub fn job_store(&self, call: &Call<'_>, file: u64, start: u64, len: u64, key: Vec<u8>) -> u8 {
        match call.part(file, start, len) {
            Some(part) => aside(call, key, Wanted::Store(part)),
            None => {
                call.put_aside(Box::new(Aside::Came(Err(Failure::Unreadable))));
                0
            }
        }
    }

    pub fn job_stored(&self, call: &Call<'_>, key: Vec<u8>) -> u8 {
        aside(call, key, Wanted::Stored)
    }

    pub fn job_remove(&self, call: &Call<'_>, key: Vec<u8>) -> u8 {
        aside(call, key, Wanted::Remove)
    }

    pub fn job_asset(&self, call: &Call<'_>, path: Vec<u8>) -> u8 {
        let path = String::from_utf8_lossy(&path).into_owned();
        call.put_aside(Box::new(Aside::Asset(path)));
        0
    }

    /// Wait until what the job asked for is done.
    pub fn job_wait(self: &Arc<Self>, call: &Call<'_>) -> Result<u8, Stopped> {
        if call.is_preparing() {
            return Ok(NOT_IN_A_TASK);
        }
        let came = match call.take_aside::<Aside>() {
            Some(Aside::Asked(..)) if self.place.is_none() => {
                roc_gui_observe::notice(NAMELESS);
                Aside::Mistake
            }
            Some(Aside::Asked(key, wanted)) => {
                let slot = Arc::new(Mutex::new(None));
                let result = slot.clone();
                job::wait(None, |waker| {
                    self.ask(key, wanted, move |outcome| {
                        *lock(&slot) = Some(outcome);
                        waker.wake();
                    });
                })?;
                let outcome = lock(&result).take();
                Aside::Came(outcome.unwrap_or(Err(Failure::Unavailable)))
            }
            Some(Aside::Asset(path)) => {
                let keeper = self.clone();
                match blocking::run(move || keeper.asset(&path))? {
                    Ok(data) => Aside::Came(data.map(Some)),
                    Err(sentence) => {
                        roc_gui_observe::notice(&sentence);
                        Aside::Mistake
                    }
                }
            }
            Some(other) => other,
            None => return Ok(NOT_IN_A_TASK),
        };
        call.put_aside(Box::new(came));
        Ok(0)
    }

    /// The status of what came. A file goes behind the job's fresh handle.
    /// `None` ends the job.
    pub fn job_answer(&self, call: &Call<'_>, token: u64) -> Option<u8> {
        match call.take_aside::<Aside>()? {
            Aside::Came(Ok(None)) => Some(0),
            Aside::Came(Ok(Some(data))) => {
                let part = Part::whole(Arc::new(data));
                call.place(token, part).then_some(0)
            }
            Aside::Came(Err(failure)) => Some(failure as u8),
            Aside::Asked(..) | Aside::Asset(_) | Aside::Mistake => None,
        }
    }
}

fn aside(call: &Call<'_>, key: Vec<u8>, wanted: Wanted) -> u8 {
    let key = String::from_utf8_lossy(&key).into_owned();
    call.put_aside(Box::new(Aside::Asked(key, wanted)));
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::access::tests::table;
    use crate::given::tests::{give, given as made};
    use crate::tests::{Page, call, text, with_handles};
    use roc_gui_workers::handles::PageHandles;
    use std::rc::Rc;

    struct Kept {
        page: Page,
        #[cfg_attr(
            not(target_os = "linux"),
            expect(dead_code, reason = "a test of Linux reads it")
        )]
        keeper: Arc<Keeper>,
        place: Arc<Place>,
    }

    fn kept(grants: &[(u8, Vec<u8>)], assets: Option<PathBuf>) -> Kept {
        let page = Page::new();
        let place = Arc::new(Place::for_this_run().unwrap());
        let access = Arc::new(Access::decode(&table(grants)).unwrap());
        let keeper = Keeper::new(Some(place.clone()), assets, access, Arc::default());
        let stored = Stored::new(keeper.clone(), page.outbox.clone());
        page.add(&KINDS, Rc::new(stored));
        Kept {
            page,
            keeper,
            place,
        }
    }

    fn store(key: &str, bytes: &[u8]) -> PageCall {
        let range = [0u64.to_le_bytes(), (bytes.len() as u64).to_le_bytes()].concat();
        let body = [range, text(key)].concat();
        with_handles(61, body, give(made("x", bytes)))
    }

    fn bytes(handles: PageHandles) -> Vec<u8> {
        page_file(handles.give()[0]).unwrap().read().unwrap()
    }

    #[test]
    fn a_stored_file_comes_back_until_it_is_removed() {
        let Kept { page, place, .. } = kept(&[], None);
        assert_eq!(page.answer(1, call(62, text("a.txt"))).1, [6]);
        assert_eq!(page.answer(2, store("a.txt", b"one")).0, DONE);
        assert_eq!(page.answer(3, store("a.txt", b"two")).0, DONE);
        let (tag, body, handles) = page.answer(4, call(62, text("a.txt")));
        assert_eq!(tag, 41);
        let record = [
            3u64.to_le_bytes().to_vec(),
            text("a.txt"),
            text("text/plain"),
        ];
        assert_eq!(body, record.concat());
        assert_eq!(bytes(handles), b"two");
        assert_eq!(page.answer(5, call(63, text("a.txt"))).0, DONE);
        assert_eq!(page.answer(6, call(62, text("a.txt"))).1, [6]);
        // A key is never a path.
        assert_eq!(page.answer(7, store("../../a", b"x")).0, DONE);
        assert_eq!(std::fs::read_dir(place.path("files")).unwrap().count(), 1);
        assert_eq!(page.answer(8, store(&"k".repeat(86), b"")).1, [8]);
    }

    #[test]
    fn a_cancelled_store_is_still_stored() {
        let Kept { page, .. } = kept(&[], None);
        page.ask(1, store("a", b"one"));
        page.cancel(1);
        let (tag, _, handles) = page.answer(2, call(62, text("a")));
        assert_eq!(tag, 41);
        assert_eq!(bytes(handles), b"one");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_remembered_file_is_the_same_one_or_gone() {
        let Kept {
            page,
            keeper,
            place,
        } = kept(&[(7, Vec::new())], None);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("report.txt");
        std::fs::write(&path, "one").unwrap();
        let remember = |file: FileData| with_handles(205, text("last"), give(file));
        let open = || given::open(&path, Arc::default()).unwrap();
        assert_eq!(page.answer(1, remember(open())).0, DONE);
        assert_eq!(keeper.remembered()[0].name, "report.txt");
        // A change by the person's own program keeps it the same file.
        std::fs::write(&path, "changed").unwrap();
        let (tag, _, handles) = page.answer(2, call(206, text("last")));
        assert_eq!(tag, 41);
        assert_eq!(bytes(handles), b"changed");
        let get = |id| {
            let (tag, body, _) = page.answer(id, call(206, text("last")));
            (tag, body)
        };
        // Another file at the same place was not given.
        std::fs::write(dir.path().join("secret"), "s").unwrap();
        std::fs::rename(dir.path().join("secret"), &path).unwrap();
        assert_eq!(get(3), (FAILED, vec![9]));
        std::fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink("/etc/passwd", &path).unwrap();
        assert_eq!(get(4), (FAILED, vec![9]));
        // One that the application made is not the person's.
        assert_eq!(page.answer(5, remember(made("x", b"x"))).1, [10]);
        keeper.forget(&keeper.remembered()[0]);
        assert_eq!(get(6), (FAILED, vec![6]));
        std::fs::write(place.path("remembered").join("last"), b"\x01short").unwrap();
        assert_eq!(get(7), (FAILED, vec![3]));
    }

    #[test]
    fn an_application_without_an_identifier_keeps_nothing() {
        let access = Arc::new(Access::decode(&table(&[(7, Vec::new())])).unwrap());
        let keeper = Keeper::new(None, None, access, Arc::default());
        assert_eq!(keeper.remembered(), []);
        let stored = Stored::new(keeper, Page::new().outbox.clone());
        for kind in [62, 63, 206, 207] {
            let said = stored.request(1, call(kind, text("a"))).unwrap_err();
            assert!(said.contains(".with_id("), "{said}");
        }
    }

    #[test]
    fn remembering_needs_the_grant() {
        let Kept { page, .. } = kept(&[], None);
        for kind in [206, 207] {
            assert_eq!(page.answer(1, call(kind, text("a"))).0, NOT_GRANTED);
        }
    }

    #[test]
    fn assets_are_only_those_in_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("assets/data")).unwrap();
        std::fs::write(dir.path().join("assets/data/a.json"), "{}").unwrap();
        std::fs::write(dir.path().join("secret"), "s").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("../secret", dir.path().join("assets/link")).unwrap();
        let Kept { page, .. } = kept(&[], Some(dir.path().join("assets")));
        let (tag, _, handles) = page.answer(1, call(204, text("data/a.json")));
        assert_eq!(tag, 41);
        assert_eq!(bytes(handles), b"{}");
        for (id, bad) in (2..).zip(["../secret", "/etc/passwd", "link", "data", "none", ""]) {
            let error = page.try_ask(id, call(204, text(bad))).unwrap_err();
            assert!(error.starts_with("the asset"), "{bad}");
        }
    }
}
