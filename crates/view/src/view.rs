//! The one view of an application.

use crate::look::{Fonts, Theme};
use crate::observe::{Made, Observed};
use crate::part::{Draw, Shared};
use crate::semantics::{self, Place};
use crate::vocabulary;
use gpui::{
    App, Context, InteractiveElement, IntoElement, KeyDownEvent, Render, Styled, Window,
    WindowAppearance, div, px,
};
use roc_gui_wire::Result;
use roc_gui_wire::batch::{Effect, RefOp};
use roc_gui_wire::event::{self, KeyPress, Modifiers};
use roc_gui_wire::keymap;
use roc_gui_wire::session::Session;
use roc_gui_wire::tree::{Key, Kind, ROOT, Tree};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

/// What the view leaves to the process that runs it.
pub trait Host {
    /// Perform an effect that is not the view's own.
    fn perform(&self, effect: Effect, cx: &mut App);
    /// The application can't go on. `reason` is a sentence for a developer.
    fn fault(&self, reason: &str, cx: &mut App);
    /// Whether the person's primary shortcut key is Command, and not Control.
    /// A browser learns this only when it runs.
    fn primary_is_command(&self) -> bool;
}

pub struct AppView {
    shared: Rc<Shared>,
}

impl AppView {
    pub fn new(
        session: Rc<RefCell<Session>>,
        host: Rc<dyn Host>,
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
        let mut view = Self {
            shared: Rc::new(Shared {
                session,
                host,
                app: cx.weak_entity(),
                rest,
                fonts: Fonts::new(cx),
                places: RefCell::default(),
                focus: RefCell::default(),
                parts: RefCell::default(),
                made: Made::default(),
            }),
        };
        view.settle(Ok(()), window, cx);
        view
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

    /// The node that holds keyboard focus.
    pub fn focused(&self, window: &Window) -> Option<Key> {
        self.shared
            .focus
            .borrow()
            .iter()
            .find(|(_, handle)| handle.is_focused(window))
            .map(|(&key, _)| key)
    }

    pub fn focus_key(&mut self, key: Key, window: &mut Window, cx: &mut App) {
        let handle = self.shared.focus(key, cx);
        window.focus(&handle, cx);
    }

    /// Route an event to the application and take in what it changed.
    pub(crate) fn deliver(
        &mut self,
        key: Key,
        name: &str,
        payload: impl FnOnce(u8) -> Vec<u8>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = self
            .shared
            .session
            .borrow_mut()
            .deliver(key, name, payload)
            .map(|_| ());
        self.settle(result, window, cx);
    }

    /// Take in the changes of the turns so far, then perform their effects.
    /// Every caller that ran a turn ends here.
    pub fn settle(&mut self, result: Result<()>, window: &mut Window, cx: &mut Context<Self>) {
        let result = result.and_then(|()| self.take_in(cx));
        if let Err(reason) = result {
            self.shared.host.clone().fault(&reason, cx);
            return;
        }
        let effects = self.shared.session.borrow_mut().take_effects();
        for effect in effects {
            match effect {
                Effect::Reference { op, target } => {
                    if let Some(key) =
                        target.filter(|&key| self.shared.session.borrow().tree().contains(key))
                    {
                        match op {
                            RefOp::Focus | RefOp::FocusSelect | RefOp::FocusWithoutScroll => {
                                self.focus_key(key, window, cx)
                            }
                            RefOp::Blur => window.focus(&self.shared.rest, cx),
                            _ => {}
                        }
                    }
                }
                other => self.shared.host.clone().perform(other, cx),
            }
        }
    }

    fn take_in(&mut self, cx: &mut Context<Self>) -> Result<()> {
        let shared = self.shared.clone();
        let mut session = shared.session.borrow_mut();
        while session.run_opportunity()? {}
        let start = session.recorder().now();
        let changes = session.take_changes();
        let tree = session.tree();
        for &key in &changes.changed {
            vocabulary::check(tree.node(key))?;
        }
        for &key in &changes.removed {
            shared.forget(key);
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
            .collect::<BTreeSet<_>>();
        for key in stale {
            if !tree.contains(key) {
                continue;
            }
            match shared.part_of(tree, key) {
                Some(part) => part.update(cx, |_, cx| cx.notify()),
                None => cx.notify(),
            }
        }
        session.taken_in(start, &changes);
        Ok(())
    }

    /// Take a key press that no control took: a shortcut first, and then Tab,
    /// which moves the focus.
    fn key_down(&mut self, press: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.hear(press, window, cx) {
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

    /// Move the focus to the next or the previous control in reading order,
    /// and around at the end.
    fn step_focus(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let stops = {
            let session = self.shared.session.borrow();
            let places = self.shared.places.borrow();
            semantics::stops(session.tree())
                .into_iter()
                .filter(|key| places.contains_key(key))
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
    }

    /// Offer a key press to the shortcuts of the whole window, the most
    /// recently mounted first. Answers whether one took it.
    fn hear(&mut self, press: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let pressed = modifiers(&press.keystroke.modifiers);
        let key = wire_key(&press.keystroke);
        let command = self.shared.host.primary_is_command();
        let heard = {
            let session = self.shared.session.borrow();
            let tree = session.tree();
            tree.document_key_listeners("keydown")
                .find_map(|(at, node, listener)| {
                    let entries = keymap::decode(tree.node(at).attr("keymap-down")?).ok()?;
                    let entry = entries.into_iter().find(|entry| match &entry.chord {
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

impl Render for AppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::new(is_dark(window));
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
            }));
        let children = tree.node(ROOT).children.to_vec();
        let root = Draw::new(&self.shared, tree, window).root(root, &children, cx);
        Observed::new(root, drawing, &self.shared.made, began)
    }
}

pub fn is_dark(window: &Window) -> bool {
    matches!(
        window.appearance(),
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    )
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
