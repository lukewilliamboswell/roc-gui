//! Files and folders that the person gives the application, and saving a file
//! where they choose.
//!
//! The person chooses in a dialog of the desktop. The application gets handles
//! to what they chose, and names, but no paths.

use crate::access::Access;
use crate::desk::{Choice, Desk, Task};
use crate::folders::{FOLDERS, HeldFolder};
use crate::lock;
pub use crate::page_files::KINDS;
use crate::page_files::{
    CANCELED, FAILED, Filter, MOST_ON_PAGE, NOT_GRANTED, PICK_FILES, PICK_FOLDER, PICKED_FILES,
    file_answer, mime, page_part, put_file,
};
use crate::place::{Folder, NotWritten, is_out_of_handles, open_chosen};
use roc_gui_wire::batch::Call;
use roc_gui_wire::reader::{Reader, put_str};
use roc_gui_workers::files::{FILES, FileData, Held, Part};
use roc_gui_workers::handles::PageHandles;
use roc_gui_workers::service::{Answer, Outbox, Service};
use std::collections::HashSet;
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

const PICKED_FOLDER: u16 = 76;

/// How much of a file is copied at a time.
const PIECE: u64 = 1 << 20;

/// Open a file that the person chose. It is readable until `withdrawn` is set.
/// This may block.
pub fn open(path: &Path, withdrawn: Arc<AtomicBool>) -> io::Result<FileData> {
    let file = open_chosen(path)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let data = FileData::on_disk(name.clone().into_owned(), mime(&name), file)?;
    Ok(data.given(path.to_owned(), withdrawn))
}

/// What the person gave in one pick, drop or paste.
#[derive(Debug, Default)]
pub struct Received {
    /// `count:u32 refused:u32` and a record for each handle.
    pub record: Vec<u8>,
    pub handles: PageHandles,
}

/// Open what the person gave, for a drop, a paste or a file button too. What
/// can't be read, what no filter takes and folders that nobody wants are only
/// counted. This may block.
pub fn receive(
    paths: &[PathBuf],
    filter: &Filter,
    takes_folders: bool,
    access: &Access,
) -> Received {
    let mut handles = PageHandles::default();
    let mut records = Vec::new();
    let mut refused = 0u32;
    for path in paths {
        let has_room = (handles.tokens().len() as u32) < MOST_ON_PAGE;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let is_given = if !access.files() || !has_room {
            false
        } else if path.is_dir() {
            takes_folders
                && Folder::at(path).is_ok_and(|folder| {
                    let folder = HeldFolder::new(folder, path.clone(), access);
                    let called = folder.name.clone();
                    let is_held = handles.mint(&FOLDERS, folder).is_ok();
                    if is_held {
                        put_str(&mut records, &called);
                    }
                    is_held
                })
        } else {
            filter.takes(&name)
                && open(path, access.files_withdrawn()).is_ok_and(|data| {
                    let mut record = Vec::new();
                    put_file(&mut record, &data);
                    let held = Held::File(Part::whole(Arc::new(data)));
                    let is_held = handles.mint(&FILES, held).is_ok();
                    if is_held {
                        records.append(&mut record);
                    }
                    is_held
                })
        };
        refused += u32::from(!is_given);
    }
    let mut record = (handles.tokens().len() as u32).to_le_bytes().to_vec();
    record.extend(refused.to_le_bytes());
    record.append(&mut records);
    Received { record, handles }
}

/// Write a part of a file to another one, a piece at a time.
pub(crate) fn copy(part: &Part, to: &mut File) -> Result<(), NotWritten> {
    let end = part.start + part.len;
    let mut at = part.start;
    // An empty part still says whether its file changed.
    loop {
        let len = PIECE.min(end - at);
        let piece = part.data.read(at, len);
        let piece = piece.map_err(|_| NotWritten::Unreadable)?;
        to.write_all(&piece)
            .map_err(|error| NotWritten::of(&error))?;
        at += len;
        if at == end {
            return Ok(());
        }
    }
}

