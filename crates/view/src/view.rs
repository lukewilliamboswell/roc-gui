//! The one view of an application.

use crate::look::{self, Surround};
use crate::observe::{Made, Observed};
use crate::semantics::{self, Place};
use crate::vocabulary;
use gpui::{
    AnyElement, App, Bounds, ClickEvent, Context, Div, Element, ElementId, FlexDirection,
    FocusHandle, GlobalElementId, InspectorElementId, InteractiveElement, IntoElement,
    KeyDownEvent, LayoutId, ParentElement, Pixels, Render, Role, SharedString, Stateful,
    StatefulInteractiveElement, Styled, Window, WindowAppearance, div, px, rgb,
};
use roc_gui_wire::Result;
use roc_gui_wire::batch::{Effect, RefOp};
use roc_gui_wire::event::{self, KeyPress, Modifiers};
use roc_gui_wire::keymap;
use roc_gui_wire::session::Session;
use roc_gui_wire::tree::{Key, Kind, Node, ROOT, Tree};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// What the view leaves to the process that runs it.
pub trait Host {
    /// Perform an effect that is not the view's own.
    fn perform(&self, effect: Effect, cx: &mut App);
    /// Every effect of the turns so far is performed.
    fn settled(&self) {}
    /// The application can't go on. `reason` is a sentence for a developer.
    fn fault(&self, reason: &str, cx: &mut App);
}

type Places = Rc<RefCell<HashMap<Key, Place>>>;

pub struct AppView {
    session: Rc<RefCell<Session>>,
    host: Rc<dyn Host>,
    focus: HashMap<Key, FocusHandle>,
    places: Places,
    /// How many element trees this view has built.
    renders: u64,
    made: Made,
}

impl AppView {
    pub fn new(
        session: Rc<RefCell<Session>>,
        host: Rc<dyn Host>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe_window_appearance(window, |_, _, cx| cx.notify())
            .detach();
        let mut view = Self {
            session,
            host,
            focus: HashMap::new(),
            places: Places::default(),
            renders: 0,
            made: Made::default(),
        };
        view.settle(Ok(()), window, cx);
        view
    }

    pub fn session(&self) -> &Rc<RefCell<Session>> {
        &self.session
    }

    pub fn renders(&self) -> u64 {
        self.renders
    }

    /// Counts the elements of each frame.
    pub fn made(&self) -> &Made {
        &self.made
    }

    /// Where `key` was last laid out, if it was.
    pub fn place(&self, key: Key) -> Option<Place> {
        self.places.borrow().get(&key).copied()
    }

    /// The node that holds keyboard focus.
    pub fn focused(&self, window: &Window) -> Option<Key> {
        self.focus
            .iter()
            .find(|(_, handle)| handle.is_focused(window))
            .map(|(&key, _)| key)
    }

    pub fn focus_key(&mut self, key: Key, window: &mut Window, cx: &mut App) {
        let handle = self
            .focus
            .entry(key)
            .or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone();
        window.focus(&handle, cx);
    }

    /// Route an event to the application and take in what it changed.
    fn deliver(
        &mut self,
        key: Key,
        name: &str,
        payload: impl FnOnce(u8) -> Vec<u8>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = self
            .session
            .borrow_mut()
            .deliver(key, name, payload)
            .map(|_| ());
        self.settle(result, window, cx);
    }

    /// Take in the changes of the turns so far, then perform their effects.
    /// Every caller that ran a turn ends here.
    pub fn settle(&mut self, result: Result<()>, window: &mut Window, cx: &mut Context<Self>) {
        let result = result.and_then(|()| {
            // A batch that the view refuses is applied already. Stop the
            // session, so that nothing reads its tree as a healthy one.
            self.take_in()
                .inspect_err(|reason| self.session.borrow_mut().stop(reason))
        });
        if let Err(reason) = result {
            self.host.clone().fault(&reason, cx);
            return;
        }
        let effects = self.session.borrow_mut().take_effects();
        for effect in effects {
            match effect {
                Effect::Reference { op, target } => {
                    if let Some(key) =
                        target.filter(|&key| self.session.borrow().tree().contains(key))
                    {
                        match op {
                            RefOp::Focus | RefOp::FocusSelect | RefOp::FocusWithoutScroll => {
                                self.focus_key(key, window, cx)
                            }
                            RefOp::Blur => window.blur(cx),
                            _ => {}
                        }
                    }
                }
                other => self.host.clone().perform(other, cx),
            }
        }
        self.host.settled();
    }

    fn take_in(&mut self) -> Result<()> {
        let mut session = self.session.borrow_mut();
        while session.run_opportunity()? {}
        let start = session.recorder().now();
        let changes = session.take_changes();
        for &key in &changes.changed {
            vocabulary::check(session.tree().node(key))?;
        }
        let mut places = self.places.borrow_mut();
        for key in &changes.removed {
            self.focus.remove(key);
            places.remove(key);
        }
        session.taken_in(start, &changes);
        Ok(())
    }

