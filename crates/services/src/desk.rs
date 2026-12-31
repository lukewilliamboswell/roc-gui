//! What only a desktop with a window can do: dialogs, the clipboard, and
//! handing things to other programs. This is the outer edge of the services.
//! The host carries tasks out with GPUI, and a run with steps with [`Hands`].

use crate::lock;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// What became of a dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    Chosen(Vec<PathBuf>),
    Canceled,
    /// The desktop could not show it.
    Unavailable,
}

pub type Done<T> = Box<dyn FnOnce(T) + Send>;

pub enum Task {
    /// Let the person choose files that exist.
    PickFiles {
        multiple: bool,
        done: Done<Choice>,
    },
    PickFolder {
        done: Done<Choice>,
    },
    /// Let them choose where to save a file. The choice is one path.
    PickPlace {
        name: String,
        done: Done<Choice>,
    },
    /// The answer is false when no window can copy.
    CopyText {
        text: String,
        done: Done<bool>,
    },
    /// A PNG file.
    CopyPicture {
        png: Vec<u8>,
        done: Done<bool>,
    },
    OpenUrl(String),
    OpenFile(PathBuf),
    ShowInFolder(PathBuf),
    /// Ask whether to leave. The answer is true for yes.
    AskToLeave {
        why: Unsaved,
        done: Done<bool>,
    },
}

/// What is lost when the application ends now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsaved {
    /// What the application guards. To stay keeps it running.
    Guarded,
    /// What jobs still save. To stay waits for them.
    Saving,
}

/// Something that carries out tasks, in the order in which they come. It is
/// called from any thread and never blocks.
pub trait Desk: Send + Sync {
    fn perform(&self, task: Task);
}

/// A dialog that waits for a step.
enum Dialog {
    Files(Done<Choice>),
    Folder(Done<Choice>),
    Place(Done<Choice>),
    Leave(Done<bool>),
}

/// The desktop of a run with steps. The steps are the person, and nothing
/// leaves the run.
#[derive(Default)]
pub struct Hands {
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    dialogs: Vec<Dialog>,
    clipboard: Option<String>,
    opened: Vec<String>,
}

/// Which dialog a step answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    Files,
    Folder,
    Place,
}

impl Hands {
    pub fn new() -> Arc<Self> {
        Arc::default()
    }

    /// Answer the oldest dialog, which must be the one that the step is about.
    /// The error is a sentence for the author of the specification.
    pub fn answer(&self, asked: Asked, choice: Choice) -> Result<(), String> {
        let done = match (self.first()?, asked) {
            (Dialog::Files(done), Asked::Files)
            | (Dialog::Folder(done), Asked::Folder)
            | (Dialog::Place(done), Asked::Place) => done,
            (other, _) => return Err(self.put_back(other)),
        };
        done(choice);
        Ok(())
    }

    /// Answer the question whether to leave.
    pub fn leave(&self, leaves: bool) -> Result<(), String> {
        match self.first()? {
            Dialog::Leave(done) => done(leaves),
            other => return Err(self.put_back(other)),
        }
        Ok(())
    }

    fn first(&self) -> Result<Dialog, String> {
        let mut state = lock(&self.state);
        if state.dialogs.is_empty() {
            return Err("no dialog is open".into());
        }
        Ok(state.dialogs.remove(0))
    }

    fn put_back(&self, dialog: Dialog) -> String {
        lock(&self.state).dialogs.insert(0, dialog);
        "the open dialog asks for something else".into()
    }

    /// Whether a dialog waits.
    pub fn is_asked(&self) -> bool {
        !lock(&self.state).dialogs.is_empty()
    }

    /// The text on the clipboard, or `picture` for a picture.
    pub fn clipboard(&self) -> Option<String> {
        lock(&self.state).clipboard.clone()
    }

    /// The URLs that were opened, and the files by their names.
    pub fn opened(&self) -> Vec<String> {
        lock(&self.state).opened.clone()
    }
}

fn name(path: PathBuf) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

impl Desk for Hands {
    fn perform(&self, task: Task) {
        let mut state = lock(&self.state);
        match task {
            Task::PickFiles { done, .. } => state.dialogs.push(Dialog::Files(done)),
            Task::PickFolder { done } => state.dialogs.push(Dialog::Folder(done)),
            Task::PickPlace { done, .. } => state.dialogs.push(Dialog::Place(done)),
            Task::CopyText { text, done } => {
                state.clipboard = Some(text);
                drop(state);
                done(true);
            }
            Task::CopyPicture { done, .. } => {
                state.clipboard = Some("picture".into());
                drop(state);
                done(true);
            }
            Task::OpenUrl(url) => state.opened.push(url),
            Task::OpenFile(path) | Task::ShowInFolder(path) => state.opened.push(name(path)),
            Task::AskToLeave { done, .. } => state.dialogs.push(Dialog::Leave(done)),
        }
    }
}