pub struct Given {
    access: Arc<Access>,
    desk: Arc<dyn Desk>,
    outbox: Arc<Outbox>,
    /// Requests whose dialog may still be open.
    open: Arc<Mutex<HashSet<u64>>>,
    /// Keeps the end of the application waiting for a save.
    order: Arc<crate::order::Order>,
}

impl Given {
    pub fn new(
        access: Arc<Access>,
        desk: Arc<dyn Desk>,
        order: Arc<crate::order::Order>,
        outbox: Arc<Outbox>,
    ) -> Self {
        Self {
            access,
            desk,
            outbox,
            open: Arc::default(),
            order,
        }
    }

    /// Go on with what the person chose, unless the request was cancelled
    /// meanwhile. `then` may block.
    fn once_chosen(
        &self,
        id: u64,
        then: impl FnOnce(Vec<PathBuf>) -> Answer + Send + 'static,
    ) -> Box<dyn FnOnce(Choice) + Send> {
        lock(&self.open).insert(id);
        let (open, outbox, order) = (self.open.clone(), self.outbox.clone(), self.order.clone());
        Box::new(move |choice| {
            if !lock(&open).remove(&id) {
                return;
            }
            match choice {
                Choice::Chosen(paths) => {
                    order.submit(format!("chosen {id}"), move || outbox.send(then(paths)));
                }
                Choice::Canceled => outbox.send(Answer::last(id, CANCELED, Vec::new())),
                Choice::Unavailable => outbox.send(Answer::last(id, FAILED, vec![3])),
            }
        })
    }

    fn pick_files(&self, id: u64, call: &Call) -> Result<(), String> {
        let mut body = Reader::new(&call.body);
        let multiple = body.u8()? == 1;
        let filter = Filter::parse(body.string()?)?;
        if !body.done() {
            return Err("a pick of files has bytes after its end".into());
        }
        let access = self.access.clone();
        let done = self.once_chosen(id, move |mut paths| {
            if !multiple {
                paths.truncate(1);
            }
            let Received { record, handles } = receive(&paths, &filter, false, &access);
            Answer {
                handles,
                ..Answer::last(id, PICKED_FILES, record)
            }
        });
        self.desk.perform(Task::PickFiles { multiple, done });
        Ok(())
    }

    fn pick_folder(&self, id: u64) {
        let access = self.access.clone();
        let done = self.once_chosen(id, move |paths| {
            let failed = |code| Answer::last(id, FAILED, vec![code]);
            let Some(path) = paths.first() else {
                return failed(3);
            };
            match Folder::at(path) {
                Ok(folder) => {
                    let folder = HeldFolder::new(folder, path.clone(), &access);
                    let mut body = Vec::new();
                    put_str(&mut body, &folder.name);
                    let mut answer = Answer::last(id, PICKED_FOLDER, body);
                    match answer.handles.mint(&FOLDERS, folder) {
                        Ok(()) => answer,
                        Err(_) => failed(7),
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::PermissionDenied => failed(9),
                Err(error) if is_out_of_handles(&error) => failed(7),
                Err(_) => failed(3),
            }
        });
        self.desk.perform(Task::PickFolder { done });
    }

    fn save(&self, id: u64, call: &Call) -> Result<(), String> {
        let mut body = Reader::new(&call.body);
        let (start, len) = (body.u64()?, body.u64()?);
        let name = body.str()?;
        if !is_name(&name) {
            return Err("a save proposes what is no file name".into());
        }
        let part = page_part(&call.handles, start, len)?;
        let withdrawn = self.access.files_withdrawn();
        let done = self.once_chosen(id, move |paths| {
            let failed = |code| Answer::last(id, FAILED, vec![code]);
            let Some(path) = paths.first() else {
                return failed(3);
            };
            match save(&part, path) {
                Ok(path) => match open(&path, withdrawn) {
                    Ok(data) => file_answer(id, data),
                    Err(_) => failed(3),
                },
                Err(NotWritten::Unreadable) => failed(1),
                Err(NotWritten::DiskFull) => failed(5),
                Err(NotWritten::TooManyHandles) => failed(7),
                Err(NotWritten::NotPermitted) => failed(9),
                Err(NotWritten::Unavailable) => failed(3),
            }
        });
        self.desk.perform(Task::PickPlace { name, done });
        Ok(())
    }
}

/// Whether a name can be a file's on some computer. `is_file_name` in
/// `platform/FileInternal.roc` is the same rule.
fn is_name(name: &str) -> bool {
    let is_place = ["", ".", ".."].contains(&name);
    !is_place && name.len() <= 255 && !name.contains(['/', '\0'])
}

/// Save a copy where the person chose. Where a link is, the file behind it is
/// replaced, as they see that one.
fn save(part: &Part, path: &Path) -> Result<PathBuf, NotWritten> {
    let failed = |error: io::Error| NotWritten::of(&error);
    let path = path.canonicalize().unwrap_or_else(|_| path.to_owned());
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(NotWritten::Unavailable);
    };
    let name = name.to_str().ok_or(NotWritten::Unavailable)?;
    if path.is_dir() {
        return Err(NotWritten::NotPermitted);
    }
    let folder = Folder::at(folder).map_err(failed)?;
    folder.write(name, |file| copy(part, file))?;
    Ok(path)
}

impl Service for Given {
    fn request(&self, id: u64, call: Call) -> Result<(), String> {
        if !self.access.files() {
            self.outbox.send(Answer::last(id, NOT_GRANTED, Vec::new()));
            return Ok(());
        }
        match call.kind {
            PICK_FILES => self.pick_files(id, &call),
            PICK_FOLDER => {
                self.pick_folder(id);
                Ok(())
            }
            _ => self.save(id, &call),
        }
    }

