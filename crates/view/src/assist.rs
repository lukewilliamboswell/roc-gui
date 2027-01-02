//! What assistive technology is told, and what it asks for.
//!
//! AccessKit carries both on a desktop. A platform without it keeps a mirror
//! of the tree instead: it reads [`Spoken`] and [`AppView::in_sight`] for what
//! [`News`] names, and answers a request with [`AppView::ask`].

use crate::controls;
use crate::part::Shared;
use crate::semantics;
use crate::view::AppView;
use crate::vocabulary::{self, Inside};
use gpui::{Context, Window};
use roc_gui_wire::tree::{Changes, Key, Kind, ROOT, Tree};
use std::collections::BTreeSet;
use std::rc::Rc;

/// What may have changed since a mirror last looked.
#[derive(Debug, Default)]
pub struct News {
    /// Nodes that may be spoken of differently.
    pub spoken: BTreeSet<Key>,
    /// Nodes that may have other children in sight.
    pub inside: BTreeSet<Key>,
    /// Nodes that are laid out elsewhere.
    pub placed: BTreeSet<Key>,
    /// Nodes that are gone.
    pub removed: Vec<Key>,
}

impl News {
    pub fn is_empty(&self) -> bool {
        self.spoken.is_empty()
            && self.inside.is_empty()
            && self.placed.is_empty()
            && self.removed.is_empty()
    }

    /// Note what the program changed.
    pub(crate) fn take_in(&mut self, tree: &Tree, changes: &Changes) {
        self.removed.extend(&changes.removed);
        self.inside.extend(&changes.structure);
        self.inside
            .extend(changes.moved.iter().filter_map(|&key| tree.parent(key)));
        for &key in &changes.changed {
            self.spoken.insert(key);
            match vocabulary::tag(tree.node(key)) {
                "gui-popover" | "gui-split" | "gui-list" => {
                    self.inside.insert(key);
                }
                "gui-shape" => self.inside.extend(tree.parent(key)),
                // Which one is chosen is told of the choice.
                "gui-select" | "gui-tabs" => self.spoken.extend(vocabulary::elements(tree, key)),
                _ => {}
            }
        }
        // The text inside a control is its name, and that of a choice may be
        // the value of its select.
        for &key in changes.changed.iter().chain(&changes.structure) {
            let mut around = Some(key);
            while let Some(at) = around {
                let node = tree.node(at);
                if vocabulary::tag(node) == "gui-select"
                    || semantics::element(node).is_some_and(|known| known.named_by_text)
                {
                    self.spoken.insert(at);
                }
                around = tree.parent(at);
            }
        }
    }
}

/// All that is said of a node.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spoken {
    /// As a specification names it.
    pub role: &'static str,
    pub name: String,
    pub value: Option<String>,
    pub placeholder: String,
    /// The value, the least, the most and the step.
    pub range: Option<[f64; 4]>,
    pub checked: Option<bool>,
    pub pressed: Option<bool>,
    pub selected: Option<bool>,
    pub expanded: Option<bool>,
    pub enabled: bool,
    pub read_only: bool,
    /// Whether text can have several lines.
    pub many: bool,
    /// Whether the keyboard can rest here.
    pub focusable: bool,
    /// Whether a tab can be closed.
    pub closable: bool,
    /// The place of a list's row, from 1, and how many rows there are.
    pub row: Option<(usize, usize)>,
}

/// What assistive technology asks of a node.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Click,
    Focus,
    /// Close a tab.
    Close,
    /// Take this text, or this number.
    Set(String),
}

type Tell = Rc<dyn Fn(&mut AppView, &mut Window, &mut Context<AppView>)>;

/// A mirror that follows the view.
pub(crate) struct Follower {
    pub news: News,
    tell: Tell,
    /// The control whose focus showed last time, which holds popovers open.
    shown: Option<Key>,
}

impl Shared {
    /// Note something for the mirror, if there is one.
    pub(crate) fn note(&self, note: impl FnOnce(&mut News)) {
        if let Some(follower) = &mut *self.follower.borrow_mut() {
            note(&mut follower.news);
        }
    }
}

impl AppView {
    /// Call `tell` after each frame, once it is drawn.
    pub fn follow(
        &mut self,
        tell: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let mut news = News::default();
        news.inside.insert(ROOT);
        *self.shared.follower.borrow_mut() = Some(Follower {
            news,
            tell: Rc::new(tell),
            shown: None,
        });
        cx.notify();
    }

