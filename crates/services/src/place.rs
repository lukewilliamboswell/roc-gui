//! Folders on the disk, and how a file gets into one.
//!
//! A folder is held open, and everything in it is reached by one name at a
//! time from there. No name may be a link or `..`, so no request leads out of
//! the folder, even when somebody changes what is in it meanwhile. That is
//! also how folders that the person gave are opened.
//!
//! A write goes to a file beside the old one, which it then replaces. So a
//! crash, or whoever reads meanwhile, finds the old file or the new one, whole.

use crate::storage::LONGEST_KEY;
use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::{Dir, OpenOptions};
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Why a path in a folder was not opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    InvalidPath,
    NotFound,
    IsLink,
    NotAFile,
    NotAFolder,
    NotPermitted,
    TooManyHandles,
    Unavailable,
}

impl Refusal {
    pub fn of(error: &io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::NotFound => return Self::NotFound,
            io::ErrorKind::PermissionDenied => return Self::NotPermitted,
            _ => {}
        }
        if is_out_of_handles(error) {
            Self::TooManyHandles
        } else {
            Self::Unavailable
        }
    }
}

pub(crate) fn is_out_of_handles(error: &io::Error) -> bool {
    #[cfg(unix)]
    let codes = [libc::EMFILE, libc::ENFILE];
    // ERROR_TOO_MANY_OPEN_FILES
    #[cfg(windows)]
    let codes = [4];
    error
        .raw_os_error()
        .is_some_and(|code| codes.contains(&code))
}

/// Why a file was not written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotWritten {
    /// What was to be written could not be read.
    Unreadable,
    DiskFull,
    TooManyHandles,
    NotPermitted,
    Unavailable,
}

impl NotWritten {
    pub fn of(error: &io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Self::DiskFull,
            io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => {
                Self::NotPermitted
            }
            _ if is_out_of_handles(error) => Self::TooManyHandles,
            _ => Self::Unavailable,
        }
    }
}

/// The longest path, in bytes.
const MOST_PATH: usize = 4096;

/// The names in a path below a folder, or `None` when it has a form that
/// could mean another place.
pub fn names(path: &str) -> Option<Vec<&str>> {
    let is_name = |name: &&str| {
        !name.is_empty()
            && *name != "."
            && *name != ".."
            && !name.contains('\0')
            && (cfg!(unix) || !name.contains(['\\', ':']))
    };
    let names: Vec<&str> = path.split('/').collect();
    (path.len() <= MOST_PATH && names.iter().all(is_name)).then_some(names)
}

/// A folder that is held open.
#[derive(Debug)]
pub struct Folder(Dir);

/// How the name of a file that is still being written starts.
const PART: &str = ".part-";

/// Nobody writes one file for this long, so an older part is left over from a
/// run that was cut off.
const LEFT_OVER: Duration = Duration::from_secs(24 * 60 * 60);

impl Folder {
    /// Open the folder at a path that the host or the person chose. Links on
    /// the way are followed.
    pub fn at(path: &Path) -> io::Result<Self> {
        #[cfg(windows)]
        return windows::open(path).map(Self);
        #[cfg(not(windows))]
        Dir::open_ambient_dir(path, cap_std::ambient_authority()).map(Self)
    }

    /// Open a folder that only the user can enter, and make it when it is
    /// missing.
    pub fn private(path: &Path) -> io::Result<Self> {
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(path)?;
        let folder = Self::at(path)?;
        folder.sweep();
        Ok(folder)
    }

    fn sweep(&self) {
        for entry in self.0.entries().into_iter().flatten().flatten() {
            let name = entry.file_name();
            let is_part = name.to_str().is_some_and(|name| name.starts_with(PART));
            let is_old = || {
                let changed = entry.metadata().ok()?.modified().ok()?.into_std();
                let age = SystemTime::now().duration_since(changed).ok()?;
                Some(age > LEFT_OVER)
            };
            if is_part && is_old() == Some(true) {
                let _ = self.0.remove_file(name);
            }
        }
    }

    pub fn dir(&self) -> &Dir {
        &self.0
    }

