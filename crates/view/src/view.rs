//! The one view of an application.

use crate::files::{Files, Given, copied_files};
use crate::look::{Fonts, Theme};
use crate::observe::{Made, Observed};
use crate::part::{Draw, Held, Shared};
use crate::scroll;
use crate::semantics::{self, Closed, Place};
use crate::steps::{Found, Locator};
use crate::vocabulary;
use gpui::{
    App, Bounds, Context, InteractiveElement, IntoElement, KeyDownEvent, Pixels, Render, Styled,
    Task, Window, div, px,
};
use roc_gui_wire::Result;
use roc_gui_wire::batch::{Edge, Effect, RefOp};
use roc_gui_wire::event::{self, KeyPress, Modifiers, kind};
use roc_gui_wire::keymap;
use roc_gui_wire::session::Session;
use roc_gui_wire::tree::{Changes, Key, Kind, ROOT, Tree};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::rc::Rc;

/// What the view leaves to the process that runs it.
pub trait Host {
    /// Perform an effect that is not the view's own.
    fn perform(&self, effect: Effect, cx: &mut App);
    /// Every effect of the turns so far is performed.
    fn settled(&self) {}
    /// The application can't go on. `reason` is a sentence for a developer.
    fn fault(&self, reason: &str, cx: &mut App);
    /// Whether the application may have files of the person at all.
    fn may_take_files(&self) -> bool {
        false
    }
    /// Open what the person gave.
    fn receive(&self, _: Files, _: &mut App) -> Task<Result<Given>> {
        Task::ready(Err("this host takes no files".into()))
    }
    /// The files that the person copied last, if that was files.
    fn copied_files(&self, cx: &mut App) -> Vec<PathBuf> {
        copied_files(cx)
    }
    /// Whether the person's primary shortcut key is Command, and not Control.
    /// A browser learns this only when it runs.
    fn primary_is_command(&self) -> bool;
}

/// What a control tells the program, before it is in the bytes that the
/// listener asked for.
pub enum Say {
    Click(Modifiers),
    Word(String),
    Size(u32, u32),
}

impl Say {
    fn bytes(self, wanted: u8) -> Vec<u8> {
        match (self, wanted) {
            (_, kind::TAP) => Vec::new(),
            (Self::Click(held), _) => event::click(held),
            (Self::Word(word), kind::BOOL) => vec![u8::from(word == "true")],
            (Self::Word(word), _) => word.into_bytes(),
            (Self::Size(width, height), _) => event::size(width, height),
        }
    }
}

/// Where a person types.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Typing {
    /// The caret as it was drawn, beside which an input method opens its
    /// window.
    pub caret: Bounds<Pixels>,
    pub composing: bool,
}

/// Where a revealed element goes in its view, as the wire numbers it.
const NEAREST: u8 = 3;

pub struct AppView {
    pub(crate) shared: Rc<Shared>,
}

impl AppView {
    pub fn new(
        session: Rc<RefCell<Session>>,
        host: Rc<dyn Host>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::open_as(session, host, None, window, cx)
    }

    /// A view of the same session that shows what another one does, and sends
    /// the program nothing.
    pub fn still(
        session: Rc<RefCell<Session>>,
        host: Rc<dyn Host>,
        held: Held,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::open_as(session, host, Some(held), window, cx)
    }

