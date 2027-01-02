//! What a job does with a folder that the person gave: list it, and open what
//! is inside.
//!
//! The numbers and bytes of the answers are read by `platform/FolderInternal.roc`.

use crate::access::Access;
use crate::lock;
use crate::page_files::{mime, put_file};
use crate::place::{Folder, Refusal, is_out_of_handles};
use cap_std::fs::{DirEntry, ReadDir};
use roc_gui_wire::reader::put_str;
use roc_gui_workers::blocking;
use roc_gui_workers::calls::{Call, NOT_IN_A_TASK, done};
use roc_gui_workers::files::{FILES, FileData, Held, Part, identity};
use roc_gui_workers::handles::slot::{Destroy, KindSpec, Sharing};
use roc_gui_workers::handles::table::KindTable;
use roc_gui_workers::handles::token::{Kind, Token};
use roc_gui_workers::handles::{exclusive, register};
use roc_gui_workers::job::Stopped;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

/// Folders that the application holds, and listings of all its jobs.
const MOST: u32 = 256;
const MOST_LISTINGS_IN_A_JOB: u32 = 16;

/// Entries in one piece of a listing.
const PIECE: usize = 256;

const INVALID_PATH: u8 = 180;
const NOT_PERMITTED: u8 = 185;
const TOO_MANY: u8 = 186;
const UNAVAILABLE: u8 = 187;
const ALREADY_READ: u8 = 188;
const NOT_LISTABLE: u8 = 189;
const END: u8 = 190;

pub static FOLDERS: LazyLock<Arc<KindTable<HeldFolder>>> = LazyLock::new(|| {
    register(KindSpec {
        kind: Kind(89),
        global_cap: MOST,
        per_owner_cap: MOST,
        sharing: Sharing::Shared,
    })
});

static LISTINGS: LazyLock<Arc<KindTable<Handle>>> =
    LazyLock::new(|| register(exclusive(90, MOST, MOST_LISTINGS_IN_A_JOB)));

/// Make the kinds of handles known before a token of them can come.
pub(crate) fn register_kinds() {
    LazyLock::force(&FOLDERS);
    LazyLock::force(&LISTINGS);
}

/// A folder that the person gave, or one inside it.
#[derive(Clone, Debug)]
pub struct HeldFolder {
    folder: Arc<Folder>,
    pub name: String,
    /// Where it was when the person gave it.
    place: PathBuf,
    withdrawn: Arc<AtomicBool>,
}

impl HeldFolder {
    pub fn new(folder: Folder, place: PathBuf, access: &Access) -> Self {
        let name = place.file_name().unwrap_or(place.as_os_str());
        Self {
            folder: Arc::new(folder),
            name: name.to_string_lossy().into_owned(),
            withdrawn: access.files_withdrawn(),
            place,
        }
    }

    /// Where it was when the person gave it, and what tells it from another
    /// folder there.
    pub(crate) fn whereabouts(&self) -> std::io::Result<(PathBuf, [u64; 3])> {
        let folder = self.folder.dir().try_clone()?.into_std_file();
        Ok((self.place.clone(), identity(&folder)?))
    }

    pub(crate) fn withdrawn(&self) -> &Arc<AtomicBool> {
        &self.withdrawn
    }
}

impl Destroy for HeldFolder {
    fn destroy(self: Box<Self>) {}

    fn share(&self) -> Option<Self> {
        Some(self.clone())
    }
}

/// The listing itself is shared with the thread that reads on.
struct Handle(Arc<Mutex<Listing>>);

impl Destroy for Handle {
    fn destroy(self: Box<Self>) {}
}

struct Listing {
    entries: ReadDir,
    lists_hidden: bool,
    /// The number of the next piece.
    next: u64,
}

fn refused(refusal: Refusal) -> u8 {
    match refusal {
        Refusal::InvalidPath => INVALID_PATH,
        Refusal::NotFound => 181,
        Refusal::IsLink => 182,
        Refusal::NotAFile => 183,
        Refusal::NotAFolder => 184,
        Refusal::NotPermitted => NOT_PERMITTED,
        Refusal::TooManyHandles => TOO_MANY,
        Refusal::Unavailable => UNAVAILABLE,
    }
}

/// The folder behind a job's handle, or a status.
fn held(call: &Call<'_>, token: u64) -> Result<HeldFolder, u8> {
    let folder = FOLDERS.with(Token(token), &call.owned(), |held| held.clone());
    let folder = folder.map_err(|_| UNAVAILABLE)?;
    if folder.withdrawn.load(Ordering::Relaxed) {
        return Err(NOT_PERMITTED);
    }
    Ok(folder)
}