    /// The dialog stays until the person closes it, and what they choose is
    /// left alone.
    fn cancel(&self, id: u64) {
        lock(&self.open).remove(&id);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::access::tests::table;
    use crate::desk::{Asked, Hands};
    use crate::page_files::{FILE, page_file};
    use crate::tests::{Page, call, text, with_handles};
    use std::rc::Rc;

    /// A file that the application made.
    pub(crate) fn given(name: &str, bytes: &[u8]) -> FileData {
        FileData::in_memory(name.into(), mime(name), bytes.to_vec())
    }

    /// Give the page a file. The handle stays open.
    pub(crate) fn give(data: FileData) -> Vec<u64> {
        let mut handles = PageHandles::default();
        let held = Held::File(Part::whole(Arc::new(data)));
        handles.mint(&FILES, held).unwrap();
        handles.give()
    }

    fn page(grants: &[(u8, Vec<u8>)]) -> (Page, Arc<Hands>, Arc<Access>) {
        let page = Page::new();
        let hands = Hands::new();
        let access = Arc::new(Access::decode(&table(grants)).unwrap());
        let outbox = page.outbox.clone();
        let given = Given::new(access.clone(), hands.clone(), Arc::default(), outbox);
        page.add(&KINDS, Rc::new(given));
        (page, hands, access)
    }

    fn pick(multiple: bool, filters: &str) -> Call {
        call(59, [vec![u8::from(multiple)], text(filters)].concat())
    }

    #[test]
    fn nothing_opens_without_the_grant() {
        let (page, hands, _) = page(&[]);
        assert_eq!(page.answer(1, pick(false, "")).0, NOT_GRANTED);
        assert_eq!(page.answer(2, call(60, Vec::new())).0, NOT_GRANTED);
        assert!(!hands.is_asked());
    }

    #[test]
    fn chosen_files_arrive_and_the_rest_is_counted() {
        let (page, hands, access) = page(&[(7, Vec::new())]);
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name);
        std::fs::write(path("a.CSV"), "1,2").unwrap();
        std::fs::write(path("b.txt"), "b").unwrap();
        std::fs::create_dir(path("c.csv")).unwrap();
        page.ask(1, pick(true, ".csv\nimage"));
        let all = ["a.CSV", "b.txt", "c.csv", "none.csv"].map(path).to_vec();
        assert!(hands.answer(Asked::Folder, Choice::Canceled).is_err());
        hands.answer(Asked::Files, Choice::Chosen(all)).unwrap();
        let answer = page.wait().pop().unwrap();
        assert_eq!(answer.tag, 75);
        let mut wanted = [1u32.to_le_bytes(), 3u32.to_le_bytes()].concat();
        wanted.extend(3u64.to_le_bytes());
        wanted.extend([text("a.CSV"), text("text/csv")].concat());
        assert_eq!(answer.body, wanted);
        let token = answer.handles.give()[0];
        let part = page_file(token).unwrap();
        assert_eq!(part.read().unwrap(), b"1,2");
        // What the person takes back can't be read any more.
        access.withdraw(crate::access::Feature::Files);
        assert!(part.read().is_err());
    }

