//! Parts of the view that draw apart from each other.
//!
//! GPUI replays what a view drew last time unless the view or one inside it
//! has news. A container whose size does not depend on its content can
//! therefore be a view of its own, a part: news inside it can't move anything
//! outside it. Every other element is drawn by the nearest part above it.

use crate::frame::{Frame, Ring};
use crate::look::{self, Around, Fonts, Theme};
use crate::semantics::{self, Place};
use crate::view::{AppView, Host, modifiers};
use gpui::{
    AnyElement, App, AppContext, ClickEvent, Context, Div, ElementId, Entity, FlexDirection,
    FocusHandle, InteractiveElement, IntoElement, ParentElement, Render, Role, SharedString,
    Stateful, StatefulInteractiveElement, StyleRefinement, Styled, WeakEntity, Window, div, px,
};
use roc_gui_wire::event;
use roc_gui_wire::session::Session;
use roc_gui_wire::tree::{Key, Kind, Node, Tree};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// What drawing did, counted where it happens. A run that repeats its input
/// repeats these.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Drawn {
    /// Views rendered: the application's own and its parts.
    pub views: u64,
    /// Nodes whose elements were built.
    pub elements: u64,
}

/// What the parts of one window share.
pub struct Shared {
    pub session: Rc<RefCell<Session>>,
    pub host: Rc<dyn Host>,
    pub app: WeakEntity<AppView>,
    /// Has keyboard focus while no control does.
    pub rest: FocusHandle,
    pub fonts: Fonts,
    pub places: RefCell<HashMap<Key, Place>>,
    pub focus: RefCell<HashMap<Key, FocusHandle>>,
    pub parts: RefCell<HashMap<Key, Entity<Part>>>,
    pub drawn: Cell<Drawn>,
}

impl Shared {
    pub fn focus(&self, key: Key, cx: &App) -> FocusHandle {
        self.focus
            .borrow_mut()
            .entry(key)
            .or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone()
    }

    /// Focus shows after a key press and not after a click.
    pub fn shows_focus(&self, window: &Window) -> bool {
        window.last_input_was_keyboard()
    }

    /// Drop what is held for a node that is gone.
    pub fn forget(&self, key: Key) {
        self.places.borrow_mut().remove(&key);
        self.focus.borrow_mut().remove(&key);
        self.parts.borrow_mut().remove(&key);
    }

    fn count(&self, views: u64, elements: u64) {
        let mut drawn = self.drawn.get();
        drawn.views += views;
        drawn.elements += elements;
        self.drawn.set(drawn);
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
        self.shared.count(1, 0);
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
}

impl<'a> Draw<'a> {
    pub fn new(shared: &'a Rc<Shared>, tree: &'a Tree, window: &Window) -> Self {
        Self {
            shared,
            tree,
            theme: Theme::new(crate::view::is_dark(window)),
        }
    }

    /// Draw a view of the application's own.
    pub fn root(&self, element: Stateful<Div>, children: &[Key], cx: &mut App) -> Stateful<Div> {
        self.shared.count(1, 0);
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
        self.shared.count(0, 1);
        let node = self.tree.node(key);
        let Kind::Element(tag) = &node.kind else {
            return None;
        };
        let mut base = div().id(ElementId::Integer(key as u64));
        if fills {
            base = base.size_full();
        } else {
            look::outer(base.style(), node, around);
        }
        let mut ring = None;
        let element = match tag.as_str() {
            "gui-text" => self.text(base, key, node),
            "gui-button" => self.button(base, key, node, &mut ring, cx),
            "gui-shortcut" => return None,
            "gui-row" => self.container(base, node, FlexDirection::Row, around, cx),
            _ => self.container(base, node, FlexDirection::Column, around, cx),
        };
        Some(self.framed(element, key, node, ring))
    }

    pub fn styled(
        &self,
        element: Stateful<Div>,
        node: &Node,
        direction: FlexDirection,
        enabled: bool,
    ) -> Stateful<Div> {
        look::inner(
            element,
            node,
            &self.theme,
            &self.shared.fonts,
            direction,
            enabled,
        )
    }

    fn container(
        &self,
        base: Stateful<Div>,
        node: &Node,
        direction: FlexDirection,
        around: Around,
        cx: &mut App,
    ) -> Stateful<Div> {
        let within = around.within(node, direction);
        self.styled(base, node, direction, true).children(
            node.children
                .iter()
                .filter_map(|&child| self.element(child, within, cx)),
        )
    }

    fn text(&self, base: Stateful<Div>, key: Key, node: &Node) -> Stateful<Div> {
        // A block, so that lines wrap and align within its width.
        let mut element = self.styled(base, node, FlexDirection::Row, true).block();
        if node.attr("min-width").is_none() {
            element = element.min_w(px(0.));
        }
        element.child(SharedString::from(self.tree.caption(key)))
    }

    fn button(
        &self,
        base: Stateful<Div>,
        key: Key,
        node: &Node,
        ring: &mut Option<Ring>,
        cx: &mut App,
    ) -> Stateful<Div> {
        let enabled = semantics::enabled(node);
        let element = look::button(base, &self.theme, enabled, node);
        let element = self
            .styled(element, node, FlexDirection::Row, enabled)
            .child(SharedString::from(self.tree.caption(key)));
        if !enabled {
            return element;
        }
        let focus = self.shared.focus(key, cx);
        *ring = Some(self.ring(node, &focus, 6.));
        let app = self.shared.app.clone();
        element
            .track_focus(&focus)
            .on_click(move |click: &ClickEvent, window, cx| {
                let held = modifiers(&click.modifiers());
                let _ = app.update(cx, |view, cx| {
                    view.deliver(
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
                    )
                });
            })
    }

    pub fn ring(&self, node: &Node, focus: &FocusHandle, radius: f32) -> Ring {
        let color = node
            .attr("focus-color")
            .and_then(|word| look::color(word, self.theme.dark))
            .unwrap_or(self.theme.accent);
        Ring {
            focus: focus.clone(),
            color: color.into(),
            radius: px(node.attr("radius").and_then(look::number).unwrap_or(radius)),
        }
    }

    /// Give the element its accessible role and name, and frame it.
    fn framed(
        &self,
        element: Stateful<Div>,
        key: Key,
        node: &Node,
        ring: Option<Ring>,
    ) -> AnyElement {
        let name = semantics::name(self.tree, key);
        let element = match semantics::element(node).and_then(|known| known.role) {
            // A group with no name says nothing to a person.
            Some(Role::Group) if name.is_empty() => element,
            Some(role) => element.role(role).aria_label(SharedString::from(name)),
            None => element,
        };
        Frame {
            key,
            shared: self.shared.clone(),
            ring,
            child: element.into_any_element(),
        }
        .into_any_element()
    }
}

fn is_container(tag: &str) -> bool {
    matches!(tag, "gui-window" | "gui-column" | "gui-row")
}