enum Opened {
    File(FileData),
    Folder(HeldFolder),
}

/// Open what a path in the folder names. The request is 0 for a file or 1 for
/// a folder, and the path.
pub fn open(call: &Call<'_>, token: u64, request: &[u8]) -> Result<Vec<u8>, Stopped> {
    if call.is_preparing() {
        return Ok(vec![NOT_IN_A_TASK]);
    }
    let folder = match held(call, token) {
        Ok(folder) => folder,
        Err(status) => return Ok(vec![status]),
    };
    let Some((&form, path)) = request.split_first() else {
        return Ok(vec![INVALID_PATH]);
    };
    let Ok(path) = String::from_utf8(path.to_vec()) else {
        return Ok(vec![INVALID_PATH]);
    };
    let opened = blocking::run(move || open_in(&folder, &path, form == 1))?;
    let mut record = Vec::new();
    let token = match opened {
        Err(refusal) => return Ok(vec![refused(refusal)]),
        Ok(Opened::File(data)) => {
            put_file(&mut record, &data);
            call.open_handle(&FILES, Held::File(Part::whole(Arc::new(data))))
        }
        Ok(Opened::Folder(folder)) => {
            put_str(&mut record, &folder.name);
            call.open_handle(&FOLDERS, folder)
        }
    };
    Ok(with_token(token, &record))
}

/// The answer that is a handle and what stands behind it.
fn with_token(token: Option<Token>, rest: &[u8]) -> Vec<u8> {
    match token {
        Some(token) => done(&[&token.0.to_le_bytes()[..], rest].concat()),
        None => vec![TOO_MANY],
    }
}

fn open_in(held: &HeldFolder, path: &str, is_folder: bool) -> Result<Opened, Refusal> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let place = held.place.join(path);
    if is_folder {
        return Ok(Opened::Folder(HeldFolder {
            folder: Arc::new(held.folder.open_folder(path)?),
            name: name.to_owned(),
            place,
            withdrawn: held.withdrawn.clone(),
        }));
    }
    let file = held.folder.open_file(path)?;
    let data = FileData::on_disk(name.to_owned(), mime(name), file);
    let data = data.map_err(|error| Refusal::of(&error))?;
    Ok(Opened::File(data.given(place, held.withdrawn.clone())))
}

/// Start a listing, and answer with its handle and the first piece.
pub fn entries(call: &Call<'_>, token: u64, lists_hidden: bool) -> Result<Vec<u8>, Stopped> {
    if call.is_preparing() {
        return Ok(vec![NOT_IN_A_TASK]);
    }
    let folder = match held(call, token) {
        Ok(folder) => folder,
        Err(status) => return Ok(vec![status]),
    };
    let started = blocking::run(move || {
        let mut listing = Listing::of(&folder.folder, lists_hidden)?;
        let piece = listing.piece()?;
        Ok((listing, piece))
    })?;
    let (listing, piece) = match started {
        Ok(started) => started,
        Err(status) => return Ok(vec![status]),
    };
    let handle = Handle(Arc::new(Mutex::new(listing)));
    Ok(with_token(call.open_handle(&LISTINGS, handle), &piece))
}

/// The piece with this number. Each comes once.
pub fn more(call: &Call<'_>, token: u64, number: u64) -> Result<Vec<u8>, Stopped> {
    let listing = LISTINGS.with(Token(token), &call.owned(), |handle| handle.0.clone());
    let Ok(listing) = listing else {
        return Ok(vec![UNAVAILABLE]);
    };
    blocking::run(move || {
        let mut listing = lock(&listing);
        if listing.next != number {
            return vec![ALREADY_READ];
        }
        match listing.piece() {
            Ok(piece) => done(&piece),
            Err(status) => vec![status],
        }
    })
}

impl Listing {
    fn of(folder: &Folder, lists_hidden: bool) -> Result<Self, u8> {
        let entries = folder.dir().entries();
        let entries = entries.map_err(|error| match error.kind() {
            std::io::ErrorKind::Unsupported => NOT_LISTABLE,
            _ => refused(Refusal::of(&error)),
        })?;
        Ok(Self {
            entries,
            lists_hidden,
            next: 0,
        })
    }