    #[test]
    fn a_cancelled_request_gets_nothing() {
        let (page, hands, _) = page(&[(7, Vec::new())]);
        page.ask(1, pick(false, ""));
        page.cancel(1);
        hands.answer(Asked::Files, Choice::Canceled).unwrap();
        page.ask(2, pick(false, ""));
        hands.answer(Asked::Files, Choice::Canceled).unwrap();
        let answer = page.wait().pop().unwrap();
        assert_eq!((answer.id, answer.tag), (2, CANCELED));
        page.ask(3, call(60, Vec::new()));
        hands.answer(Asked::Folder, Choice::Unavailable).unwrap();
        assert_eq!(page.wait().pop().unwrap().body, [3]);
    }

    #[test]
    fn a_save_goes_where_the_person_says() {
        let (page, hands, _) = page(&[(7, Vec::new())]);
        let dir = tempfile::tempdir().unwrap();
        let body = |start: u64, len: u64, name: &str| {
            [&start.to_le_bytes()[..], &len.to_le_bytes(), &text(name)].concat()
        };
        let file = || give(given("x", b"0123456789"));
        let target = dir.path().join("out.txt");
        std::fs::write(&target, "old").unwrap();
        page.ask(1, with_handles(65, body(2, 3, "out.txt"), file()));
        let chosen = Choice::Chosen(vec![target.clone()]);
        hands.answer(Asked::Place, chosen).unwrap();
        let answer = page.wait().pop().unwrap();
        assert_eq!(answer.tag, FILE);
        assert_eq!(std::fs::read(&target).unwrap(), b"234");
        for name in ["a:b", "a\\b", "a\nb"] {
            page.ask(6, with_handles(65, body(0, 1, name), file()));
            hands.answer(Asked::Place, Choice::Canceled).unwrap();
            assert_eq!(page.wait().pop().unwrap().tag, CANCELED);
        }
        for name in ["", ".", "..", "a/b", "a\0b", &"a".repeat(256)] {
            assert!(
                page.try_ask(2, with_handles(65, body(0, 1, name), file()))
                    .is_err()
            );
        }
        assert!(
            page.try_ask(3, with_handles(65, body(9, 2, "a"), file()))
                .is_err()
        );
        assert!(
            page.try_ask(4, with_handles(65, body(0, 1, "a"), vec![77]))
                .is_err()
        );
        page.ask(5, with_handles(65, body(0, 1, "a"), file()));
        let nowhere = Choice::Chosen(vec![dir.path().join("none/a")]);
        hands.answer(Asked::Place, nowhere).unwrap();
        assert_eq!(page.wait().pop().unwrap().tag, FAILED);
    }

    #[test]
    fn filters_look_at_names() {
        let takes = |lines, name| Filter::parse(lines).unwrap().takes(name);
        assert!(takes("", "anything"));
        assert!(takes(".csv", "a.CSV") && !takes(".csv", ".csv") && !takes(".csv", "csv"));
        assert!(takes("audio", "a.mp3") && takes("video", "a.mp4") && takes("image", "a.PNG"));
        assert!(!takes("image", "a.mp3"));
        assert!(Filter::parse("pictures").is_err() && Filter::parse(".").is_err());
    }
}