    fn open_as(
        session: Rc<RefCell<Session>>,
        host: Rc<dyn Host>,
        still: Option<Held>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // Every part draws in the colors of the appearance.
        cx.observe_window_appearance(window, |_, window, _| window.refresh())
            .detach();
        // A window sends its keys to whatever has focus, and to nothing when
        // nothing has. The view itself has it whenever no control does, so
        // shortcuts and Tab work from the first frame.
        let rest = cx.focus_handle();
        window.focus(&rest, cx);
        cx.on_focus_lost(window, |view, window, cx| {
            window.focus(&view.shared.rest, cx);
        })
        .detach();
        let held = still.clone().unwrap_or_default();
        let shared = Shared {
            session,
            host,
            app: cx.weak_entity(),
            rest,
            fonts: Fonts::new(cx),
            still,
            dark: Cell::new(held.dark),
            chosen: Cell::default(),
            made: Made::default(),
            places: RefCell::new(held.places),
            handles: RefCell::default(),
            taken: Cell::default(),
            focus: RefCell::default(),
            parts: RefCell::default(),
            scrolls: RefCell::default(),
            barred: RefCell::new(held.barred),
            bars: RefCell::default(),
            lists: RefCell::default(),
            floats: RefCell::default(),
            editors: RefCell::default(),
            images: RefCell::default(),
            sizes: RefCell::default(),
            inside: RefCell::default(),
            hovers: RefCell::default(),
            cards: RefCell::new(held.cards),
            gripped: Cell::default(),
            target: RefCell::default(),
            scrolling: Cell::default(),
            held: Cell::new(held.pressed),
            opened: Cell::new(held.opened),
            dialogs: RefCell::default(),
            follower: RefCell::default(),
        };
        for (key, offset) in held.scrolls {
            shared.scroll(key).set_offset(offset);
        }
        if let Some(key) = held.focus {
            window.focus(&shared.focus(key, cx), cx);
        }
        let mut view = Self {
            shared: Rc::new(shared),
        };
        if view.shared.still.is_none() {
            view.settle(Ok(()), window, cx);
        }
        view
    }

    /// What this view knows beyond the tree.
    pub fn held(&self, window: &Window, cx: &App) -> Held {
        let shared = &self.shared;
        Held {
            focus: shared.focused(window),
            ring: shared.shows_focus(window),
            opened: shared.opened.get(),
            pressed: shared.held.get(),
            cards: shared.cards.borrow().clone(),
            places: shared.places.borrow().clone(),
            scrolls: shared
                .scrolls
                .borrow()
                .iter()
                .map(|(&key, handle)| (key, handle.offset()))
                .collect(),
            barred: shared.barred.borrow().clone(),
            lists: shared
                .lists
                .borrow()
                .iter()
                .map(|(&key, list)| {
                    let top = list.state.logical_scroll_top();
                    (key, (top.item_ix, top.offset_in_item))
                })
                .collect(),
            editors: shared
                .editors
                .borrow()
                .iter()
                .map(|(&key, editor)| (key, editor.read(cx).hold()))
                .collect::<HashMap<_, _>>(),
            dark: Some(shared.is_dark(window)),
        }
    }

    pub fn session(&self) -> &Rc<RefCell<Session>> {
        &self.shared.session
    }

    /// Counts the elements of each frame.
    pub fn made(&self) -> &Made {
        &self.shared.made
    }

    /// Where `key` was last laid out, if it was.
    pub fn place(&self, key: Key) -> Option<Place> {
        self.shared.places.borrow().get(&key).copied()
    }

    /// Whether a list is on its way to a row, which takes it a few frames.
    pub fn moving(&self) -> bool {
        self.shared
            .lists
            .borrow()
            .values()
            .any(crate::list::List::moving)
    }

    /// Where a person takes hold of `key` to drag it: a split by its divider,
    /// and anything else anywhere.
    pub fn handle(&self, key: Key) -> Option<Bounds<Pixels>> {
        let place = self.place(key)?.bounds;
        let handles = self.shared.handles.borrow();
        Some(handles.get(&key).copied().unwrap_or(place))
    }

    /// The part of what [`AppView::handle`] tells that a person can see and
    /// reach: inside the window, inside every scroll and list around it, and
    /// beside their scrollbars.
    pub fn reachable(&self, key: Key, window: &Window) -> Option<Bounds<Pixels>> {
        let mut seen = self.handle(key)?.intersect(&Bounds {
            origin: gpui::Point::default(),
            size: window.viewport_size(),
        });
        let session = self.shared.session.borrow();
        let tree = session.tree();
        let mut inside = key;
        while let Some(around) = tree.parent(inside) {
            match vocabulary::tag(tree.node(around)) {
                "gui-scroll" | "gui-list" => {
                    seen = seen.intersect(&self.place(around)?.bounds);
                    let bars = self.shared.bars.borrow();
                    if let Some(bar) = bars.get(&(around, scroll::DOWN)) {
                        seen.size.width = seen.size.width.min(bar.left() - seen.left());
                    }
                    if let Some(bar) = bars.get(&(around, scroll::ACROSS)) {
                        seen.size.height = seen.size.height.min(bar.top() - seen.top());
                    }
                }
                // What these open floats above everything around them.
                "gui-select" | "gui-menu" => break,
                "gui-popover" if vocabulary::elements(tree, around).next() != Some(inside) => break,
                _ => {}
            }
            if vocabulary::tag(tree.node(inside)) == "gui-dialog" {
                break;
            }
            inside = around;
        }
        (seen.size.width > Pixels::ZERO && seen.size.height > Pixels::ZERO).then_some(seen)
    }

