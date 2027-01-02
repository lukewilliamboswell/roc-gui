//! The files that the page and its jobs hold.
//!
//! A file never changes for its holders. One on the disk is open from the
//! start, and a read fails once its size or time of change differs. One that a
//! job built is in memory.

use crate::handles;
use roc_gui_handles::slot::{Destroy, KindSpec, Sharing};
use roc_gui_handles::table::KindTable;
use roc_gui_handles::token::Kind;
use std::any::Any;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::SystemTime;

pub const KIND: Kind = Kind(1);

/// Every handle that has a file, a builder or nothing yet behind it.
pub static FILES: LazyLock<Arc<KindTable<Held>>> = LazyLock::new(|| {
    handles::register(KindSpec {
        kind: KIND,
        global_cap: 65_536,
        per_owner_cap: 4_096,
        sharing: Sharing::Shared,
    })
});

#[derive(Debug)]
pub struct FileData {
    pub name: String,
    /// Empty when nobody knows it.
    pub mime: String,
    pub size: u64,
    /// The application made or keeps it, so the person has no such file.
    pub is_own: bool,
    /// Where it was when the person gave it.
    place: Option<PathBuf>,
    /// The person takes back what they gave when this is set.
    withdrawn: Option<Arc<AtomicBool>>,
    body: Body,
}

#[derive(Debug)]
enum Body {
    Disk {
        file: File,
        changed: SystemTime,
    },
    Memory(Vec<u8>),
    /// Only the host that made it can read it, and not at once.
    Elsewhere(Arc<dyn Any + Send + Sync>),
}

impl FileData {
    /// A file on the disk. This may block.
    pub fn on_disk(name: String, mime: String, file: File) -> io::Result<Self> {
        let facts = file.metadata()?;
        if !facts.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "it is no ordinary file",
            ));
        }
        Ok(Self {
            name,
            mime,
            size: facts.len(),
            is_own: false,
            place: None,
            withdrawn: None,
            body: Body::Disk {
                changed: facts.modified()?,
                file,
            },
        })
    }

    pub fn in_memory(name: String, mime: String, bytes: Vec<u8>) -> Self {
        Self {
            name,
            mime,
            size: bytes.len() as u64,
            is_own: true,
            place: None,
            withdrawn: None,
            body: Body::Memory(bytes),
        }
    }

    /// A file that the host itself keeps as `body`.
    pub fn elsewhere(
        name: String,
        mime: String,
        size: u64,
        body: Arc<dyn Any + Send + Sync>,
    ) -> Self {
        Self {
            name,
            mime,
            size,
            is_own: false,
            place: None,
            withdrawn: None,
            body: Body::Elsewhere(body),
        }
    }

    /// What [`FileData::elsewhere`] was given.
    pub fn body(&self) -> Option<&(dyn Any + Send + Sync)> {
        match &self.body {
            Body::Elsewhere(body) => Some(&**body),
            _ => None,
        }
    }

    /// The file as one that the application itself keeps.
    pub fn of_the_application(self) -> Self {
        Self {
            is_own: true,
            ..self
        }
    }

    /// The file as one that the person gave at `place`, readable until they take
    /// it back.
    pub fn given(self, place: PathBuf, withdrawn: Arc<AtomicBool>) -> Self {
        Self {
            place: Some(place),
            withdrawn: Some(withdrawn),
            ..self
        }
    }

    /// Where the file is now, if it is on the disk and has not changed. This
    /// may block.
    pub fn path(&self) -> Option<PathBuf> {
        if self.is_withdrawn() {
            return None;
        }
        let Body::Disk { file, changed } = &self.body else {
            return None;
        };
        let path = whereabouts(file).or_else(|| self.place.clone())?;
        let own = file.metadata().ok()?;
        // Another file may have that name since.
        let is_same = identity_at(&path).ok()? == identity(file).ok()?;
        let is_unchanged = own.len() == self.size && own.modified().ok()? == *changed;
        (is_same && is_unchanged).then_some(path)
    }

    /// Whether the person took back what they gave.
    pub fn is_withdrawn(&self) -> bool {
        let withdrawn = self.withdrawn.as_ref();
        withdrawn.is_some_and(|withdrawn| withdrawn.load(Ordering::Relaxed))
    }

    /// What tells this file from others on the disk.
    pub fn identity(&self) -> Option<[u64; 3]> {
        match &self.body {
            Body::Disk { file, .. } => identity(file).ok(),
            Body::Memory(_) | Body::Elsewhere(_) => None,
        }
    }

    /// Whether reading never waits for a disk.
    pub fn is_in_memory(&self) -> bool {
        matches!(self.body, Body::Memory(_))
    }

    /// Exactly the `len` bytes at `start`. This may block.
    pub fn read(&self, start: u64, len: u64) -> io::Result<Vec<u8>> {
        let withdrawn = |flag: &Arc<AtomicBool>| flag.load(Ordering::Relaxed);
        if self.withdrawn.as_ref().is_some_and(withdrawn) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let changed = || io::Error::other("the file has changed");
        let end = start.checked_add(len).filter(|&end| end <= self.size);
        let end = end.ok_or_else(changed)?;
        let size = usize::try_from(len).map_err(|_| io::ErrorKind::OutOfMemory)?;
        match &self.body {
            Body::Memory(bytes) => Ok(bytes[start as usize..end as usize].to_vec()),
            Body::Elsewhere(_) => Err(io::ErrorKind::Unsupported.into()),
            Body::Disk { file, changed: at } => {
                let mut bytes = Vec::new();
                bytes
                    .try_reserve_exact(size)
                    .map_err(|_| io::ErrorKind::OutOfMemory)?;
                bytes.resize(size, 0);
                read_at(file, &mut bytes, start)?;
                let facts = file.metadata()?;
                if facts.len() != self.size || facts.modified()? != *at {
                    return Err(changed());
                }
                Ok(bytes)
            }
        }
    }
}

