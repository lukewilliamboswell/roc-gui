//! Parts of the view that draw apart from each other.
//!
//! GPUI replays what a view drew last time unless the view or one inside it
//! has news. A container whose size does not depend on its content can
//! therefore be a view of its own, a part: news inside it can't move anything
//! outside it. Every other element is drawn by the nearest part above it.

use crate::assist::Follower;
use crate::editor::{self, Editor};
use crate::frame::{Frame, Grip, GripId, Phase, Pressed, Ring, Senses, words};
use crate::list::List;
use crate::look::{self, Around, Fonts, State, Theme};
use crate::observe::Made;
use crate::semantics::{self, Closed, Place};
use crate::view::{AppView, Host, Say};
use crate::vocabulary;
use gpui::{
    AccessibleAction, AnyElement, App, AppContext, Bounds, Context, CursorStyle, Div, ElementId,
    Entity, FlexDirection, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent, Modifiers,
    ParentElement, Pixels, Point, Render, RenderImage, Role, ScrollHandle, SharedString, Size,
    Stateful, StatefulInteractiveElement, StyleRefinement, Styled, Toggled, WeakEntity, Window,
    div, px,
};
use roc_gui_wire::session::Session;
use roc_gui_wire::tree::{Key, Kind, Node, Tree};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

/// What a view knows beyond the tree. Another view that takes it over draws
/// the same picture.
#[derive(Clone, Debug, Default)]
pub struct Held {
    pub focus: Option<Key>,
    /// Whether the ring around the focused control shows.
    pub ring: bool,
    pub opened: Option<(Key, usize)>,
    /// The control that a pointer holds down.
    pub pressed: Option<Key>,
    pub cards: HashMap<Key, u8>,
    pub places: HashMap<Key, Place>,
    pub scrolls: HashMap<Key, Point<Pixels>>,
    /// The scrolls that keep room for the bar along their bottom.
    pub barred: HashSet<Key>,
    /// The first row in sight of each list, and how far into it.
    pub lists: HashMap<Key, (usize, Pixels)>,
    pub editors: HashMap<Key, editor::Held>,
    pub dark: Option<bool>,
}

/// What the parts of one window share.
pub struct Shared {
    pub session: Rc<RefCell<Session>>,
    pub host: Rc<dyn Host>,
    pub app: WeakEntity<AppView>,
    /// Has keyboard focus while no control does.
    pub rest: FocusHandle,
    pub fonts: Fonts,
    /// What a still picture shows. It tells the program nothing.
    pub still: Option<Held>,
    /// Whether to be dark, when not as the system says.
    pub dark: Cell<Option<bool>>,
    /// Whether the application wants to be dark or light, whatever the rest.
    pub chosen: Cell<Option<bool>>,
    pub made: Made,
    pub places: RefCell<HashMap<Key, Place>>,
    /// The dividers of splits.
    pub handles: RefCell<HashMap<Key, Bounds<Pixels>>>,
    /// Where the pointer took hold of a divider, and how large its pane was.
    pub taken: Cell<Option<(Point<Pixels>, f64)>>,
    pub focus: RefCell<HashMap<Key, FocusHandle>>,
    pub parts: RefCell<HashMap<Key, Entity<Part>>>,
    pub scrolls: RefCell<HashMap<Key, ScrollHandle>>,
    /// The scrolls whose content is wider than they are, when last laid out.
    /// They keep room for the bar along their bottom.
    pub barred: RefCell<HashSet<Key>>,
    /// Where the scrollbars are that show.
    pub bars: RefCell<HashMap<GripId, Bounds<Pixels>>>,
    pub lists: RefCell<HashMap<Key, List>>,
    /// Where the open panels and dialogs are.
    pub floats: RefCell<HashMap<Key, Bounds<Pixels>>>,
    pub editors: RefCell<HashMap<Key, Entity<Editor>>>,
    /// Decoded pictures, or `None` for bytes that are no picture.
    pub images: RefCell<HashMap<Key, Option<Arc<RenderImage>>>>,
    pub sizes: RefCell<HashMap<Key, (u32, u32)>>,
    /// The boxes that a pointer is in, of those that ask.
    pub inside: RefCell<HashSet<Key>>,
    /// What each canvas was last told of the pointer.
    pub hovers: RefCell<HashMap<Key, String>>,
    /// Which popovers a pointer holds open: 1 by the anchor, 2 by the panel.
    pub cards: RefCell<HashMap<Key, u8>>,
    /// The grip that a press belongs to.
    pub gripped: Cell<Option<GripId>>,
    /// The canvas shape that a press began on.
    pub target: RefCell<Option<String>>,
    /// Where a scrollbar's drag began, and the scroll there.
    pub scrolling: Cell<(Pixels, Pixels)>,
    /// The control that a pointer holds down.
    pub held: Cell<Option<Key>>,
    /// The open menu or select, and its row under the pointer or keyboard.
    pub opened: Cell<Option<(Key, usize)>>,
    /// Open dialogs, the topmost last, and what had focus before each.
    pub dialogs: RefCell<Vec<(Key, Option<Key>)>>,
    /// A mirror of the tree for assistive technology, where the platform
    /// needs one.
    pub(crate) follower: RefCell<Option<Follower>>,
}