    /// The folder in which the last name of `path` is, and that name.
    fn holder<'a>(&self, path: &'a str) -> Result<(Option<Dir>, &'a str), Refusal> {
        let mut names = names(path).ok_or(Refusal::InvalidPath)?;
        let last = names.pop().ok_or(Refusal::InvalidPath)?;
        let mut holder = None;
        for name in names {
            let inside = open_folder(holder.as_ref().unwrap_or(&self.0), name)?;
            holder = Some(inside);
        }
        Ok((holder, last))
    }

    /// Open a file below this folder.
    pub fn open_file(&self, path: &str) -> Result<File, Refusal> {
        let (holder, name) = self.holder(path)?;
        open_file(holder.as_ref().unwrap_or(&self.0), name)
    }

    /// Open a folder below this one.
    pub fn open_folder(&self, path: &str) -> Result<Self, Refusal> {
        let (holder, name) = self.holder(path)?;
        let folder = open_folder(holder.as_ref().unwrap_or(&self.0), name)?;
        #[cfg(windows)]
        let folder = windows::let_go(folder).map_err(|error| Refusal::of(&error))?;
        Ok(Self(folder))
    }

    /// Replace the file `name` with one that `fill` writes. It is on the disk
    /// when this answers `Ok`.
    pub fn write(
        &self,
        name: &str,
        fill: impl FnOnce(&mut File) -> Result<(), NotWritten>,
    ) -> Result<(), NotWritten> {
        let failed = |error: io::Error| NotWritten::of(&error);
        // A file that is replaced keeps who may use it.
        let old = self.0.symlink_metadata(name).ok();
        let old = old.filter(|old| old.is_file()).map(|old| old.permissions());
        let part = format!("{PART}{:016x}", random().map_err(failed)?);
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        cap_std::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = self
            .0
            .open_with(&part, &options)
            .map_err(failed)?
            .into_std();
        let written = fill(&mut file).and_then(|()| {
            if let Some(old) = old {
                let old = old.into_std(&file).map_err(failed)?;
                file.set_permissions(old).map_err(failed)?;
            }
            file.flush().map_err(failed)?;
            file.sync_all().map_err(failed)?;
            self.0.rename(&part, &self.0, name).map_err(failed)
        });
        if let Err(failure) = written {
            let _ = self.0.remove_file(&part);
            return Err(failure);
        }
        self.flush().map_err(failed)
    }

    /// Remove a file. It need not exist.
    pub fn remove(&self, name: &str) -> io::Result<()> {
        match self.0.remove_file(name) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        self.flush()
    }

    /// Make the names in this folder last through a power cut.
    fn flush(&self) -> io::Result<()> {
        #[cfg(unix)]
        // The folder itself is held without the right to read it.
        self.0.open(".")?.sync_all()?;
        Ok(())
    }
}

fn open_folder(dir: &Dir, name: &str) -> Result<Dir, Refusal> {
    let refused = |error: io::Error| Refusal::of(&error);
    let facts = dir.symlink_metadata(name).map_err(refused)?;
    if facts.is_symlink() {
        return Err(Refusal::IsLink);
    }
    if !facts.is_dir() {
        return Err(Refusal::NotAFolder);
    }
    // What has the name by now can be something else, and a link still fails.
    dir.open_dir_nofollow(name).map_err(refused)
}

fn open_file(dir: &Dir, name: &str) -> Result<File, Refusal> {
    let refused = |error: io::Error| Refusal::of(&error);
    let facts = dir.symlink_metadata(name).map_err(refused)?;
    if facts.is_symlink() {
        return Err(Refusal::IsLink);
    }
    if !facts.is_file() {
        return Err(Refusal::NotAFile);
    }
    let mut options = OpenOptions::new();
    options.read(true).follow(FollowSymlinks::No);
    // A pipe that took the name meanwhile must not hold the thread.
    #[cfg(unix)]
    cap_std::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NONBLOCK);
    let file = dir.open_with(name, &options).map_err(refused)?.into_std();
    match file.metadata() {
        Ok(facts) if facts.is_file() => Ok(file),
        Ok(_) => Err(Refusal::NotAFile),
        Err(error) => Err(Refusal::of(&error)),
    }
}