/// Where an open file is, also after it was renamed, if the system says so.
#[cfg(target_os = "linux")]
fn whereabouts(file: &File) -> Option<PathBuf> {
    use std::os::fd::AsRawFd;
    std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd())).ok()
}

#[cfg(not(target_os = "linux"))]
fn whereabouts(_: &File) -> Option<PathBuf> {
    None
}

/// What tells an open file or folder from another that has its name later.
pub fn identity(file: &File) -> io::Result<[u64; 3]> {
    #[cfg(windows)]
    return windows::identity(file);
    #[cfg(not(windows))]
    Ok(of_facts(&file.metadata()?))
}

/// The same for what has this name now.
pub fn identity_at(path: &Path) -> io::Result<[u64; 3]> {
    #[cfg(windows)]
    return windows::identity(&windows::look_at(path)?);
    #[cfg(not(windows))]
    Ok(of_facts(&std::fs::metadata(path)?))
}

/// The number of a deleted file is used again, so its age counts too. Zero is
/// for a disk that keeps none.
#[cfg(not(windows))]
fn of_facts(facts: &std::fs::Metadata) -> [u64; 3] {
    let created = facts.created().ok();
    let since = created.and_then(|at| at.duration_since(SystemTime::UNIX_EPOCH).ok());
    let created = since.map_or(0, |since| since.as_nanos() as u64);
    #[cfg(unix)]
    let numbers = {
        use std::os::unix::fs::MetadataExt;
        [facts.dev(), facts.ino(), created]
    };
    #[cfg(not(unix))]
    let numbers = [0, 0, created];
    numbers
}

#[cfg(windows)]
mod windows {
    use std::fs::File;
    use std::io;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use std::path::Path;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, GetFileInformationByHandle,
    };

    /// The serial number of the volume, the number of the file there, and its
    /// age. A new file with the name of a deleted one gets the age of that for a
    /// while, so the age alone tells nothing.
    pub(super) fn identity(file: &File) -> io::Result<[u64; 3]> {
        let mut facts = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: the handle is open for this call, and the facts are ours.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut facts) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let whole = |high: u32, low: u32| u64::from(high) << 32 | u64::from(low);
        let created = facts.ftCreationTime;
        Ok([
            facts.dwVolumeSerialNumber.into(),
            whole(facts.nFileIndexHigh, facts.nFileIndexLow),
            whole(created.dwHighDateTime, created.dwLowDateTime),
        ])
    }

    /// Open a file or a folder without a right to its contents.
    pub(super) fn look_at(path: &Path) -> io::Result<File> {
        let mut options = File::options();
        // Without the flag, a folder does not open.
        options
            .access_mode(0)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)
    }
}