impl Shared {
    pub fn focus(&self, key: Key, cx: &App) -> FocusHandle {
        self.focus
            .borrow_mut()
            .entry(key)
            .or_insert_with(|| cx.focus_handle())
            .clone()
    }

    /// Focus shows after a key press and not after a click.
    pub fn shows_focus(&self, window: &Window) -> bool {
        match &self.still {
            Some(held) => held.ring,
            None => window.last_input_was_keyboard(),
        }
    }

    pub fn focused(&self, window: &Window) -> Option<Key> {
        self.focus
            .borrow()
            .iter()
            .find(|(_, handle)| handle.is_focused(window))
            .map(|(&key, _)| key)
    }

    pub fn scroll(&self, key: Key) -> ScrollHandle {
        self.scrolls.borrow_mut().entry(key).or_default().clone()
    }

    pub fn is_dark(&self, window: &Window) -> bool {
        self.chosen.get().or(self.dark.get()).unwrap_or(matches!(
            window.appearance(),
            gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
        ))
    }

    pub fn is_at(&self, key: Key, position: Point<Pixels>) -> bool {
        self.places
            .borrow()
            .get(&key)
            .is_some_and(|place| place.bounds.contains(&position))
    }

    /// Whether something that is open inside `key` floats over `position`.
    pub fn floats_in(&self, key: Key, position: Point<Pixels>) -> bool {
        let session = self.session.borrow();
        let tree = session.tree();
        self.floats.borrow().iter().any(|(&float, bounds)| {
            bounds.contains(&position)
                && tree.contains(float)
                && std::iter::successors(tree.parent(float), |&at| tree.parent(at))
                    .any(|around| around == key)
        })
    }

    /// The chosen row of the menu or select at `key`, if it is open.
    pub fn lit(&self, key: Key) -> Option<usize> {
        self.opened
            .get()
            .filter(|(owner, _)| *owner == key)
            .map(|(_, at)| at)
    }

    /// Whether the panel of the popover at `key` is drawn. `focused` is the
    /// control whose focus shows.
    pub fn shows_card(&self, tree: &Tree, key: Key, focused: Option<Key>) -> bool {
        match tree.node(key).attr("show") {
            Some("open") => true,
            Some("hover") => {
                self.cards.borrow().get(&key).is_some_and(|&by| by != 0)
                    || focused.is_some_and(|focused| {
                        std::iter::successors(Some(focused), |&at| tree.parent(at))
                            .any(|at| at == key)
                    })
            }
            _ => false,
        }
    }