/// A folder that is held for long must not keep others from renaming or removing
/// it. Elsewhere it never does, and on Windows whoever opens it has to say so.
#[cfg(windows)]
mod windows {
    use cap_std::fs::Dir;
    use roc_gui_workers::files::identity;
    use std::ffi::OsString;
    use std::fs::File;
    use std::io;
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use std::path::{Path, PathBuf};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, GetFinalPathNameByHandleW,
    };

    pub(super) fn open(path: &Path) -> io::Result<Dir> {
        let mut options = File::options();
        // Without the flag, a folder does not open.
        options.read(true).custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
        let folder = options.open(path)?;
        if !folder.metadata()?.is_dir() {
            return Err(io::ErrorKind::NotADirectory.into());
        }
        Ok(Dir::from_std_file(folder))
    }

    /// The same folder, held in that way.
    pub(super) fn let_go(folder: Dir) -> io::Result<Dir> {
        let folder = folder.into_std_file();
        let same = open(&path(&folder)?)?.into_std_file();
        if identity(&same)? != identity(&folder)? {
            return Err(io::ErrorKind::NotFound.into());
        }
        Ok(Dir::from_std_file(same))
    }

    fn path(folder: &File) -> io::Result<PathBuf> {
        let mut units = vec![0; 1024];
        loop {
            let room = units.len() as u32;
            // SAFETY: the handle is open, and there is room for `room` units.
            let len = unsafe {
                GetFinalPathNameByHandleW(folder.as_raw_handle(), units.as_mut_ptr(), room, 0)
            };
            match len {
                0 => return Err(io::Error::last_os_error()),
                len if len < room => {
                    units.truncate(len as usize);
                    return Ok(OsString::from_wide(&units).into());
                }
                // This is how much it needs.
                len => units.resize(len as usize + 1, 0),
            }
        }
    }
}

/// Open a file at a path that the person chose. Links are followed.
pub fn open_chosen(path: &Path) -> io::Result<File> {
    let mut options = File::options();
    options.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NONBLOCK);
    let file = options.open(path)?;
    if file.metadata()?.is_file() {
        Ok(file)
    } else {
        Err(io::ErrorKind::InvalidInput.into())
    }
}

fn random() -> io::Result<u64> {
    let mut bytes = [0; 8];
    getrandom::fill(&mut bytes).map_err(|error| io::Error::other(error.to_string()))?;
    Ok(u64::from_le_bytes(bytes))
}

/// The file name for a key, or `None` for one that is too long. Bytes other
/// than `a-z 0-9 . _ -` are written in hexadecimal, because a disk can ignore
/// the case of letters and `/` ends a name. So is a dot at the start, which
/// leaves those names for files that are still being written. Windows drops a
/// dot at the end, and takes names such as `nul` and `com1.txt` for devices.
pub fn file_name(key: &str) -> Option<String> {
    if key.len() > LONGEST_KEY {
        return None;
    }
    if key.is_empty() {
        return Some("%".into());
    }
    let is_device = is_device(key);
    let mut name = String::new();
    for (at, byte) in key.bytes().enumerate() {
        let is_edge = at == 0 || at + 1 == key.len();
        match byte {
            _ if at == 0 && is_device => name.push_str(&format!("%{byte:02x}")),
            b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-' => name.push(byte.into()),
            b'.' if !is_edge => name.push('.'),
            byte => name.push_str(&format!("%{byte:02x}")),
        }
    }
    Some(name)
}

/// Whether Windows takes a name in small letters for a device. What follows the
/// first dot does not count.
fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default();
    let port = stem
        .strip_prefix("com")
        .or_else(|| stem.strip_prefix("lpt"));
    matches!(stem, "con" | "prn" | "aux" | "nul")
        || port.is_some_and(|number| matches!(number.as_bytes(), [b'0'..=b'9']))
}

/// Where the application keeps its data: a folder of its own among the user's,
/// or one that goes with this run.
#[derive(Debug)]
pub struct Place {
    root: PathBuf,
    /// Removes the folder of a run.
    run: Option<tempfile::TempDir>,
}