    /// Whether typing goes into a text field.
    pub fn takes_text(&self, window: &Window) -> bool {
        self.focused(window)
            .is_some_and(|key| self.shared.editors.borrow().contains_key(&key))
    }

    /// The text field that has the focus, as an input method needs it.
    pub fn typing(&self, window: &Window, cx: &App) -> Option<Typing> {
        let key = self.focused(window)?;
        let editors = self.shared.editors.borrow();
        let editor = editors.get(&key)?.read(cx);
        Some(Typing {
            caret: editor.caret_place(),
            composing: editor.is_composing(),
        })
    }

    /// The node that holds keyboard focus.
    pub fn focused(&self, window: &Window) -> Option<Key> {
        self.shared.focused(window)
    }

    /// Whether `key` shows more when it is opened, and whether it is open.
    pub fn expanded(&self, key: Key, window: &Window) -> Option<bool> {
        let session = self.shared.session.borrow();
        let tag = vocabulary::tag(session.tree().node(key));
        matches!(tag, "gui-select" | "gui-menu" | "gui-popover")
            .then(|| self.closed(session.tree(), key, window) == Closed::No)
    }

    pub(crate) fn closed(&self, tree: &Tree, key: Key, window: &Window) -> Closed {
        let shows = self.shared.shows_focus(window);
        let focused = shows.then(|| self.shared.focused(window)).flatten();
        self.shared.closed(tree, key, focused)
    }

    /// The elements in sight that a locator finds. What a closed menu holds is
    /// not there for a person, and so not for a locator.
    pub fn find(&self, at: &Locator, window: &Window) -> Found {
        let session = self.shared.session.borrow();
        let tree = session.tree();
        at.find(tree, &|key| self.closed(tree, key, window))
    }

    /// Whether the window is dark now.
    pub fn is_dark(&self, window: &Window) -> bool {
        self.shared.is_dark(window)
    }

    /// Take this for what the system says, or `None` for what it does say. An
    /// application that chose its appearance keeps it.
    pub fn set_dark(&mut self, dark: Option<bool>, window: &mut Window) {
        self.shared.dark.set(dark);
        window.refresh();
    }

    pub fn focus_key(&mut self, key: Key, window: &mut Window, cx: &mut App) {
        let handle = self.shared.focus(key, cx);
        window.focus(&handle, cx);
    }

    pub(crate) fn focus_revealed(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_key(key, window, cx);
        self.reveal_drawn(key, [NEAREST; 2], window, cx);
    }

    /// Draw the part that shows `key` again.
    pub(crate) fn redraw(&mut self, key: Key, cx: &mut Context<Self>) {
        let session = self.shared.session.borrow();
        let tree = session.tree();
        if !tree.contains(key) {
            return;
        }
        match self.shared.part_of(tree, key) {
            Some(part) => part.update(cx, |_, cx| cx.notify()),
            None => cx.notify(),
        }
    }

    /// Tell the program what happened at `key`, if it listens there.
    pub(crate) fn say(
        &mut self,
        key: Key,
        name: &str,
        say: Say,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shared.still.is_some() {
            return;
        }
        let result = {
            let mut session = self.shared.session.borrow_mut();
            let tree = session.tree();
            if !tree.contains(key) || !tree.node(key).listens(name) {
                return;
            }
            session.deliver(key, name, |kind| say.bytes(kind))
        };
        self.settle(result.map(|_| ()), window, cx);
    }

    /// Give the program what a person typed into the editor at `key`, and then
    /// show what it made of that.
    pub(crate) fn edited(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.shared.editors.borrow().get(&key).cloned();
        let Some(editor) = editor.filter(|editor| !editor.read(cx).is_composing()) else {
            return;
        };
        let text = editor.read(cx).text().to_owned();
        let result = self
            .shared
            .session
            .borrow_mut()
            .edit(key, "value", "input", &text);
        // The tree takes the text without a word from the program.
        self.shared.note(|news| {
            news.spoken.insert(key);
        });
        self.settle(result.map(|_| ()), window, cx);
        self.show_value(key, window, cx);
    }