    /// Offer a key press to the shortcuts of the whole window, the most
    /// recently mounted first.
    fn hear(&mut self, press: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let pressed = modifiers(&press.keystroke.modifiers);
        let key = wire_key(&press.keystroke);
        let heard = {
            let session = self.session.borrow();
            let tree = session.tree();
            tree.document_key_listeners("keydown")
                .find_map(|(at, node, listener)| {
                    let entries = keymap::decode(tree.node(at).attr("keymap-down")?).ok()?;
                    let entry = entries.into_iter().find(|entry| match &entry.chord {
                        Some(chord) => {
                            keymap::hears(chord, &key, pressed, cfg!(target_os = "macos"))
                        }
                        None => true,
                    })?;
                    Some((node, listener, entry))
                })
        };
        let Some((node, listener, entry)) = heard else {
            return;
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
            .session
            .borrow_mut()
            .event(node, listener.handler, &payload);
        self.settle(result, window, cx);
        cx.notify();
    }

    fn element(
        &mut self,
        tree: &Tree,
        key: Key,
        surround: Surround,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let node = tree.node(key);
        let tag = match &node.kind {
            Kind::Element(tag) => tag.as_str(),
            Kind::Text => return Some(SharedString::from(&node.text).into_any_element()),
            Kind::Comment => return None,
        };
        let base = div().id(ElementId::Integer(key as u64));
        let element = match tag {
            "gui-row" => self.container(base, tree, key, FlexDirection::Row, surround, cx),
            "gui-text" => look::apply(base, node, surround, FlexDirection::Row, true)
                .child(SharedString::from(tree.caption(key))),
            "gui-button" => self.button(base, tree, key, surround, cx),
            "gui-shortcut" => return None,
            _ => self.container(base, tree, key, FlexDirection::Column, surround, cx),
        };
        Some(self.described(element, tree, key, node))
    }

    fn container(
        &mut self,
        base: Stateful<Div>,
        tree: &Tree,
        key: Key,
        direction: FlexDirection,
        surround: Surround,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let node = tree.node(key);
        let mut element = look::apply(base, node, surround, direction, true);
        for &child in &node.children {
            element = element.children(self.element(tree, child, surround, cx));
        }
        element
    }

    fn button(
        &mut self,
        base: Stateful<Div>,
        tree: &Tree,
        key: Key,
        surround: Surround,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let node = tree.node(key);
        let enabled = semantics::enabled(node);
        let mut element = look::apply(
            look::button(base, surround, enabled, node),
            node,
            surround,
            FlexDirection::Row,
            enabled,
        )
        .child(SharedString::from(tree.caption(key)));
        if enabled {
            let handle = self
                .focus
                .entry(key)
                .or_insert_with(|| cx.focus_handle().tab_stop(true))
                .clone();
            element = element
                .track_focus(&handle)
                .focus_visible(|style| style.border_color(rgb(0x0a84ff)))
                .on_click(cx.listener(move |this, click: &ClickEvent, window, cx| {
                    let held = modifiers(&click.modifiers());
                    this.deliver(
                        key,
                        "click",
                        |kind| {
                            if kind == event::kind::CLICK {
                                event::click(held)
                            } else {
                                Vec::new()
                            }
                        },
                        window,
                        cx,
                    );
                    cx.notify();
                }));
        }
        element
    }

    /// Give the element its accessible role and name, and record its place.
    fn described(&self, element: Stateful<Div>, tree: &Tree, key: Key, node: &Node) -> AnyElement {
        let Some(known) = semantics::element(node) else {
            return element.into_any_element();
        };
        self.made.add(known.tag);
        let name = semantics::name(tree, key);
        // A group with no name says nothing to a person.
        let element = match known.role {
            Some(Role::Group) if name.is_empty() => element,
            Some(role) => element.role(role).aria_label(SharedString::from(name)),
            None => element,
        };
        Placed {
            key,
            places: self.places.clone(),
            child: element.into_any_element(),
        }
        .into_any_element()
    }
}

impl Render for AppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        self.made.begin();
        let drawing = self.session.borrow().recorder().begin_frame();
        let began = drawing.as_ref().map_or(0, |drawing| drawing.now());
        let dark = matches!(
            window.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        let surround = Surround { dark };
        let session = self.session.clone();
        let session = session.borrow();
        let tree = session.tree();
        let (paper, ink) = if dark {
            (0x1c1c1e, 0xf2f2f7)
        } else {
            (0xffffff, 0x1c1c1e)
        };
        let mut root = div()
            .id("app")
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(paper))
            .text_color(rgb(ink))
            .text_size(px(14.))
            .on_key_down(
                cx.listener(|this, press: &KeyDownEvent, window, cx| this.hear(press, window, cx)),
            );
        for &child in &tree.node(ROOT).children {
            let is_window =
                matches!(&tree.node(child).kind, Kind::Element(tag) if tag == "gui-window");
            if let Some(element) = self.element(tree, child, surround, cx) {
                root = if is_window {
                    root.child(div().size_full().flex().flex_col().child(element))
                } else {
                    root.child(element)
                };
            }
        }
        Observed::new(root, drawing, &self.made, began)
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

/// Records where its child was laid out.
struct Placed {
    key: Key,
    places: Places,
    child: AnyElement,
}

impl Element for Placed {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.places.borrow_mut().insert(self.key, Place { bounds });
        self.child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}
