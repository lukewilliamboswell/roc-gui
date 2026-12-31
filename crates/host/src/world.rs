//! The world outside of a run with steps: a desktop, a disk, a clock and
//! servers that only the steps move. They take the place of the outermost
//! edges, so the services themselves are those that a person uses.

use gpui::Context;
use roc_gui_services::desk::{Asked, Choice, Hands};
use roc_gui_services::http::stand_in::{self, StandIn};
use roc_gui_view::AppView;
use roc_gui_view::steps::{Dialog, Reply, Seen, World, escape};
use std::cell::RefCell;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub struct Outer {
    pub hands: Arc<Hands>,
    pub servers: Arc<StandIn>,
    /// The files that the person copied last.
    pub copied: RefCell<Vec<PathBuf>>,
    /// The person's files.
    files: tempfile::TempDir,
}

impl Outer {
    pub fn new() -> io::Result<Self> {
        Ok(Self {
            hands: Hands::new(),
            servers: Arc::default(),
            copied: RefCell::default(),
            files: tempfile::Builder::new()
                .prefix("roc-gui-world-")
                .tempdir()?,
        })
    }

    pub fn folder(&self) -> &Path {
        self.files.path()
    }

    fn path(&self, path: &str) -> PathBuf {
        self.files.path().join(path)
    }

    /// The whole path of a file or folder that the steps wrote.
    pub fn there(&self, path: &str) -> Result<PathBuf, String> {
        let full = self.path(path);
        if full.exists() {
            Ok(full)
        } else {
            Err(format!("the run has no file {path:?}; write it first"))
        }
    }

    /// Write files with the same bytes. Each `#` in the path is the number of
    /// one, from 1.
    fn write(&self, path: &str, bytes: &[u8], times: u64) -> Result<(), String> {
        for number in 1..=times {
            let path = path.replace('#', &number.to_string());
            let full = self.path(&path);
            let parent = full.parent().expect("it is inside of a folder");
            std::fs::create_dir_all(parent)
                .and_then(|()| std::fs::write(&full, bytes))
                .map_err(|error| format!("can't write {path:?}: {error}"))?;
        }
        Ok(())
    }

    /// Carry out a step that needs neither the window nor the clock. The error
    /// is a sentence for the author of the steps.
    pub fn act(&self, world: &World) -> Result<(), String> {
        let there = |path: &String| self.there(path);
        match world {
            World::WriteFile(path, text, times) => self.write(path, text.as_bytes(), *times),
            World::CopyFile(from, path, times) => {
                let bytes = std::fs::read(from)
                    .map_err(|error| format!("can't read the file to copy: {error}"))?;
                self.write(path, &bytes, *times)
            }
            World::RemoveFile(path) => {
                let full = there(path)?;
                let removed = if full.is_dir() {
                    std::fs::remove_dir_all(full)
                } else {
                    std::fs::remove_file(full)
                };
                removed.map_err(|error| format!("can't remove {path:?}: {error}"))
            }
            World::ChooseFiles(paths) => {
                let paths: Vec<_> = paths.iter().map(there).collect::<Result<_, _>>()?;
                self.hands.answer(Asked::Files, Choice::Chosen(paths))
            }
            World::ChooseFolder(path) => {
                let paths = vec![there(path)?];
                self.hands.answer(Asked::Folder, Choice::Chosen(paths))
            }
            World::ChoosePlace(path) => {
                let paths = vec![self.path(path)];
                self.hands.answer(Asked::Place, Choice::Chosen(paths))
            }
            World::CancelDialog(Dialog::Save) => self.hands.answer(Asked::Place, Choice::Canceled),
            World::CancelDialog(Dialog::Open) => {
                let files = self.hands.answer(Asked::Files, Choice::Canceled);
                files.or_else(|_| self.hands.answer(Asked::Folder, Choice::Canceled))
            }
            World::Leave(leaves) => self.hands.leave(*leaves),
            World::Reply { url, reply } => {
                let reply = match reply {
                    Reply::Whole {
                        status,
                        headers,
                        body,
                    } => stand_in::Reply::whole(*status, headers, body.as_bytes()),
                    Reply::Raw(text) => stand_in::Reply::Bytes(text.clone().into_bytes()),
                    Reply::Fails(kind) => stand_in::Reply::failure(kind)
                        .ok_or_else(|| format!("no server fails with {kind:?}"))?,
                };
                self.servers.reply(url, reply)
            }
            World::AdvanceTime(_) | World::CloseWindow => {
                unreachable!("the window and the clock are not here")
            }
        }
    }

    /// What a step prints of this world. `None` is for something that is not
    /// there.
    pub fn seen(&self, seen: &Seen) -> Option<String> {
        match seen {
            Seen::File(path) => {
                let bytes = std::fs::read(self.path(path)).ok()?;
                Some(String::from_utf8_lossy(&bytes).into_owned())
            }
            Seen::Clipboard => self.hands.clipboard(),
            Seen::Opened => self.hands.opened().last().cloned(),
            Seen::Request(names) => self.servers.last().map(|sent| {
                let mut text = sent.line;
                for name in names {
                    for (_, value) in sent
                        .headers
                        .iter()
                        .filter(|(own, _)| own.eq_ignore_ascii_case(name))
                    {
                        text.push_str(&format!("\n{name}: {value}"));
                    }
                }
                format!("{text}\n\n{}", String::from_utf8_lossy(&sent.body))
            }),
            Seen::Ended => None,
        }
        .map(|text| format!("text {}", escape(&text)))
    }
}

/// Follow the clock through every timer that is due in this time. The page
/// takes its turn after each.
pub fn advance(
    native: &crate::run::Native,
    ms: u64,
    view: &mut AppView,
    window: &mut gpui::Window,
    cx: &mut Context<AppView>,
) {
    let mut left = ms;
    loop {
        left = native.outside.timers.advance(left);
        crate::run::deliver(native, view, window, cx);
        if left == 0 {
            return;
        }
    }
}