    /// Show in the editor at `key` what the program has there.
    fn show_value(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.shared.editors.borrow().get(&key).cloned();
        let text = {
            let session = self.shared.session.borrow();
            let tree = session.tree();
            tree.contains(key)
                .then(|| tree.node(key).attr("value").unwrap_or_default().to_owned())
        };
        if let (Some(editor), Some(text)) = (editor, text) {
            editor.update(cx, |editor, cx| editor.show(&text, window, cx));
        }
    }

    /// Open the menu or select at a key, or close the one that is open.
    pub(crate) fn open(&mut self, now: Option<(Key, usize)>, cx: &mut Context<Self>) {
        let before = self.shared.opened.replace(now);
        let owner = |opened: Option<(Key, usize)>| opened.map(|(key, _)| key);
        if let Some(key) = owner(before).filter(|_| owner(before) != owner(now)) {
            let session = self.shared.session.borrow();
            let tree = session.tree();
            self.shared.floats.borrow_mut().remove(&key);
            if tree.contains(key) {
                for &child in &tree.node(key).children {
                    self.shared.hide(tree, child);
                }
            }
        }
        for key in [owner(before), owner(now)].into_iter().flatten() {
            self.shared.note(|news| {
                news.spoken.insert(key);
                news.inside.insert(key);
            });
            self.redraw(key, cx);
        }
    }

    /// The list at `key` has been laid out: go on to where it was told to go,
    /// and ask the program for the rows that are in sight and missing.
    pub(crate) fn fill_list(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        let (again, wanted) = match self.shared.lists.borrow_mut().get_mut(&key) {
            Some(list) => (list.correct(), list.wanted()),
            None => return,
        };
        if again {
            self.redraw(key, cx);
        }
        if let Some((start, count)) = wanted {
            let say = Say::Word(format!("{start} {count}"));
            self.say(key, "window", say, window, cx);
        }
    }

    /// Take in the changes of the turns so far, then perform their effects.
    /// Every caller that ran a turn ends here.
    pub fn settle(&mut self, result: Result<()>, window: &mut Window, cx: &mut Context<Self>) {
        let result = result.and_then(|()| {
            // A batch that the view refuses is applied already. Stop the
            // session, so that nothing reads its tree as a healthy one.
            self.take_in(window, cx)
                .inspect_err(|reason| self.shared.session.borrow_mut().stop(reason))
        });
        if let Err(reason) = result {
            self.shared.host.clone().fault(&reason, cx);
            return;
        }
        let effects = self.shared.session.borrow_mut().take_effects();
        for effect in effects {
            match effect {
                Effect::Reference { op, target } => {
                    let there = |&key: &Key| self.shared.session.borrow().tree().contains(key);
                    if let Some(key) = target.filter(there) {
                        self.refer(op, key, window, cx);
                    }
                }
                other => self.shared.host.clone().perform(other, cx),
            }
        }
        self.shared.host.settled();
    }