    /// Have the follower told of the frame that is about to be drawn.
    pub(crate) fn tell_follower(&self, window: &Window, cx: &mut Context<Self>) {
        let Some(tell) = self
            .shared
            .follower
            .borrow()
            .as_ref()
            .map(|it| it.tell.clone())
        else {
            return;
        };
        cx.defer_in(window, move |view, window, cx| tell(view, window, cx));
    }

    /// What changed since the last call.
    pub fn news(&self, window: &Window) -> News {
        let shared = &self.shared;
        let shown = shared
            .shows_focus(window)
            .then(|| shared.focused(window))
            .flatten();
        let mut follower = shared.follower.borrow_mut();
        let Some(follower) = &mut *follower else {
            return News::default();
        };
        let mut news = std::mem::take(&mut follower.news);
        let before = std::mem::replace(&mut follower.shown, shown);
        if before != shown {
            // A popover may show while the focus is inside it.
            let session = shared.session.borrow();
            let tree = session.tree();
            for key in [before, shown].into_iter().flatten() {
                let mut around = Some(key).filter(|&key| tree.contains(key));
                while let Some(at) = around {
                    if vocabulary::tag(tree.node(at)) == "gui-popover" {
                        news.inside.insert(at);
                    }
                    around = tree.parent(at);
                }
            }
        }
        news
    }

    /// The elements inside `key` that a person can come to: not what is
    /// closed or folded away, nor the rows that a list has not mounted. What
    /// is inside a control is part of its name.
    pub fn in_sight(&self, key: Key, window: &Window) -> Vec<Key> {
        let session = self.shared.session.borrow();
        let tree = session.tree();
        let node = tree.node(key);
        let whole = semantics::element(node).is_some_and(|known| {
            known.named_by_text || matches!(known.inside, Inside::Nothing | Inside::Text(_))
        });
        if whole {
            return Vec::new();
        }
        let mut inside = semantics::open_children(tree, key, self.closed(tree, key, window));
        inside.retain(|&child| {
            let node = tree.node(child);
            // A shape without a name is part of the picture.
            semantics::element(node).is_some_and(|known| known.role.is_some())
                && (vocabulary::tag(node) != "gui-shape" || node.attr("label").is_some())
        });
        if vocabulary::tag(node) == "gui-list" {
            let lists = self.shared.lists.borrow();
            let seen = lists.get(&key).map_or((0, 0), |list| list.seen.get());
            inside.retain(|&row| {
                let at = lists.get(&key).and_then(|list| list.index_of(row));
                at.is_some_and(|at| seen.0 <= at && at < seen.1)
            });
        }
        inside
    }

    /// What is said of the element at `key`.
    pub fn spoken(&self, key: Key) -> Option<Spoken> {
        let session = self.shared.session.borrow();
        let tree = session.tree();
        if !tree.contains(key) {
            return None;
        }
        let node = tree.node(key);
        let known = semantics::element(node)?;
        let around = tree.parent(key).map(|parent| (parent, tree.node(parent)));
        let is = |name| node.attr(name).map(|word| word == "true");
        let number = |name, usual| controls::number(node, name, usual);
        let mut spoken = Spoken {
            role: known.role_name,
            name: semantics::name(tree, key),
            checked: is("checked"),
            pressed: is("pressed"),
            enabled: semantics::enabled(node),
            read_only: node.attr("read-only").is_some(),
            focusable: known.focusable,
            ..Spoken::default()
        };
        match known.tag {
            "gui-text-field" | "gui-text-area" => {
                spoken.value = Some(node.attr("value").unwrap_or_default().to_owned());
                spoken.placeholder = node.attr("placeholder").unwrap_or_default().to_owned();
                spoken.many = known.tag == "gui-text-area";
            }
            "gui-slider" => {
                let (min, max) = (number("min", 0.), number("max", 100.));
                spoken.value = node.attr("value").map(str::to_owned);
                spoken.range = Some([number("value", min), min, max, number("step", 1.)]);
            }
            "gui-split" => {
                let max = number("max", f64::MAX);
                spoken.value = node.attr("size").map(str::to_owned);
                spoken.range = Some([number("size", 0.), number("min", 0.), max, 1.]);
            }
            "gui-select" => {
                let chosen = node.attr("value").and_then(|value| {
                    vocabulary::elements(tree, key)
                        .find(|&option| tree.node(option).attr("value") == Some(value))
                });
                spoken.value =
                    Some(chosen.map_or_else(String::new, |option| semantics::text(tree, option)));
                spoken.placeholder = node.attr("placeholder").unwrap_or_default().to_owned();
                spoken.expanded = Some(self.shared.lit(key).is_some());
            }
            "gui-menu" => spoken.expanded = Some(self.shared.lit(key).is_some()),
            "gui-option" | "gui-tab" => {
                let value = around.and_then(|(_, around)| around.attr("value"));
                spoken.selected = Some(node.attr("value") == value);
                spoken.closable = node.attr("closable").is_some()
                    && around.is_some_and(|(_, tabs)| tabs.listens("close"));
            }
            _ => {}
        }
        if let Some((list, _)) = around.filter(|(_, node)| vocabulary::tag(node) == "gui-list") {
            let lists = self.shared.lists.borrow();
            spoken.row = lists
                .get(&list)
                .and_then(|list| Some((list.index_of(key)? + 1, list.count)));
        }
        Some(spoken)
    }