impl Place {
    pub fn at(root: PathBuf) -> Self {
        Self { root, run: None }
    }

    /// Where the application with this identifier has its data.
    pub fn of(id: &str) -> Result<Self, String> {
        let data = data_folder().ok_or("the system names no folder for the user's data")?;
        let name = file_name(id).ok_or("the application's identifier is too long")?;
        Ok(Self::at(data.join("roc-gui").join(name)))
    }

    /// A folder that is removed when the run ends.
    pub fn for_this_run() -> io::Result<Self> {
        let run = tempfile::Builder::new().prefix("roc-gui-").tempdir()?;
        Ok(Self {
            root: run.path().to_owned(),
            run: Some(run),
        })
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    pub fn is_for_this_run(&self) -> bool {
        self.run.is_some()
    }

    /// Open the folder `name` of the application's data, and make it when it is
    /// missing.
    pub fn folder(&self, name: &str) -> io::Result<Folder> {
        Folder::private(&self.path(name))
    }
}

fn data_folder() -> Option<PathBuf> {
    let absolute = |name: &str| {
        let path = PathBuf::from(std::env::var_os(name)?);
        path.is_absolute().then_some(path)
    };
    if cfg!(target_os = "windows") {
        absolute("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        Some(absolute("HOME")?.join("Library/Application Support"))
    } else {
        absolute("XDG_DATA_HOME").or_else(|| Some(absolute("HOME")?.join(".local/share")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_that_is_held_can_be_removed() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("a/b")).unwrap();
        let outer = Folder::at(&dir.path().join("a")).unwrap();
        let inner = outer.open_folder("b").unwrap();
        std::fs::remove_dir_all(dir.path().join("a")).unwrap();
        assert!(!dir.path().join("a").exists());
        assert!(inner.open_file("c").is_err());
    }

    fn temporary() -> (tempfile::TempDir, Folder) {
        let dir = tempfile::tempdir().unwrap();
        let folder = Folder::private(&dir.path().join("in")).unwrap();
        (dir, folder)
    }

    #[test]
    fn keys_become_names_that_differ() {
        assert_eq!(file_name("notes.txt").unwrap(), "notes.txt");
        assert_eq!(file_name("Notes").unwrap(), "%4eotes");
        assert_eq!(file_name("../a").unwrap(), "%2e.%2fa");
        assert_eq!(file_name("").unwrap(), "%");
        assert_eq!(file_name(".part-1").unwrap(), "%2epart-1");
        assert_eq!(file_name("a.").unwrap(), "a%2e");
        assert_eq!(file_name(".").unwrap(), "%2e");
        assert_eq!(file_name("nul").unwrap(), "%6eul");
        assert_eq!(file_name("com1.txt").unwrap(), "%63om1.txt");
        assert_eq!(file_name("company").unwrap(), "company");
        assert_eq!(file_name("com10").unwrap(), "com10");
        assert!(file_name(&"a".repeat(86)).is_none());
        assert_eq!(file_name(&"/".repeat(85)).unwrap().len(), 255);
    }

    #[test]
    fn paths_that_could_leave_have_no_names() {
        for path in [
            "", "/", "/a", "a/", "a//b", ".", "..", "a/../b", "a/.", "a\0b",
        ] {
            assert!(names(path).is_none(), "{path:?}");
        }
        assert_eq!(names("a/b c/.d").unwrap(), ["a", "b c", ".d"]);
        assert!(names(&"a".repeat(4097)).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_refused_wherever_it_is() {
        use std::os::unix::fs::symlink;
        let (outside, folder) = temporary();
        let root = outside.path();
        std::fs::write(root.join("secret"), "s").unwrap();
        std::fs::create_dir(root.join("in/deep")).unwrap();
        std::fs::write(root.join("in/deep/a"), "a").unwrap();
        symlink("../secret", root.join("in/file")).unwrap();
        symlink("..", root.join("in/up")).unwrap();
        symlink("deep", root.join("in/near")).unwrap();
        assert!(folder.open_file("deep/a").is_ok());
        for path in ["file", "up/secret", "near/a", "near"] {
            assert_eq!(
                folder.open_file(path).unwrap_err(),
                Refusal::IsLink,
                "{path}"
            );
        }
        assert_eq!(folder.open_folder("up").unwrap_err(), Refusal::IsLink);
        assert_eq!(
            folder.open_file("../secret").unwrap_err(),
            Refusal::InvalidPath
        );
        assert_eq!(folder.open_file("deep").unwrap_err(), Refusal::NotAFile);
        assert_eq!(
            folder.open_folder("deep/a").unwrap_err(),
            Refusal::NotAFolder
        );
        assert_eq!(folder.open_file("none/a").unwrap_err(), Refusal::NotFound);
    }

    /// Somebody swaps a file and a folder for links while they are opened. No
    /// opening may ever give what is behind them.
    #[cfg(unix)]
    #[test]
    fn a_swap_for_a_link_leads_nowhere() {
        use std::os::unix::fs::symlink;
        use std::sync::atomic::{AtomicBool, Ordering};
        let (outside, folder) = temporary();
        let root = outside.path().to_owned();
        std::fs::create_dir(root.join("other")).unwrap();
        std::fs::write(root.join("other/a"), "secret").unwrap();
        std::fs::create_dir(root.join("in/real")).unwrap();
        std::fs::write(root.join("in/real/a"), "fine").unwrap();
        std::fs::create_dir(root.join("in/one")).unwrap();
        std::fs::write(root.join("in/one/a"), "fine").unwrap();
        let ended = AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let (link, one, two) = (root.join("in/l"), root.join("in/one"), root.join("in/t"));
                while !ended.load(Ordering::Relaxed) {
                    let _ = symlink("../other", &link);
                    let _ = std::fs::rename(&one, &two);
                    let _ = std::fs::rename(&link, &one);
                    let _ = std::fs::remove_file(&one);
                    let _ = std::fs::rename(&two, &one);
                }
            });
            let mut opened = 0;
            for _ in 0..20_000 {
                if let Ok(mut file) = folder.open_file("one/a") {
                    let mut text = String::new();
                    io::Read::read_to_string(&mut file, &mut text).unwrap();
                    assert_eq!(text, "fine");
                    opened += 1;
                }
            }
            ended.store(true, Ordering::Relaxed);
            assert!(opened > 0);
        });
    }

    #[test]
    fn a_failed_write_leaves_the_old_file_alone() {
        let (dir, folder) = temporary();
        let put = |text: &'static str| {
            move |file: &mut File| {
                file.write_all(text.as_bytes())
                    .map_err(|e| NotWritten::of(&e))
            }
        };
        folder.write("a", put("old")).unwrap();
        let failed = folder.write("a", |file| {
            put("half")(file)?;
            Err(NotWritten::Unreadable)
        });
        assert_eq!(failed, Err(NotWritten::Unreadable));
        assert_eq!(std::fs::read(dir.path().join("in/a")).unwrap(), b"old");
        assert_eq!(std::fs::read_dir(dir.path().join("in")).unwrap().count(), 1);
        folder.write("a", put("new")).unwrap();
        assert_eq!(std::fs::read(dir.path().join("in/a")).unwrap(), b"new");
        folder.remove("a").unwrap();
        folder.remove("a").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            folder.write("a", put("new")).unwrap();
            let mode = |path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(dir.path().join("in/a")), 0o600);
            assert_eq!(mode(dir.path().join("in")), 0o700);
        }
    }

    /// A link that has the name of a stored file is replaced and not followed.
    #[cfg(unix)]
    #[test]
    fn a_write_replaces_a_link() {
        let (dir, folder) = temporary();
        std::fs::write(dir.path().join("victim"), "v").unwrap();
        std::os::unix::fs::symlink("../victim", dir.path().join("in/a")).unwrap();
        folder
            .write("a", |file| {
                file.write_all(b"n").map_err(|e| NotWritten::of(&e))
            })
            .unwrap();
        assert_eq!(std::fs::read(dir.path().join("victim")).unwrap(), b"v");
        assert_eq!(std::fs::read(dir.path().join("in/a")).unwrap(), b"n");
    }
}
