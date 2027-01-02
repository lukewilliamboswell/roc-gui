//! Carries out what services ask of the desktop, with GPUI.

use async_channel::{Receiver, Sender};
use gpui::{
    AnyWindowHandle, App, AppContext, AsyncApp, ClipboardItem, ClipboardKind, Image, ImageFormat,
    PathPromptOptions, PromptButton, PromptLevel,
};
use roc_gui_services::desk::{Choice, Desk, Task, Unsaved};
use std::path::{Path, PathBuf};

/// The side of the services. Tasks go to the thread of the windows.
pub struct Desktop(Sender<Task>);

impl Desktop {
    pub fn new() -> (Self, Receiver<Task>) {
        let (sender, receiver) = async_channel::unbounded();
        (Self(sender), receiver)
    }
}

impl Desk for Desktop {
    fn perform(&self, task: Task) {
        // Nobody hears of it once the application has ended.
        let _ = self.0.try_send(task);
    }
}

/// Carry out tasks for as long as the application runs. A dialog does not hold
/// up what comes after it.
pub async fn serve(tasks: Receiver<Task>, window: AnyWindowHandle, cx: &mut AsyncApp) {
    while let Ok(task) = tasks.recv().await {
        cx.update(|cx| perform(task, window, cx));
    }
}

fn choice<E>(chosen: Result<Result<Option<Vec<PathBuf>>, E>, impl std::fmt::Debug>) -> Choice {
    match chosen {
        Ok(Ok(Some(paths))) if !paths.is_empty() => Choice::Chosen(paths),
        Ok(Ok(_)) => Choice::Canceled,
        Ok(Err(_)) | Err(_) => Choice::Unavailable,
    }
}

fn perform(task: Task, window: AnyWindowHandle, cx: &mut App) {
    let options = |directories: bool, multiple| PathPromptOptions {
        files: !directories,
        directories,
        multiple,
        starting_directory: None,
        prompt: None,
    };
    match task {
        Task::PickFiles { multiple, done } => {
            let chosen = cx.prompt_for_paths(options(false, multiple));
            cx.spawn(async move |_| done(choice(chosen.await))).detach();
        }
        Task::PickFolder { done } => {
            let chosen = cx.prompt_for_paths(options(true, false));
            cx.spawn(async move |_| done(choice(chosen.await))).detach();
        }
        Task::PickPlace { name, done } => {
            let home = std::env::home_dir().unwrap_or_default();
            let chosen = cx.prompt_for_new_path(Path::new(&home), Some(&name));
            cx.spawn(async move |_| {
                let chosen = chosen.await;
                done(choice(chosen.map(|chosen| {
                    chosen.map(|path| path.map(|path| vec![path]))
                })));
            })
            .detach();
        }
        Task::CopyText { text, done } => {
            cx.write_clipboard(ClipboardKind::Standard, ClipboardItem::new_string(text));
            done(true);
        }
        Task::CopyPicture { png, done } => {
            let image = Image::from_bytes(ImageFormat::PNG, png);
            cx.write_clipboard(ClipboardKind::Standard, ClipboardItem::new_image(&image));
            done(true);
        }
        Task::OpenUrl(url) => cx.open_url(&url),
        Task::OpenFile(path) => cx.open_with_system(&path),
        Task::ShowInFolder(path) => cx.reveal_path(&path),
        Task::AskToLeave { why, done } => {
            let (message, detail, leave, stay) = match why {
                Unsaved::Guarded => (
                    "Leave without saving?",
                    "Your changes will be lost.",
                    "Leave",
                    "Stay",
                ),
                Unsaved::Saving => (
                    "Your changes are being saved.",
                    "The application closes when that is done.",
                    "Quit without saving",
                    "Wait",
                ),
            };
            let asked = cx.update_window(window, |_, window, cx| {
                window.prompt(
                    PromptLevel::Warning,
                    message,
                    Some(detail),
                    &[PromptButton::ok(leave), PromptButton::cancel(stay)],
                    cx,
                )
            });
            let Ok(answer) = asked else {
                return done(true);
            };
            cx.spawn(async move |_| done(answer.await == Ok(0)))
                .detach();
        }
    }
}