    fn take_in(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let shared = self.shared.clone();
        let mut session = shared.session.borrow_mut();
        while session.run_opportunity()? {}
        let start = session.recorder().now();
        let changes = session.take_changes();
        let tree = session.tree();
        for &key in &changes.changed {
            vocabulary::check(tree, key)?;
            vocabulary::check_page(tree, key)?;
            let tag = vocabulary::tag(tree.node(key));
            if matches!(tag, "gui-drop-zone" | "gui-paste-files") && !shared.host.may_take_files() {
                let builder = tag["gui-".len()..].replace('-', "_");
                return Err(format!(
                    "the application shows a `Ui.{builder}`, which needs `Grants.files`"
                ));
            }
        }
        for &key in changes.structure.iter().chain(&changes.changed) {
            if tree.contains(key) {
                vocabulary::check_inside(tree, key)?;
                vocabulary::check_page(tree, key)?;
            }
        }
        shared.note(|news| news.take_in(tree, &changes));
        self.follow_dialogs(tree, &changes, window, cx);
        // GPUI tells of a lost focus once for a focus that a frame has shown.
        // A control can take the focus and lose it again between two frames.
        let holds = |key: &Key| {
            (shared.focus.borrow().get(key)).is_some_and(|handle| handle.is_focused(window))
        };
        let off = |key: &&Key| !semantics::enabled(tree.node(**key));
        let unable = changes.changed.iter().filter(off);
        if changes.removed.iter().chain(unable).any(holds) {
            window.focus(&shared.rest, cx);
        }
        for &key in &changes.removed {
            shared.forget(key);
        }
        let mut edited = Vec::new();
        for &key in &changes.changed {
            // The source of a picture may be another one now.
            shared.images.borrow_mut().remove(&key);
            if shared.editors.borrow().contains_key(&key) {
                edited.push(key);
            }
            if vocabulary::tag(tree.node(key)) == "gui-window" {
                let title = tree.node(key).attr("title").unwrap_or_default();
                window.set_window_title(title);
                let chosen = tree.node(key).attr("appearance").map(|word| word == "dark");
                if shared.chosen.replace(chosen) != chosen {
                    window.refresh();
                }
            }
        }
        let moved = changes.moved.iter().filter_map(|&key| tree.parent(key));
        let stale = changes
            .changed
            .iter()
            .copied()
            // A part's own size and style belong partly to the part around it.
            .flat_map(|key| [Some(key), tree.parent(key)])
            .flatten()
            .chain(changes.structure.iter().copied())
            .chain(moved)
            .filter(|&key| tree.contains(key))
            .collect::<BTreeSet<_>>();
        for &key in &stale {
            match shared.part_of(tree, key) {
                Some(part) => part.update(cx, |_, cx| cx.notify()),
                None => cx.notify(),
            }
        }
        // A list keeps the heights of its rows, and these may have others now.
        for key in stale {
            let mut row = key;
            while let Some(parent) = tree.parent(row) {
                if let Some(list) = shared.lists.borrow().get(&parent)
                    && let Some(at) = list.index_of(row)
                {
                    list.state.remeasure_items(at..at + 1);
                }
                row = parent;
            }
        }
        session.taken_in(start, &changes);
        drop(session);
        for key in edited {
            self.show_value(key, window, cx);
        }
        Ok(())
    }

    /// Move the focus into a dialog that opened, and back out of one that is
    /// gone.
    fn follow_dialogs(
        &self,
        tree: &Tree,
        changes: &Changes,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut dialogs = self.shared.dialogs.borrow_mut();
        let mut back = None;
        while let Some(&(key, before)) = dialogs.last()
            && !tree.contains(key)
        {
            dialogs.pop();
            back = Some(before);
        }
        dialogs.retain(|&(key, _)| tree.contains(key));
        if let Some(before) = back {
            let handle = before.filter(|&key| tree.contains(key)).map_or_else(
                || self.shared.rest.clone(),
                |key| self.shared.focus(key, cx),
            );
            window.focus(&handle, cx);
        }
        for &key in &changes.changed {
            let known = dialogs.iter().any(|&(dialog, _)| dialog == key);
            if known || vocabulary::tag(tree.node(key)) != "gui-dialog" {
                continue;
            }
            dialogs.push((key, self.shared.focused(window)));
            let first = semantics::stops(tree, key, &|_| Closed::No)
                .first()
                .copied()
                .unwrap_or(key);
            window.focus(&self.shared.focus(first, cx), cx);
        }
    }

    /// Do what the program asks of one element.
    fn refer(&mut self, op: RefOp, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        match op {
            RefOp::Focus => self.focus_revealed(key, window, cx),
            RefOp::FocusWithoutScroll => self.focus_key(key, window, cx),
            RefOp::FocusSelect => {
                self.focus_key(key, window, cx);
                let editor = {
                    let session = self.shared.session.borrow();
                    let node = session.tree().node(key);
                    matches!(vocabulary::tag(node), "gui-text-field" | "gui-text-area")
                        .then(|| self.shared.editor(key, node, cx))
                };
                if let Some(editor) = editor {
                    editor.update(cx, |editor, cx| editor.select_all(window, cx));
                }
                self.reveal_drawn(key, [NEAREST; 2], window, cx);
            }
            RefOp::Blur => window.focus(&self.shared.rest, cx),
            RefOp::ApplyValue => self.show_value(key, window, cx),
            RefOp::IntoView { block, inline, .. } => {
                self.reveal_drawn(key, [inline, block], window, cx)
            }
            RefOp::ScrollTo { top, left, .. } => self.scroll_edge(key, top, left, cx),
        }
    }

