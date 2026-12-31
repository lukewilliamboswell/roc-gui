//! Files that a person drops on the window or pastes into it.
//!
//! The view knows where they went and which listener wants them. The host opens
//! them, because it knows what the application may have.

use crate::look::{Around, is_plain};
use crate::part::Draw;
use crate::view::AppView;
use crate::vocabulary;
use gpui::{
    App, ClipboardEntry, ClipboardItem, ClipboardKind, Context, Div, ExternalPaths, FlexDirection,
    InteractiveElement, Stateful, Styled, Window, px,
};
use roc_gui_wire::tree::{Key, Node, Tree};
use std::path::PathBuf;

/// What a person gave, and what of it the listener takes.
pub struct Files {
    pub paths: Vec<PathBuf>,
    /// A line for each filter, as in a request to pick files.
    pub filters: String,
    pub folders: bool,
}

/// Handles to what a person gave.
pub struct Given {
    /// What the program reads beside the handles.
    pub record: Vec<u8>,
    /// Gives the handles to the program. They close when it is dropped.
    pub handles: Box<dyn FnOnce() -> Vec<u64>>,
}

/// The files on the clipboard of the desktop.
pub fn copied_files(cx: &App) -> Vec<PathBuf> {
    let copied = cx.read_clipboard(ClipboardKind::Standard);
    let entries = copied.map(ClipboardItem::into_entries);
    let paths = entries
        .into_iter()
        .flatten()
        .filter_map(|entry| match entry {
            ClipboardEntry::ExternalPaths(files) => Some(files.paths().to_vec()),
            _ => None,
        });
    paths.flatten().collect()
}

impl Draw<'_> {
    pub fn drop_zone(
        &self,
        base: Stateful<Div>,
        key: Key,
        node: &Node,
        around: Around,
        cx: &mut App,
    ) -> Stateful<Div> {
        let theme = self.theme;
        let mut element = base;
        if !is_plain(node) {
            element = element
                .p(px(16.))
                .rounded(px(10.))
                .border_1()
                .border_dashed()
                .border_color(theme.line);
        }
        let app = self.shared.app.clone();
        self.container(element, node, FlexDirection::Column, around, cx)
            .drag_over::<ExternalPaths>(move |style, _, _, _| {
                let mut light = theme.accent;
                light.a = 0.12;
                style.border_color(theme.accent).bg(light)
            })
            .on_drop(move |dropped: &ExternalPaths, window, cx| {
                let paths = dropped.paths().to_vec();
                let _ = app.update(cx, |view, cx| view.take(key, "drop", paths, window, cx));
            })
    }
}

/// The last element inside `key` that takes pasted files.
fn paster(tree: &Tree, key: Key) -> Option<Key> {
    if vocabulary::tag(tree.node(key)) == "gui-paste-files" {
        return Some(key);
    }
    let children = &tree.node(key).children;
    children.iter().rev().find_map(|&child| paster(tree, child))
}

impl AppView {
    /// Paste files into the application. Answers whether it takes any.
    pub fn paste(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if paths.is_empty() || self.shared.still.is_some() {
            return false;
        }
        let taker = paster(self.shared.session.borrow().tree(), self.scope());
        if let Some(key) = taker {
            self.take(key, "paste", paths, window, cx);
        }
        taker.is_some()
    }

    /// Have the host open files for a listener.
    fn take(
        &mut self,
        key: Key,
        event: &'static str,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let files = {
            let session = self.shared.session.borrow();
            let tree = session.tree();
            if paths.is_empty() || self.shared.still.is_some() || !tree.contains(key) {
                return;
            }
            let node = tree.node(key);
            Files {
                paths,
                filters: node.attr("filters").unwrap_or_default().to_owned(),
                folders: node.attr("folders").is_some(),
            }
        };
        let given = self.shared.host.receive(files, cx);
        cx.spawn_in(window, async move |view, cx| {
            let given = given.await;
            let _ = view.update_in(cx, |view, window, cx| {
                let result = given.and_then(|given| view.give(key, event, given));
                view.settle(result, window, cx);
            });
        })
        .detach();
    }

    /// Give the program what the host opened, if it still listens.
    fn give(&mut self, key: Key, event: &str, given: Given) -> roc_gui_wire::Result<()> {
        let mut session = self.shared.session.borrow_mut();
        let listener = {
            let tree = session.tree();
            tree.contains(key)
                .then(|| Some((tree.id(key)?, tree.node(key).handler(event)?)))
                .flatten()
        };
        let Some((node, handler)) = listener else {
            return Ok(());
        };
        session.handles(node, handler, &given.record, &(given.handles)())
    }
}