    /// `unreadable:u32 hidden:u32 count:u32` and the entries, or a status.
    fn piece(&mut self) -> Result<Vec<u8>, u8> {
        self.next += 1;
        let (mut unreadable, mut hidden, mut count) = (0u32, 0u32, 0usize);
        let mut list = Vec::new();
        while count < PIECE {
            let entry = match self.entries.next() {
                None => break,
                Some(Ok(entry)) => entry,
                Some(Err(error)) if is_out_of_handles(&error) => return Err(TOO_MANY),
                // The disk can't go on after this.
                Some(Err(error)) => return Err(refused(Refusal::of(&error))),
            };
            let name = entry.file_name().into_string();
            let is_hidden = name.as_ref().is_ok_and(|name| name.starts_with('.'));
            if is_hidden && !self.lists_hidden {
                hidden += 1;
                continue;
            }
            match (name, facts(&entry)) {
                (Ok(name), Some((kind, size))) => {
                    count += 1;
                    put_str(&mut list, &name);
                    list.extend([kind, u8::from(is_hidden)]);
                    if kind == 0 {
                        list.extend(size.to_le_bytes());
                    }
                }
                _ => unreadable += 1,
            }
        }
        if count == 0 && unreadable == 0 && hidden == 0 {
            return Err(END);
        }
        let mut piece = Vec::with_capacity(12 + list.len());
        for number in [unreadable, hidden, count as u32] {
            piece.extend(number.to_le_bytes());
        }
        piece.append(&mut list);
        Ok(piece)
    }
}

/// The kind of an entry and the size of a file. Links are not followed.
fn facts(entry: &DirEntry) -> Option<(u8, u64)> {
    let facts = entry.metadata().ok()?;
    Some(if facts.is_symlink() {
        (2, 0)
    } else if facts.is_dir() {
        (1, 0)
    } else if facts.is_file() {
        (0, facts.len())
    } else {
        (3, 0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::access::tests::table;
    use std::path::Path;

    fn listing(path: &Path, lists_hidden: bool) -> Listing {
        Listing::of(&Folder::at(path).unwrap(), lists_hidden).unwrap()
    }

    fn counts(piece: &[u8]) -> [u32; 3] {
        std::array::from_fn(|at| u32::from_le_bytes(piece[at * 4..at * 4 + 4].try_into().unwrap()))
    }

    #[test]
    fn a_listing_comes_in_pieces_and_then_ends() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(listing(dir.path(), false).piece(), Err(END));
        for number in 0..300 {
            std::fs::write(dir.path().join(format!("f{number}")), "").unwrap();
        }
        std::fs::write(dir.path().join(".h"), "").unwrap();
        let mut list = listing(dir.path(), false);
        let (one, two) = (list.piece().unwrap(), list.piece().unwrap());
        assert_eq!((counts(&one)[2], counts(&two)[2]), (256, 44));
        assert_eq!(counts(&one)[1] + counts(&two)[1], 1);
        assert_eq!(list.piece(), Err(END));
        let mut list = listing(dir.path(), true);
        let (one, two) = (list.piece().unwrap(), list.piece().unwrap());
        assert_eq!(counts(&one)[2] + counts(&two)[2], 301);
    }

    #[cfg(unix)]
    #[test]
    fn entries_say_what_they_are() {
        let dir = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink("/etc", dir.path().join("l")).unwrap();
        let piece = listing(dir.path(), false).piece().unwrap();
        assert_eq!(piece[12..], [1, 0, 0, 0, b'l', 2, 0]);
    }

    // macOS makes no file whose name isn't UTF-8.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_name_that_is_not_text_is_counted_and_left_out() {
        use std::os::unix::ffi::OsStrExt;
        let odd = tempfile::tempdir().unwrap();
        std::fs::write(odd.path().join(std::ffi::OsStr::from_bytes(b"\xff")), "").unwrap();
        let piece = listing(odd.path(), false).piece().unwrap();
        assert_eq!(counts(&piece), [1, 0, 0]);
    }

    #[test]
    fn what_is_inside_opens_with_the_leave_of_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("in")).unwrap();
        std::fs::write(dir.path().join("in/a.txt"), "abc").unwrap();
        let access = Access::decode(&table(&[(7, Vec::new())])).unwrap();
        let folder = Folder::at(dir.path()).unwrap();
        let held = HeldFolder::new(folder, dir.path().to_owned(), &access);
        let Ok(Opened::Folder(inside)) = open_in(&held, "in", true) else {
            panic!("the folder opens");
        };
        let Ok(Opened::File(file)) = open_in(&inside, "a.txt", false) else {
            panic!("the file opens");
        };
        assert_eq!((file.name.as_str(), file.size), ("a.txt", 3));
        assert!(file.read(0, 3).is_ok());
        access.withdraw(crate::access::Feature::Files);
        assert!(file.read(0, 3).is_err());
        assert!(inside.withdrawn.load(Ordering::Relaxed));
        assert!(matches!(
            open_in(&held, "in/../..", true),
            Err(Refusal::InvalidPath)
        ));
    }
}