    fn scroll_edge(&mut self, key: Key, top: Edge, left: Edge, cx: &mut Context<Self>) {
        let to = |edge, most: Pixels| match edge {
            Edge::Keep => None,
            Edge::Start => Some(px(0.)),
            Edge::End => Some(most),
            Edge::At(at) => Some(px(at as f32)),
        };
        if let Some(list) = self.shared.lists.borrow_mut().get_mut(&key) {
            let reach = crate::list::List::reach(&list.state);
            match top {
                Edge::End => list.go_to_end(),
                Edge::Start => list.reveal_row(0),
                _ => {
                    if let Some(to) = to(top, reach.most) {
                        list.scroll_by(to - reach.offset);
                    }
                }
            }
        } else if let Some(editor) = self.shared.editors.borrow().get(&key) {
            editor.update(cx, |editor, cx| {
                if let Some(to) = to(top, editor.reach().most) {
                    editor.scroll_to(to, cx);
                }
            });
        } else {
            let handle = self.shared.scroll(key);
            for (across, edge) in [(false, top), (true, left)] {
                if let Some(to) = to(edge, scroll::reach(&handle, across).most) {
                    scroll::scroll_to(&handle, across, to);
                }
            }
        }
        self.redraw(key, cx);
    }

    /// Bring an element into view, once it is drawn if it is new.
    fn reveal_drawn(
        &mut self,
        key: Key,
        align: [u8; 2],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shared.places.borrow().contains_key(&key) {
            self.reveal(key, align, cx);
            return;
        }
        // A row that a list has not drawn has no place until it is in sight.
        self.reveal(key, align, cx);
        cx.on_next_frame(window, move |_, window, cx| {
            // The callbacks run before their frame is drawn.
            cx.on_next_frame(window, move |view, _, cx| view.reveal(key, align, cx));
        });
    }

    /// Scroll whatever is around an element until it is in view. `align` says
    /// where across and down.
    fn reveal(&mut self, key: Key, align: [u8; 2], cx: &mut Context<Self>) {
        let mut stale = Vec::new();
        {
            let session = self.shared.session.borrow();
            let tree = session.tree();
            if !tree.contains(key) {
                return;
            }
            let mut bounds = self.place(key).map(|place| place.bounds);
            let mut row = key;
            while let Some(at) = tree.parent(row) {
                if let Some(list) = self.shared.lists.borrow_mut().get_mut(&at) {
                    if let Some(index) = list.index_of(row) {
                        list.reveal_row(index);
                        stale.push(at);
                    }
                } else if vocabulary::tag(tree.node(at)) == "gui-scroll"
                    && let Some(bounds) = &mut bounds
                {
                    let handle = self.shared.scroll(at);
                    for (across, align) in [(true, align[0]), (false, align[1])] {
                        reveal_in(&handle, across, align, bounds);
                    }
                    stale.push(at);
                }
                row = at;
            }
        }
        for key in stale {
            self.redraw(key, cx);
        }
    }

    /// Take a key press that no control took: a shortcut first, and then Tab,
    /// which moves the focus.
    fn key_down(&mut self, press: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.offer(press, window, cx) {
            return;
        }
        let held = press.keystroke.modifiers;
        if press.keystroke.key == "tab" && !(held.control || held.alt || held.platform) {
            self.step_focus(!held.shift, window, cx);
            // The browser or window system would move focus on its own.
            window.prevent_default();
            cx.stop_propagation();
        }
    }

    /// Take a press of the key that pastes, when files were copied. A text is
    /// for the field that has the focus.
    fn paste_key(&mut self, press: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let held = press.keystroke.modifiers;
        let (primary, other) = if self.shared.host.primary_is_command() {
            (held.platform, held.control)
        } else {
            (held.control, held.platform)
        };
        // A browser gives a page the clipboard only with its own event.
        let is_paste = press.keystroke.key == "v" && primary && !(other || held.alt || held.shift);
        if !is_paste || press.is_held || cfg!(target_family = "wasm") {
            return;
        }
        let copied = self.shared.host.copied_files(cx);
        if self.paste(copied, window, cx) {
            cx.stop_propagation();
        }
    }