    /// The tag of an element that is still there and can be used, and what is
    /// around it.
    pub fn live(&self, key: Key) -> Option<(&'static str, Option<Key>)> {
        let session = self.session.borrow();
        let tree = session.tree();
        let node = tree.contains(key).then(|| tree.node(key))?;
        let known = semantics::element(node).filter(|_| semantics::enabled(node))?;
        Some((known.tag, tree.parent(key)))
    }

    /// Which children of a node are out of sight.
    pub fn closed(&self, tree: &Tree, key: Key, focused: Option<Key>) -> Closed {
        match vocabulary::tag(tree.node(key)) {
            "gui-select" | "gui-menu" if self.lit(key).is_none() => Closed::All,
            "gui-popover" if !self.shows_card(tree, key, focused) => Closed::AfterFirst,
            "gui-split" if tree.node(key).attr("collapsed").is_some() => {
                match tree.node(key).attr("pane") {
                    Some(_) => Closed::AfterFirst,
                    None => Closed::First,
                }
            }
            _ => Closed::No,
        }
    }

    pub fn say(&self, key: Key, event: &str, say: Say, window: &mut Window, cx: &mut App) {
        let _ = self
            .app
            .update(cx, |view, cx| view.say(key, event, say, window, cx));
    }

    /// Ask the program to close a popover or a dialog.
    pub fn close(&self, key: Key, window: &mut Window, cx: &mut App) {
        self.say(key, "close", Say::Word(String::new()), window, cx);
    }

    /// Open the menu or select at a key, with a row chosen, or close it.
    pub fn open(&self, now: Option<(Key, usize)>, cx: &mut App) {
        let _ = self.app.update(cx, |view, cx| view.open(now, cx));
    }

    pub fn light(&self, key: Key, at: usize, cx: &mut App) {
        if self.lit(key).is_some_and(|now| now != at) {
            self.open(Some((key, at)), cx);
        }
    }

    pub fn hold(&self, now: Option<Key>, cx: &mut App) {
        let before = self.held.replace(now);
        if before != now {
            for key in [before, now].into_iter().flatten() {
                self.redraw(key, cx);
            }
        }
    }

    pub fn hover_card(&self, key: Key, by: u8, over: bool, cx: &mut App) {
        let mut cards = self.cards.borrow_mut();
        let bits = cards.entry(key).or_default();
        let shown = *bits != 0;
        *bits = if over { *bits | by } else { *bits & !by };
        let changed = shown != (*bits != 0);
        drop(cards);
        if changed {
            self.note(|news| {
                news.inside.insert(key);
            });
            self.redraw(key, cx);
        }
    }

    /// Draw the part that shows `key` again.
    pub fn redraw(&self, key: Key, cx: &mut App) {
        let _ = self.app.update(cx, |view, cx| view.redraw(key, cx));
    }

    /// The editor of a field, which is there before a frame shows the field. It
    /// lives as long as the node.
    pub fn editor(self: &Rc<Self>, key: Key, node: &Node, cx: &mut App) -> Entity<Editor> {
        if let Some(editor) = self.editors.borrow().get(&key) {
            return editor.clone();
        }
        let many = vocabulary::tag(node) == "gui-text-area";
        let focus = self.focus(key, cx);
        let text = node.attr("value").unwrap_or_default();
        let editor = cx.new(|_| {
            let mut editor = Editor::new(key, self.clone(), focus, many, text);
            let still = self.still.as_ref();
            if let Some(held) = still.and_then(|still| still.editors.get(&key)) {
                editor.resume(held);
            }
            editor
        });
        // Its news, such as a moved caret, is news of the part around it.
        let shared = Rc::downgrade(self);
        cx.observe(&editor, move |_, cx| {
            if let Some(shared) = shared.upgrade() {
                shared.redraw(key, cx);
            }
        })
        .detach();
        self.editors.borrow_mut().insert(key, editor.clone());
        editor
    }

