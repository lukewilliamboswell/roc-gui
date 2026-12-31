//! What floats above the window: the panels of popovers, menus and selects,
//! and dialogs.

use crate::frame::{Float, Floating, Frame, MARGIN, Side};
use crate::look::{Around, State, is_plain};
use crate::part::Draw;
use crate::semantics;
use crate::vocabulary;
use gpui::{
    AnyElement, App, BoxShadow, Div, FlexDirection, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, MouseDownEvent, ParentElement, Pixels, Role, SharedString, Stateful,
    StatefulInteractiveElement, Styled, deferred, div, point, px, rgba,
};
use roc_gui_wire::tree::{Key, Node};

impl Draw<'_> {
    /// The face of the floating panel that `node` styles.
    fn face(&self, node: &Node, radius: f32, padding: f32) -> Stateful<Div> {
        let element = div().id("panel");
        if is_plain(node) {
            return element.occlude();
        }
        let element = self.panel(element);
        element.rounded(px(radius)).p(px(padding))
    }

    /// The face of a floating panel.
    fn panel(&self, element: Stateful<Div>) -> Stateful<Div> {
        element
            .occlude()
            .bg(self.theme.panel)
            .text_color(self.theme.ink)
            .border_1()
            .border_color(self.theme.line)
            .rounded(px(8.))
            .shadow(vec![BoxShadow {
                color: rgba(0x00000040).into(),
                offset: point(px(0.), px(6.)),
                blur_radius: px(18.),
                spread_radius: px(0.),
                inset: false,
            }])
    }

    /// How many panels and dialogs are around `key`, so that what opens inside
    /// one is above it.
    fn depth(&self, key: Key) -> usize {
        std::iter::successors(self.tree.parent(key), |&key| self.tree.parent(key))
            .filter(|&key| {
                matches!(
                    vocabulary::tag(self.tree.node(key)),
                    "gui-dialog" | "gui-popover"
                )
            })
            .count()
    }

    fn float(&self, key: Key, to: Float, child: AnyElement) -> AnyElement {
        deferred(Floating {
            key,
            to,
            shared: self.shared.clone(),
            child,
        })
        .with_priority(1 + self.depth(key))
        .into_any_element()
    }

    pub fn beside(&self, key: Key, side: Side, gap: Pixels, panel: AnyElement) -> AnyElement {
        let to = Float::Beside {
            anchor: key,
            side,
            gap,
        };
        self.float(key, to, panel)
    }

    /// The most a panel can take of the window.
    pub fn room(&self) -> gpui::Size<Pixels> {
        self.viewport.map(|side| (side - MARGIN * 2.).max(px(0.)))
    }

    pub fn popover(
        &self,
        base: Stateful<Div>,
        key: Key,
        node: &Node,
        around: Around,
        cx: &mut App,
    ) -> Stateful<Div> {
        let mut children = vocabulary::elements(self.tree, key);
        // The box around the anchor is as large as the anchor.
        let within = Around {
            fills: false,
            stretch: false,
            width: false,
            height: false,
            ..around
        };
        let shared = self.shared.clone();
        let anchor = children.next();
        let mut element = base
            .flex()
            .children(anchor.and_then(|anchor| self.element(anchor, within, cx)));
        if node.attr("show") == Some("hover") {
            element = element.on_hover(move |&over, _, cx| shared.hover_card(key, 1, over, cx));
        }
        if !self.shared.shows_card(self.tree, key, self.focused) {
            self.shared.floats.borrow_mut().remove(&key);
            for hidden in children {
                self.shared.hide(self.tree, hidden);
            }
            return element;
        }
        let side = match node.attr("placement") {
            Some("above") => Side::Above,
            Some("before") => Side::Before,
            Some("after") => Side::After,
            _ => Side::Below,
        };
        let inside = Around {
            fills: false,
            width: false,
            height: false,
            ..Around::FILLED
        };
        let room = self.room();
        let panel = self
            .styled(
                self.face(node, 8., 12.),
                node,
                FlexDirection::Column,
                State::Idle,
            )
            .max_w(room.width)
            .max_h(room.height)
            .overflow_y_scroll()
            .children(children.filter_map(|child| self.element(child, inside, cx)));
        let name = semantics::name(self.tree, key);
        let panel = if name.is_empty() {
            panel
        } else {
            panel
                .role(Role::Dialog)
                .aria_label(SharedString::from(name))
        };
        let shared = self.shared.clone();
        if node.attr("show") == Some("hover") {
            // The gap belongs to the panel, so the pointer can cross it.
            let bridge = div()
                .id("bridge")
                .p(px(6.))
                .child(panel)
                .on_hover(move |&over, _, cx| shared.hover_card(key, 2, over, cx));
            return element.child(self.beside(key, side, px(0.), bridge.into_any_element()));
        }
        let panel = panel.on_mouse_down_out({
            let shared = shared.clone();
            move |event: &MouseDownEvent, window, cx| {
                // A press on the anchor is the anchor's to answer, and one on
                // what opened inside the panel is not outside of it.
                if !shared.is_at(key, event.position) && !shared.floats_in(key, event.position) {
                    shared.close(key, window, cx);
                }
            }
        });
        // The focus stays on the anchor, so Escape is heard there too.
        element = element.on_key_down(move |press: &KeyDownEvent, window, cx| {
            if press.keystroke.key == "escape" {
                cx.stop_propagation();
                shared.close(key, window, cx);
            }
        });
        element.child(self.beside(key, side, px(6.), panel.into_any_element()))
    }

    pub fn dialog(&self, key: Key, node: &Node, cx: &mut App) -> AnyElement {
        let inside = Around {
            fills: false,
            width: false,
            height: false,
            ..Around::FILLED
        };
        let focus = self.shared.focus(key, cx);
        let room = self.room();
        let mut panel = self.face(node, 12., 20.);
        if node.attr("width").is_none() {
            panel = panel.w(px(420.));
        }
        crate::look::outer(panel.style(), node, Around::FREE);
        let shared = self.shared.clone();
        let panel = self
            .styled(panel, node, FlexDirection::Column, State::Idle)
            .max_w(room.width)
            .max_h(room.height)
            .overflow_y_scroll()
            .track_focus(&focus)
            .role(Role::Dialog)
            .aria_label(SharedString::from(semantics::name(self.tree, key)))
            .on_key_down(move |press: &KeyDownEvent, window, cx| {
                if press.keystroke.key == "escape" {
                    cx.stop_propagation();
                    shared.close(key, window, cx);
                }
            })
            .children(
                vocabulary::elements(self.tree, key)
                    .filter_map(|child| self.element(child, inside, cx)),
            );
        let shared = self.shared.clone();
        let shade = div()
            .id("shade")
            .occlude()
            .w(self.viewport.width)
            .h(self.viewport.height)
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(if self.theme.dark {
                0x00000099
            } else {
                0x00000055
            }))
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                cx.stop_propagation();
                window.prevent_default();
                if !shared.is_at(key, event.position) {
                    shared.close(key, window, cx);
                }
            })
            .child(Frame::plain(key, self.shared, panel));
        self.float(key, Float::Window, shade.into_any_element())
    }

    /// The panel of an open menu or select.
    pub fn choices(&self, key: Key) -> Stateful<Div> {
        let room = self.room();
        let wide = self
            .shared
            .places
            .borrow()
            .get(&key)
            .map_or(px(0.), |place| place.bounds.size.width);
        let shared = self.shared.clone();
        self.panel(div().id("choices"))
            .flex()
            .flex_col()
            .p(px(4.))
            .min_w(wide.max(px(120.)))
            .max_w(room.width)
            .max_h(room.height.min(px(360.)))
            .overflow_y_scroll()
            .track_scroll(&self.shared.scroll(key))
            .on_mouse_down_out(move |event: &MouseDownEvent, _, cx| {
                // A press on the button that opened it closes it there.
                if !shared.is_at(key, event.position) {
                    shared.open(None, cx);
                }
            })
    }

    pub fn below(&self, key: Key, panel: Stateful<Div>) -> AnyElement {
        self.beside(key, Side::Below, px(4.), panel.into_any_element())
    }

    /// One row of an open menu or select.
    pub fn choice(&self, owner: Key, row: Key, at: usize, enabled: bool) -> Stateful<Div> {
        let element = div()
            .id(gpui::ElementId::Integer(row as u64))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .px(px(10.))
            .py(px(5.))
            .rounded(px(5.))
            .whitespace_nowrap();
        if !enabled {
            return element.opacity(0.5);
        }
        let element = if self.shared.lit(owner) == Some(at) {
            element
                .bg(self.theme.accent)
                .text_color(self.theme.on_accent)
        } else {
            element
        };
        let shared = self.shared.clone();
        element.on_mouse_move(move |_, _, cx| shared.light(owner, at, cx))
    }
}