    /// Offer a key press to an input method and to the shortcuts. Answers
    /// whether one took it.
    pub(crate) fn offer(
        &mut self,
        press: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let typing = self
            .focused(window)
            .and_then(|key| self.shared.editors.borrow().get(&key).cloned());
        // The input method has the keys until it is done.
        typing
            .as_ref()
            .is_some_and(|editor| editor.read(cx).is_composing())
            || self.hear(press, typing.is_some(), window, cx)
    }

    /// The element that has the window to itself: the topmost dialog, if there
    /// is one.
    pub(crate) fn scope(&self) -> Key {
        self.shared
            .dialogs
            .borrow()
            .last()
            .map_or(ROOT, |&(key, _)| key)
    }

    /// Move the focus to the next or the previous control in reading order,
    /// and around at the end.
    fn step_focus(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let stops = {
            let session = self.shared.session.borrow();
            let tree = session.tree();
            semantics::stops(tree, self.scope(), &|key| self.closed(tree, key, window))
                .into_iter()
                .filter(|&key| self.can_stop(tree, key))
                .collect::<Vec<_>>()
        };
        let Some(last) = stops.len().checked_sub(1) else {
            return;
        };
        let now = self
            .focused(window)
            .and_then(|key| stops.iter().position(|&stop| stop == key));
        let next = match (now, forward) {
            (Some(at), true) if at < last => at + 1,
            (Some(at), false) if at > 0 => at - 1,
            (_, true) => 0,
            (_, false) => last,
        };
        self.focus_key(stops[next], window, cx);
        self.reveal(stops[next], [NEAREST; 2], cx);
    }

    /// Whether the control is there, and does something with the keyboard.
    fn can_stop(&self, tree: &Tree, key: Key) -> bool {
        let places = self.shared.places.borrow();
        if !places.contains_key(&key) {
            // A row just out of sight is drawn when it gets the focus.
            let lists = self.shared.lists.borrow();
            return std::iter::successors(tree.parent(key), |&key| tree.parent(key))
                .any(|at| lists.contains_key(&at) && places.contains_key(&at));
        }
        match vocabulary::tag(tree.node(key)) {
            "gui-scroll" => {
                let handle = self.shared.scroll(key);
                [true, false]
                    .iter()
                    .any(|&across| scroll::reach(&handle, across).most >= px(1.))
            }
            "gui-list" => (self.shared.lists.borrow().get(&key))
                .is_some_and(|list| crate::list::List::reach(&list.state).most >= px(1.)),
            _ => true,
        }
    }

    /// Offer a key press to the shortcuts of the whole window, the most
    /// recently mounted first. Answers whether one took it. While a person is
    /// `typing`, a key that types is not a shortcut.
    fn hear(
        &mut self,
        press: &KeyDownEvent,
        typing: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let pressed = modifiers(&press.keystroke.modifiers);
        let key = wire_key(&press.keystroke);
        let command = self.shared.host.primary_is_command();
        let types =
            typing && key.chars().count() == 1 && !(pressed.ctrl || pressed.alt || pressed.meta);
        if types || self.shared.still.is_some() {
            return false;
        }
        let scope = self.scope();
        let heard = {
            let session = self.shared.session.borrow();
            let tree = session.tree();
            let within = |key| {
                std::iter::successors(Some(key), |&key| tree.parent(key)).any(|at| at == scope)
            };
            tree.document_key_listeners("keydown")
                .filter(|&(at, ..)| within(at))
                .find_map(|(at, node, listener)| {
                    let entries = keymap::decode(tree.node(at).attr("keymap-down")?).ok()?;
                    let entry = entries.into_iter().find(|entry| match &entry.chord {
                        _ if entry.outside_text && typing => false,
                        Some(chord) => keymap::hears(chord, &key, pressed, command),
                        None => true,
                    })?;
                    Some((node, listener, entry))
                })
        };
        let Some((node, listener, entry)) = heard else {
            return false;
        };
        let chord = entry.chord.unwrap_or_else(|| event::Chord {
            key: key.clone(),
            modifiers: pressed,
            primary: false,
        });
        let payload = event::key(&KeyPress {
            key: &key,
            code: "",
            modifiers: pressed,
            repeat: press.is_held,
            composing: false,
            heard: &chord,
        });
        if entry.prevent {
            cx.stop_propagation();
        }
        let result = self
            .shared
            .session
            .borrow_mut()
            .event(node, listener.handler, &payload);
        self.settle(result, window, cx);
        true
    }
}