    /// The element that the keyboard acts on: the lit choice of an open menu
    /// or select, the chosen one of the tabs, or else the control itself.
    pub fn focus_point(&self, window: &Window) -> Option<Key> {
        let key = self.focused(window)?;
        let session = self.shared.session.borrow();
        let tree = session.tree();
        if !tree.contains(key) {
            return None;
        }
        if let Some(at) = self.shared.lit(key) {
            return vocabulary::elements(tree, key).nth(at).or(Some(key));
        }
        let node = tree.node(key);
        let chosen = (vocabulary::tag(node) == "gui-tabs").then(|| {
            vocabulary::elements(tree, key)
                .find(|&tab| tree.node(tab).attr("value") == node.attr("value"))
        });
        chosen.flatten().or(Some(key))
    }

    /// Do what assistive technology asks of an element, as the person's own
    /// click, focus or typing would.
    pub fn ask(&mut self, key: Key, ask: Ask, window: &mut Window, cx: &mut Context<Self>) {
        let (tag, around) = {
            let session = self.shared.session.borrow();
            let tree = session.tree();
            if self.shared.still.is_some() || !tree.contains(key) {
                return;
            }
            let node = tree.node(key);
            // A control can be read and not used while it is disabled.
            if !matches!(node.kind, Kind::Element(_)) || !semantics::enabled(node) {
                return;
            }
            let tag = semantics::element(node).map_or("", |known| known.tag);
            (tag, tree.parent(key))
        };
        // A press gives a control the keyboard before it does anything else.
        if matches!(ask, Ask::Click | Ask::Focus) {
            self.focus_asked(key, tag, around, window, cx);
        }
        match (ask, tag) {
            (Ask::Focus, _) => {}
            (Ask::Set(text), "gui-text-field" | "gui-text-area") => {
                let editor = {
                    let session = self.shared.session.borrow();
                    self.shared.editor(key, session.tree().node(key), cx)
                };
                editor.update(cx, |editor, cx| editor.replace(&text, window, cx));
            }
            // The controls reach the view by its handle, which is in use here.
            (ask, _) => {
                let shared = self.shared.clone();
                window.defer(cx, move |window, cx| match ask {
                    Ask::Click => controls::click(&shared, key, Default::default(), window, cx),
                    Ask::Close => controls::close_tab(&shared, key, window, cx),
                    Ask::Set(word) => controls::set_number(&shared, key, &word, window, cx),
                    Ask::Focus => unreachable!("the focus is taken care of"),
                });
            }
        }
    }

    fn focus_asked(
        &mut self,
        key: Key,
        tag: &str,
        around: Option<Key>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let control = match (tag, around) {
            ("gui-tab" | "gui-option" | "gui-menu-item", Some(around)) => around,
            _ => key,
        };
        let focusable = {
            let session = self.shared.session.borrow();
            semantics::element(session.tree().node(control)).is_some_and(|known| known.focusable)
        };
        if focusable && self.focused(window) != Some(control) {
            self.focus_revealed(control, window, cx);
        }
    }
}