    /// Drop what is held for a node that is gone.
    pub fn forget(&self, key: Key) {
        self.places.borrow_mut().remove(&key);
        self.handles.borrow_mut().remove(&key);
        self.focus.borrow_mut().remove(&key);
        self.parts.borrow_mut().remove(&key);
        self.scrolls.borrow_mut().remove(&key);
        self.barred.borrow_mut().remove(&key);
        self.bars.borrow_mut().retain(|&(of, _), _| of != key);
        self.lists.borrow_mut().remove(&key);
        self.floats.borrow_mut().remove(&key);
        self.editors.borrow_mut().remove(&key);
        self.images.borrow_mut().remove(&key);
        self.sizes.borrow_mut().remove(&key);
        self.inside.borrow_mut().remove(&key);
        self.hovers.borrow_mut().remove(&key);
        self.cards.borrow_mut().remove(&key);
        if self.held.get() == Some(key) {
            self.held.set(None);
        }
        if self.lit(key).is_some() {
            self.opened.set(None);
        }
        if self.gripped.get().is_some_and(|(owner, _)| owner == key) {
            self.gripped.set(None);
        }
    }

    /// The nodes under `key` are no longer drawn, so they have no place.
    pub fn hide(&self, tree: &Tree, key: Key) {
        let mut places = self.places.borrow_mut();
        let mut pending = vec![key];
        while let Some(key) = pending.pop() {
            places.remove(&key);
            self.floats.borrow_mut().remove(&key);
            pending.extend(tree.node(key).children.iter());
        }
    }

    /// The list at `key` has drawn the rows `now`, a first index and an end.
    pub fn hide_rows(&self, key: Key, now: (usize, usize)) {
        let session = self.session.borrow();
        let tree = session.tree();
        let gone = {
            let mut lists = self.lists.borrow_mut();
            let Some(list) = lists.get_mut(&key) else {
                return;
            };
            let now = (now.0..now.1)
                .filter_map(|at| list.row(at))
                .collect::<Vec<_>>();
            if list.drawn == now {
                return;
            }
            let mut gone = std::mem::replace(&mut list.drawn, now);
            gone.retain(|row| tree.contains(*row) && !list.drawn.contains(row));
            gone
        };
        for row in gone {
            self.hide(tree, row);
        }
        self.note(|news| {
            news.inside.insert(key);
        });
    }

    /// The part that draws `key`, or `None` for the application's own view.
    pub fn part_of(&self, tree: &Tree, key: Key) -> Option<Entity<Part>> {
        let parts = self.parts.borrow();
        std::iter::successors(Some(key), |&key| tree.parent(key))
            .find_map(|key| parts.get(&key).cloned())
    }
}

pub struct Part {
    key: Key,
    around: Around,
    shared: Rc<Shared>,
}

impl Render for Part {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.shared.made.add_view();
        let session = self.shared.session.borrow();
        Draw::new(&self.shared, session.tree(), window)
            .node(self.key, self.around, true, cx)
            .unwrap_or_else(|| div().into_any_element())
    }
}

/// Draws nodes for one view.
pub struct Draw<'a> {
    pub shared: &'a Rc<Shared>,
    pub tree: &'a Tree,
    pub theme: Theme,
    pub viewport: Size<Pixels>,
    /// The control whose keyboard focus shows.
    pub focused: Option<Key>,
}

/// What a control adds to its element.
#[derive(Default)]
pub struct Extras {
    pub ring: Option<Ring>,
    pub pressed: Option<Pressed>,
    pub cursor: Option<CursorStyle>,
}

impl<'a> Draw<'a> {
    pub fn new(shared: &'a Rc<Shared>, tree: &'a Tree, window: &Window) -> Self {
        let shows = shared.shows_focus(window);
        Self {
            shared,
            tree,
            theme: Theme::new(shared.is_dark(window)),
            viewport: window.viewport_size(),
            focused: shows.then(|| shared.focused(window)).flatten(),
        }
    }

