//! The files that the page and its jobs hold.
//!
//! A file never changes for its holders. One on the disk is open from the
//! start, and a read fails once its size or time of change differs. One that a
//! job built is in memory.

use crate::handles;
use roc_gui_handles::slot::{Destroy, KindSpec, Sharing};
use roc_gui_handles::table::KindTable;
use roc_gui_handles::token::Kind;
use std::fs::File;
use std::io;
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
    body: Body,
}

#[derive(Debug)]
enum Body {
    Disk { file: File, changed: SystemTime },
    Memory(Vec<u8>),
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
            body: Body::Memory(bytes),
        }
    }

    /// Where the file is now, if it is on the disk and has not changed. This
    /// may block.
    #[cfg(target_os = "linux")]
    pub fn path(&self) -> Option<std::path::PathBuf> {
        use std::os::fd::AsRawFd;
        use std::os::unix::fs::MetadataExt;
        let Body::Disk { file, changed } = &self.body else {
            return None;
        };
        let path = std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd())).ok()?;
        // Another file may have that name since.
        let (there, own) = (std::fs::metadata(&path).ok()?, file.metadata().ok()?);
        let is_same = (there.dev(), there.ino()) == (own.dev(), own.ino());
        let is_unchanged = own.len() == self.size && own.modified().ok()? == *changed;
        (is_same && is_unchanged).then_some(path)
    }

    /// This system does not say where an open file is.
    #[cfg(not(target_os = "linux"))]
    pub fn path(&self) -> Option<std::path::PathBuf> {
        None
    }

    /// Whether reading never waits for a disk.
    pub fn is_in_memory(&self) -> bool {
        matches!(self.body, Body::Memory(_))
    }

    /// Exactly the `len` bytes at `start`. This may block.
    pub fn read(&self, start: u64, len: u64) -> io::Result<Vec<u8>> {
        let changed = || io::Error::other("the file has changed");
        let end = start.checked_add(len).filter(|&end| end <= self.size);
        let end = end.ok_or_else(changed)?;
        let size = usize::try_from(len).map_err(|_| io::ErrorKind::OutOfMemory)?;
        match &self.body {
            Body::Memory(bytes) => Ok(bytes[start as usize..end as usize].to_vec()),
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
        let folder = File::open(std::env::temp_dir()).unwrap();
        assert!(FileData::on_disk("a".into(), String::new(), folder).is_err());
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