#[cfg(unix)]
fn read_at(file: &File, bytes: &mut [u8], start: u64) -> io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(file, bytes, start)
}

#[cfg(windows)]
fn read_at(file: &File, mut bytes: &mut [u8], mut start: u64) -> io::Result<()> {
    while !bytes.is_empty() {
        let count = std::os::windows::fs::FileExt::seek_read(file, bytes, start)?;
        if count == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        bytes = &mut bytes[count..];
        start += count as u64;
    }
    Ok(())
}

#[cfg(not(any(unix, windows)))]
fn read_at(_: &File, _: &mut [u8], _: u64) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// A file as one holder has it. A job that was sent a part of a file can't
/// read the rest.
#[derive(Clone, Debug)]
pub struct Part {
    pub data: Arc<FileData>,
    pub start: u64,
    pub len: u64,
}

impl Part {
    pub fn whole(data: Arc<FileData>) -> Self {
        Self {
            start: 0,
            len: data.size,
            data,
        }
    }

    /// The part at `start`, an offset in the whole file, if this one has it.
    pub fn part(&self, start: u64, len: u64) -> Option<Self> {
        let end = start.checked_add(len)?;
        (start >= self.start && end <= self.start + self.len).then(|| Self {
            data: self.data.clone(),
            start,
            len,
        })
    }

    /// Exactly its bytes. This may block.
    pub fn read(&self) -> io::Result<Vec<u8>> {
        self.data.read(self.start, self.len)
    }
}

impl PartialEq for Part {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.data, &other.data) && self.start == other.start && self.len == other.len
    }
}

/// What a handle of this kind has behind it.
#[derive(Debug)]
pub enum Held {
    /// A fresh handle.
    Nothing,
    Builder(Builder),
    File(Part),
}

#[derive(Debug)]
pub struct Builder {
    pub name: String,
    pub mime: String,
    pub bytes: Vec<u8>,
    /// The job that opened it. Nobody else may go on.
    pub opener: u64,
}

impl Held {
    pub fn file(&self) -> Option<&Part> {
        match self {
            Self::File(part) => Some(part),
            _ => None,
        }
    }
}

impl Destroy for Held {
    fn destroy(self: Box<Self>) {}

    /// Only a file is passed on. A second holder of anything else has nothing.
    fn share(&self) -> Option<Self> {
        Some(match self {
            Self::File(part) => Self::File(part.clone()),
            Self::Nothing | Self::Builder(_) => Self::Nothing,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn a_file_that_changes_is_unreadable() {
        let path = std::env::temp_dir().join(format!("roc-gui-file-{}", std::process::id()));
        std::fs::write(&path, b"0123456789").unwrap();
        let file = File::open(&path).unwrap();
        let data = FileData::on_disk("a".into(), String::new(), file).unwrap();
        assert_eq!(data.read(2, 3).unwrap(), b"234");
        assert!(data.read(8, 3).is_err());
        assert!(data.read(u64::MAX, 3).is_err());
        let mut more = File::options().append(true).open(&path).unwrap();
        more.write_all(b"x").unwrap();
        assert!(data.read(2, 3).is_err());
        std::fs::remove_file(path).unwrap();
        // Windows doesn't open a folder as a file at all.
        if let Ok(folder) = File::open(std::env::temp_dir()) {
            assert!(FileData::on_disk("a".into(), String::new(), folder).is_err());
        }
    }

    #[test]
    fn a_part_reaches_no_further() {
        let data = FileData::in_memory("a".into(), String::new(), b"0123456789".to_vec());
        let part = Part::whole(Arc::new(data)).part(2, 5).unwrap();
        assert_eq!(part.read().unwrap(), b"23456");
        assert_eq!(part.part(3, 2).unwrap().read().unwrap(), b"34");
        assert!(part.part(1, 2).is_none());
        assert!(part.part(6, 2).is_none());
        assert!(part.part(6, u64::MAX).is_none());
    }
}