/// Scroll one view until `bounds` is in it, and move `bounds` along.
fn reveal_in(handle: &gpui::ScrollHandle, across: bool, align: u8, bounds: &mut Bounds<Pixels>) {
    let view = handle.bounds();
    let (low, high, start, end) = if across {
        (bounds.left(), bounds.right(), view.left(), view.right())
    } else {
        (bounds.top(), bounds.bottom(), view.top(), view.bottom())
    };
    let (before, after) = (low - start, high - end);
    let by = match align {
        0 => before,
        1 => (before + after) / 2.,
        2 => after,
        _ if before < px(0.) => before,
        // Its start matters more than its end when it is too large.
        _ => after.min(before).max(px(0.)),
    };
    let from = scroll::reach(handle, across).offset;
    scroll::scroll_to(handle, across, from + by);
    let moved = scroll::reach(handle, across).offset - from;
    if across {
        bounds.origin.x -= moved;
    } else {
        bounds.origin.y -= moved;
    }
}

impl Drop for AppView {
    /// Parts, editors and the scrolling of lists know what they share, which
    /// knows them.
    fn drop(&mut self) {
        self.shared.parts.borrow_mut().clear();
        self.shared.editors.borrow_mut().clear();
        self.shared.lists.borrow_mut().clear();
    }
}

impl Render for AppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.tell_follower(window, cx);
        let theme = Theme::new(self.shared.is_dark(window));
        let session = self.shared.session.borrow();
        self.shared.made.begin();
        let drawing = session.recorder().begin_frame();
        let began = drawing.as_ref().map_or(0, |drawing| drawing.now());
        let tree = session.tree();
        let root = div()
            .id("app")
            .track_focus(&self.shared.rest)
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.paper)
            .text_color(theme.ink)
            .text_size(px(14.))
            .font_family(self.shared.fonts.text.clone())
            .on_key_down(cx.listener(|this, press: &KeyDownEvent, window, cx| {
                this.key_down(press, window, cx)
            }))
            .capture_key_down(cx.listener(|this, press: &KeyDownEvent, window, cx| {
                this.paste_key(press, window, cx)
            }));
        let children = tree.node(ROOT).children.to_vec();
        let root = Draw::new(&self.shared, tree, window).root(root, &children, cx);
        Observed::new(root, drawing, &self.shared.made, began)
    }
}

/// The title and size that the application asks for.
pub struct WindowRequest {
    pub title: String,
    pub width: f32,
    pub height: f32,
}

impl WindowRequest {
    pub fn of(tree: &Tree) -> Self {
        let window = tree
            .node(ROOT)
            .children
            .iter()
            .map(|&key| tree.node(key))
            .find(|node| matches!(&node.kind, Kind::Element(tag) if tag == "gui-window"));
        let number = |name: &str, usual: f32| {
            window
                .and_then(|node| node.attr(name))
                .and_then(|word| word.parse().ok())
                .unwrap_or(usual)
        };
        Self {
            title: window
                .and_then(|node| node.attr("title"))
                .unwrap_or_default()
                .to_owned(),
            width: number("open-width", 960.),
            height: number("open-height", 640.),
        }
    }
}

pub fn modifiers(held: &gpui::Modifiers) -> Modifiers {
    Modifiers {
        ctrl: held.control,
        alt: held.alt,
        shift: held.shift,
        meta: held.platform,
    }
}

/// GPUI's key names as the frontends know them.
fn wire_key(stroke: &gpui::Keystroke) -> String {
    match stroke.key.as_str() {
        "up" => "ArrowUp".into(),
        "down" => "ArrowDown".into(),
        "left" => "ArrowLeft".into(),
        "right" => "ArrowRight".into(),
        "enter" => "Enter".into(),
        "escape" => "Escape".into(),
        "tab" => "Tab".into(),
        "space" => " ".into(),
        "backspace" => "Backspace".into(),
        "delete" => "Delete".into(),
        "home" => "Home".into(),
        "end" => "End".into(),
        "pageup" => "PageUp".into(),
        "pagedown" => "PageDown".into(),
        key if key.len() > 1
            && key.starts_with('f')
            && key[1..].bytes().all(|byte| byte.is_ascii_digit()) =>
        {
            key.to_uppercase()
        }
        key => key.to_owned(),
    }
}