    /// Draw a view of the application's own.
    pub fn root(&self, element: Stateful<Div>, children: &[Key], cx: &mut App) -> Stateful<Div> {
        self.shared.made.add_view();
        element.children(
            children
                .iter()
                .filter_map(|&key| self.element(key, Around::FILLED, cx)),
        )
    }

    /// Draw `key` in place, or as a part of its own when its size is settled
    /// from outside.
    pub fn element(&self, key: Key, around: Around, cx: &mut App) -> Option<AnyElement> {
        let node = self.tree.node(key);
        match &node.kind {
            Kind::Element(tag) => {
                if around.settles(node) == (true, true) && is_container(tag) {
                    return Some(self.part(key, node, around, cx));
                }
                self.shared.parts.borrow_mut().remove(&key);
                self.node(key, around, false, cx)
            }
            Kind::Text if node.text.is_empty() => None,
            Kind::Text => Some(SharedString::from(&node.text).into_any_element()),
            Kind::Comment => None,
        }
    }

    fn part(&self, key: Key, node: &Node, around: Around, cx: &mut App) -> AnyElement {
        self.shared.made.add_part();
        let mut style = StyleRefinement::default();
        look::outer(&mut style, node, around);
        let known = self.shared.parts.borrow().get(&key).cloned();
        let part = known.unwrap_or_else(|| {
            let shared = self.shared.clone();
            let part = cx.new(|_| Part {
                key,
                around,
                shared,
            });
            self.shared.parts.borrow_mut().insert(key, part.clone());
            part
        });
        if part.read(cx).around == around {
            return part.cached(style).into_any_element();
        }
        // Its children may now be parts, or no longer, so it must draw.
        part.update(cx, |part, _| part.around = around);
        let mut frame = div();
        *frame.style() = style;
        frame.child(part).into_any_element()
    }

    /// Draw one element. A part `fills` the box that `Draw::part` gave it.
    fn node(&self, key: Key, around: Around, fills: bool, cx: &mut App) -> Option<AnyElement> {
        let node = self.tree.node(key);
        let mut base = div().id(ElementId::Integer(key as u64));
        if fills {
            base = base.size_full();
        } else {
            look::outer(base.style(), node, around);
        }
        let known = semantics::element(node)?;
        let mut extras = Extras::default();
        let element = match known.tag {
            "gui-dialog" => {
                self.shared.made.add(known.tag);
                return Some(self.dialog(key, node, cx));
            }
            "gui-window" | "gui-column" => {
                self.container(base, node, FlexDirection::Column, around, cx)
            }
            "gui-drop-zone" => self.drop_zone(base, key, node, around, cx),
            "gui-row" => self.container(base, node, FlexDirection::Row, around, cx),
            "gui-stack" => self.stack(base, key, node, around, cx),
            "gui-scroll" => self.scroll(base, key, node, around, &mut extras, cx),
            "gui-split" => self.split(base, key, node, around, cx),
            "gui-list" => self.list(base, key, node, around, &mut extras, cx),
            "gui-popover" => self.popover(base, key, node, around, cx),
            "gui-divider" => self.divider(base, node, around),
            "gui-spacer" => base.flex_1(),
            "gui-text" => self.text(base, node),
            "gui-button" => self.button(base, key, node, around, &mut extras, cx),
            "gui-checkbox" => self.toggle(base, key, node, false, &mut extras, cx),
            "gui-switch" => self.toggle(base, key, node, true, &mut extras, cx),
            "gui-slider" => self.slider(base, key, node, &mut extras, cx),
            "gui-select" => self.select(base, key, node, &mut extras, cx),
            "gui-menu" => self.menu(base, key, node, &mut extras, cx),
            "gui-tabs" => self.tabs(base, key, node, &mut extras, cx),
            "gui-text-field" => self.editor(base, key, node, false, around, &mut extras, cx),
            "gui-text-area" => self.editor(base, key, node, true, around, &mut extras, cx),
            "gui-image" => self.image(base, key, node, cx),
            "gui-canvas" => self.canvas(base, key, node),
            // What only listens shows nothing, and `vocabulary::check` lets nothing
            // else this far.
            _ => return None,
        };
        self.shared.made.add(known.tag);
        Some(self.framed(element, key, node, extras))
    }

    pub fn styled(
        &self,
        element: Stateful<Div>,
        node: &Node,
        direction: FlexDirection,
        state: State,
    ) -> Stateful<Div> {
        look::inner(
            element,
            node,
            &self.theme,
            &self.shared.fonts,
            direction,
            state,
        )
    }

    pub fn container(
        &self,
        base: Stateful<Div>,
        node: &Node,
        direction: FlexDirection,
        around: Around,
        cx: &mut App,
    ) -> Stateful<Div> {
        let within = around.within(node, direction);
        self.styled(base, node, direction, State::Idle).children(
            node.children
                .iter()
                .filter_map(|&child| self.element(child, within, cx)),
        )
    }

    fn stack(
        &self,
        base: Stateful<Div>,
        key: Key,
        node: &Node,
        around: Around,
        cx: &mut App,
    ) -> Stateful<Div> {
        let within = around.within(node, FlexDirection::Column);
        let mut layers = vocabulary::elements(self.tree, key);
        let first = layers
            .next()
            .and_then(|child| self.element(child, within, cx));
        self.styled(base, node, FlexDirection::Column, State::Idle)
            .relative()
            .children(first)
            .children(layers.filter_map(|child| {
                let mut layer = div().absolute().inset_0().flex().flex_col();
                // The stack places its layers as it places its first child.
                look::place(layer.style(), node);
                Some(layer.child(self.element(child, within, cx)?))
            }))
    }

    pub fn ring(&self, node: &Node, focus: &FocusHandle, radius: f32) -> Ring {
        Ring {
            focus: focus.clone(),
            color: self.accent(node).into(),
            radius: px(node.attr("radius").and_then(look::number).unwrap_or(radius)),
            always: false,
        }
    }

    /// The color that shows focus.
    pub fn accent(&self, node: &Node) -> gpui::Rgba {
        node.attr("focus-color")
            .and_then(|word| look::color(word, self.theme.dark))
            .unwrap_or(self.theme.accent)
    }

    pub fn state(&self, key: Key, node: &Node) -> State {
        if !semantics::enabled(node) {
            State::Disabled
        } else if self.shared.held.get() == Some(key) {
            State::Held
        } else {
            State::Idle
        }
    }

    /// Make a control that does `act` when a person clicks it, presses Space
    /// or Enter on it, or asks for it through assistive technology.
    pub fn pressable(
        &self,
        element: Stateful<Div>,
        key: Key,
        ring: Ring,
        extras: &mut Extras,
        act: impl Fn(Modifiers, &mut Window, &mut App) + 'static,
    ) -> Stateful<Div> {
        let act = Rc::new(act);
        let focus = ring.focus.clone();
        extras.ring = Some(ring);
        extras.cursor = Some(CursorStyle::PointingHand);
        let shared = self.shared.clone();
        let click = act.clone();
        extras.pressed = Some(Rc::new(move |press, window, cx| match press.phase {
            Phase::Down => shared.hold(Some(key), cx),
            Phase::Move => shared.hold(press.over.then_some(key), cx),
            Phase::Cancel => shared.hold(None, cx),
            Phase::Up => {
                shared.hold(None, cx);
                if press.over {
                    click(press.modifiers, window, cx);
                }
            }
        }));
        let ask = act.clone();
        element
            .track_focus(&focus)
            .on_key_down(move |press: &KeyDownEvent, window, cx| {
                let stroke = &press.keystroke;
                if matches!(stroke.key.as_str(), "enter" | "space") && !stroke.modifiers.modified()
                {
                    cx.stop_propagation();
                    // Holding the key down is one press.
                    if !press.is_held {
                        act(stroke.modifiers, window, cx);
                    }
                }
            })
            .on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
                ask(Modifiers::default(), window, cx)
            })
    }

    /// Give the element its accessible role, name and state, its tooltip, and
    /// the frame that knows its place and hears the pointer.
    fn framed(
        &self,
        mut element: Stateful<Div>,
        key: Key,
        node: &Node,
        extras: Extras,
    ) -> AnyElement {
        let name = semantics::name(self.tree, key);
        if let Some(role) = semantics::element(node).and_then(|known| known.role)
            // A group with no name says nothing to a person.
            && (role != Role::Group || !name.is_empty())
        {
            element = element.role(role).aria_label(SharedString::from(name));
            if !semantics::enabled(node) {
                element = element.aria_disabled(true);
            }
            if let Some(on) = node.attr("checked").or_else(|| node.attr("pressed")) {
                element = element.aria_toggled(if on == "true" {
                    Toggled::True
                } else {
                    Toggled::False
                });
            }
        }
        if let Some(tip) = node.attr("tooltip") {
            let tip = Tip {
                text: tip.to_owned().into(),
                theme: self.theme,
                fonts: self.shared.fonts.clone(),
            };
            element = element.tooltip(move |_, cx| cx.new(|_| tip.clone()).into());
        }
        let shared = self.shared.clone();
        let mut senses = Senses {
            inside: node.listens("inside"),
            size: node.listens("size"),
            hover: node.listens("hover"),
            wheel: node.listens("wheel"),
            target: None,
        };
        let points = node.listens("pointer");
        if senses.hover || senses.wheel || points {
            let shapes = self.shapes(key);
            senses.target = Some(Rc::new(move |at| crate::canvas::target(&shapes, at)));
        }
        let mut pressed = extras.pressed;
        if points {
            let target = senses.target.clone();
            pressed = Some(Rc::new(move |press, window, cx| {
                let word = match press.phase {
                    Phase::Down => {
                        let found = target.as_ref().and_then(|find| find(press.at));
                        *shared.target.borrow_mut() = found;
                        "down"
                    }
                    Phase::Move => "move",
                    Phase::Up => "up",
                    Phase::Cancel => "cancel",
                };
                let place = words(&[press.at.x, press.at.y], shared.target.borrow().as_deref());
                let word = Say::Word(format!("{word} {place}"));
                shared.say(key, "pointer", word, window, cx);
            }));
        }
        let focus = extras.ring.as_ref().map(|ring| ring.focus.clone());
        let child = match pressed {
            Some(pressed) => self.grip((key, 0), focus, extras.cursor, pressed, element),
            None => element.into_any_element(),
        };
        Frame {
            key,
            shared: self.shared.clone(),
            ring: extras.ring,
            senses,
            child,
        }
        .into_any_element()
    }

    pub fn grip(
        &self,
        id: GripId,
        focus: Option<FocusHandle>,
        cursor: Option<CursorStyle>,
        pressed: Pressed,
        child: impl IntoElement,
    ) -> AnyElement {
        Grip {
            id,
            shared: self.shared.clone(),
            focus,
            cursor,
            pressed,
            child: child.into_any_element(),
        }
        .into_any_element()
    }
}

fn is_container(tag: &str) -> bool {
    matches!(
        tag,
        "gui-window"
            | "gui-column"
            | "gui-drop-zone"
            | "gui-row"
            | "gui-stack"
            | "gui-scroll"
            | "gui-split"
            | "gui-list"
    )
}

#[derive(Clone)]
struct Tip {
    text: SharedString,
    theme: Theme,
    fonts: Fonts,
}

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(320.))
            .px(px(8.))
            .py(px(4.))
            .rounded(px(5.))
            .border_1()
            .border_color(self.theme.line)
            .bg(self.theme.panel)
            .text_color(self.theme.ink)
            .text_size(px(12.))
            .font_family(self.fonts.text.clone())
            .child(self.text.clone())
    }
}
