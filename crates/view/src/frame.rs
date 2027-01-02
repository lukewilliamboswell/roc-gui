//! Elements that GPUI has no equal of: the wrapper that records where a node
//! is and hears the pointer for it, one that follows a press, one that floats
//! beside another element, and a scrollbar.

use crate::part::Shared;
use crate::semantics::Place;
use crate::view::Say;
use gpui::{
    AnyElement, App, AvailableSpace, BorderStyle, Bounds, CursorStyle, DispatchPhase, Element,
    ElementId, FocusHandle, GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId,
    IntoElement, LayoutId, Modifiers, MouseButton, MouseDownEvent, MouseExitEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, Position, ScrollEvent, Size, Style, Window, fill, point, px, quad,
    relative, size, transparent_black,
};
use roc_gui_wire::tree::Key;
use std::rc::Rc;

macro_rules! no_identity {
    () => {
        fn id(&self) -> Option<ElementId> {
            None
        }

        fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
            None
        }
    };
}
pub(crate) use no_identity;

/// The ring around a control that has keyboard focus.
pub struct Ring {
    pub focus: FocusHandle,
    pub color: Hsla,
    pub radius: Pixels,
    /// Whether it also shows after a click, as it does where a person types.
    pub always: bool,
}

pub type Target = Rc<dyn Fn(Point<Pixels>) -> Option<String>>;

/// Which pointer events the application listens for, beside presses.
#[derive(Default)]
pub struct Senses {
    pub inside: bool,
    pub size: bool,
    pub hover: bool,
    pub wheel: bool,
    /// The canvas shape at a point.
    pub target: Option<Target>,
}

pub struct Frame {
    pub key: Key,
    pub shared: Rc<Shared>,
    pub ring: Option<Ring>,
    pub senses: Senses,
    pub child: AnyElement,
}

/// A place and what is there, as `Input.roc` reads them.
pub fn words(numbers: &[Pixels], target: Option<&str>) -> String {
    let mut out = numbers
        .iter()
        .map(|&number| (f32::from(number).round() as i32).to_string())
        .collect::<Vec<_>>()
        .join(" ");
    if let Some(target) = target {
        out.push(' ');
        out.push_str(target);
    }
    out
}

impl Frame {
    /// Wrap `child` in nothing but the record of its place.
    pub fn plain(key: Key, shared: &Rc<Shared>, child: impl IntoElement) -> AnyElement {
        Self {
            key,
            shared: shared.clone(),
            ring: None,
            senses: Senses::default(),
            child: child.into_any_element(),
        }
        .into_any_element()
    }

    fn hear(&self, bounds: Bounds<Pixels>, hitbox: &Hitbox, window: &mut Window) {
        let key = self.key;
        if self.senses.inside {
            let shared = self.shared.clone();
            let tell = move |now: bool, window: &mut Window, cx: &mut App| {
                let known = shared.inside.borrow().contains(&key);
                if now == known {
                    return;
                }
                if now {
                    shared.inside.borrow_mut().insert(key);
                } else {
                    shared.inside.borrow_mut().remove(&key);
                }
                let word = if now { "true" } else { "false" };
                shared.say(key, "inside", Say::Word(word.into()), window, cx);
            };
            let leave = tell.clone();
            let hitbox = hitbox.clone();
            window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture {
                    tell(hitbox.is_hovered(window), window, cx);
                }
            });
            window.on_mouse_event(move |_: &MouseExitEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture {
                    leave(false, window, cx);
                }
            });
        }
        let target = self.senses.target.clone();
        let target = move |at| target.as_ref().and_then(|find| find(at));
        if self.senses.hover {
            let shared = self.shared.clone();
            let target = target.clone();
            let tell = move |at: Option<Point<Pixels>>, window: &mut Window, cx: &mut App| {
                let word = match at {
                    Some(at) => format!("over {}", words(&[at.x, at.y], target(at).as_deref())),
                    None => "left".to_owned(),
                };
                let mut hovers = shared.hovers.borrow_mut();
                if hovers.get(&key).map_or("left", String::as_str) == word {
                    return;
                }
                hovers.insert(key, word.clone());
                drop(hovers);
                shared.say(key, "hover", Say::Word(word), window, cx);
            };
            let leave = tell.clone();
            let hitbox = hitbox.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture && event.pressed_button.is_none() {
                    let over = hitbox.is_hovered(window);
                    tell(over.then(|| event.position - bounds.origin), window, cx);
                }
            });
            window.on_mouse_event(move |_: &MouseExitEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture {
                    leave(None, window, cx);
                }
            });
        }
        if self.senses.wheel {
            let shared = self.shared.clone();
            let hitbox = hitbox.clone();
            window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || !hitbox.is_hovered(window) {
                    return;
                }
                let at = event.position - bounds.origin;
                let delta = event.delta.pixel_delta(px(20.), bounds.size);
                let word = words(&[at.x, at.y, -delta.x, -delta.y], target(at).as_deref());
                cx.stop_propagation();
                shared.say(key, "wheel", Say::Word(word), window, cx);
            });
        }
    }
}

impl Element for Frame {
    type RequestLayoutState = ();
    type PrepaintState = Option<Hitbox>;

    no_identity!();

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
    ) -> Option<Hitbox> {
        let key = self.key;
        let place = Place { bounds };
        if self.shared.places.borrow_mut().insert(key, place) != Some(place) {
            self.shared.note(|news| {
                news.placed.insert(key);
            });
        }
        if self.senses.size {
            let side = |side: Pixels| f32::from(side).round() as u32;
            let now = (side(bounds.size.width), side(bounds.size.height));
            if self.shared.sizes.borrow_mut().insert(key, now) != Some(now) {
                let shared = self.shared.clone();
                window.defer(cx, move |window, cx| {
                    shared.say(key, "size", Say::Size(now.0, now.1), window, cx)
                });
            }
        }
        let senses = &self.senses;
        let hitbox = (senses.inside || senses.hover || senses.wheel)
            .then(|| window.insert_hitbox(bounds, HitboxBehavior::Normal));
        self.child.prepaint(window, cx);
        hitbox
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        hitbox: &mut Option<Hitbox>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(hitbox) = hitbox {
            self.hear(bounds, hitbox, window);
        }
        self.child.paint(window, cx);
        if let Some(ring) = &self.ring
            && ring.focus.is_focused(window)
            && (ring.always || self.shared.shows_focus(window))
        {
            window.paint_quad(quad(
                bounds.dilate(px(3.)),
                ring.radius + px(3.),
                transparent_black(),
                px(2.),
                ring.color,
                BorderStyle::Solid,
            ));
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Down,
    Move,
    Up,
    Cancel,
}

/// One step of a press.
#[derive(Clone, Copy)]
pub struct Press {
    pub phase: Phase,
    /// From the top left of the element that was pressed.
    pub at: Point<Pixels>,
    pub size: Size<Pixels>,
    pub modifiers: Modifiers,
    /// Whether the pointer is over the element.
    pub over: bool,
    pub clicks: usize,
}

pub type Pressed = Rc<dyn Fn(Press, &mut Window, &mut App)>;

/// Tells one grip from another on the same node.
pub type GripId = (Key, u32);

/// Follows a press from the button going down on its child until it comes up,
/// wherever the pointer goes. GPUI's own click handling redraws the whole
/// window at each press, which this does not.
pub struct Grip {
    pub id: GripId,
    pub shared: Rc<Shared>,
    /// What a press gives the focus to. GPUI redraws the whole window at each
    /// press on an element that can have the focus, even when it has it. With
    /// this the press is kept from the elements inside, and only a change of
    /// focus redraws the window.
    pub focus: Option<FocusHandle>,
    pub cursor: Option<CursorStyle>,
    pub pressed: Pressed,
    pub child: AnyElement,
}

impl Element for Grip {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

    no_identity!();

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
    ) -> Hitbox {
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        self.child.prepaint(window, cx);
        hitbox
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        hitbox: &mut Hitbox,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(cursor) = self.cursor {
            window.set_cursor_style(cursor, hitbox);
        }
        let id = self.id;
        let press = move |phase, position: Point<Pixels>, modifiers, over, clicks| Press {
            phase,
            at: position - bounds.origin,
            size: bounds.size,
            modifiers,
            over,
            clicks,
        };
        // Listeners run from the last added to the first, so without a focus
        // of its own those of the child still hear the press.
        window.on_mouse_event({
            let (tell, shared) = (self.pressed.clone(), self.shared.clone());
            let (hitbox, focus) = (hitbox.clone(), self.focus.clone());
            move |event: &MouseDownEvent, phase, window, cx| {
                if event.button != MouseButton::Left || !hitbox.is_hovered(window) {
                    return;
                }
                if phase == DispatchPhase::Capture {
                    if focus.is_some() {
                        window.prevent_default();
                    }
                } else {
                    if let Some(focus) = &focus {
                        window.focus(focus, cx);
                    }
                    shared.gripped.set(Some(id));
                    cx.stop_propagation();
                    let (at, held) = (event.position, event.modifiers);
                    let down = press(Phase::Down, at, held, true, event.click_count);
                    tell(down, window, cx);
                }
            }
        });
        window.on_mouse_event({
            let (tell, shared) = (self.pressed.clone(), self.shared.clone());
            let hitbox = hitbox.clone();
            move |event: &MouseMoveEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture || shared.gripped.get() != Some(id) {
                    return;
                }
                // The button came up where no event could reach the window.
                let phase = if event.pressed_button.is_none() {
                    shared.gripped.set(None);
                    Phase::Cancel
                } else {
                    Phase::Move
                };
                let over = hitbox.is_hovered(window);
                let step = press(phase, event.position, event.modifiers, over, 1);
                tell(step, window, cx);
            }
        });
        window.on_mouse_event({
            let (tell, shared) = (self.pressed.clone(), self.shared.clone());
            let hitbox = hitbox.clone();
            move |event: &MouseUpEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture
                    && event.button == MouseButton::Left
                    && shared.gripped.get() == Some(id)
                {
                    shared.gripped.set(None);
                    let over = hitbox.is_hovered(window);
                    let (at, held) = (event.position, event.modifiers);
                    let up = press(Phase::Up, at, held, over, event.click_count);
                    tell(up, window, cx);
                }
            }
        });
        self.child.paint(window, cx);
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Side {
    Below,
    Above,
    Before,
    After,
}

/// Where a floating element goes.
pub enum Float {
    /// Beside the node, on the other side when it doesn't fit, and moved to
    /// stay inside the window.
    Beside {
        anchor: Key,
        side: Side,
        gap: Pixels,
    },
    /// At the window's top left.
    Window,
}

/// An element that takes no room in the layout around it. Wrap it in
/// `deferred` to draw it above the rest.
pub struct Floating {
    /// Whose panel or dialog it is.
    pub key: Key,
    pub to: Float,
    pub shared: Rc<Shared>,
    pub child: AnyElement,
}

/// The least room between a floating element and the window's edge.
pub const MARGIN: Pixels = px(8.);

impl Element for Floating {
    type RequestLayoutState = ();
    type PrepaintState = ();

    no_identity!();

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = Style {
            position: Position::Absolute,
            ..Style::default()
        };
        (window.request_layout(style, [], cx), ())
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
        let all = window.viewport_size();
        // It is laid out in the window, not in the box that it came from.
        let own = self
            .child
            .layout_as_root(all.map(AvailableSpace::Definite), window, cx);
        let origin = match self.to {
            Float::Window => Point::default(),
            Float::Beside { anchor, side, gap } => {
                let anchor = self.shared.places.borrow().get(&anchor).copied();
                let anchor = anchor.map_or(bounds, |place| place.bounds);
                let at = |side| match side {
                    Side::Below => point(anchor.left(), anchor.bottom() + gap),
                    Side::Above => point(anchor.left(), anchor.top() - gap - own.height),
                    Side::Before => point(anchor.left() - gap - own.width, anchor.top()),
                    Side::After => point(anchor.right() + gap, anchor.top()),
                };
                let fits = |origin: Point<Pixels>| match side {
                    Side::Below | Side::Above => {
                        origin.y >= px(0.) && origin.y + own.height <= all.height
                    }
                    Side::Before | Side::After => {
                        origin.x >= px(0.) && origin.x + own.width <= all.width
                    }
                };
                let other = match side {
                    Side::Below => Side::Above,
                    Side::Above => Side::Below,
                    Side::Before => Side::After,
                    Side::After => Side::Before,
                };
                let origin = if !fits(at(side)) && fits(at(other)) {
                    at(other)
                } else {
                    at(side)
                };
                let inside = |at: Pixels, own: Pixels, all: Pixels| {
                    at.min(all - own - MARGIN).max(MARGIN).round()
                };
                point(
                    inside(origin.x, own.width, all.width),
                    inside(origin.y, own.height, all.height),
                )
            }
        };
        let floats = &self.shared.floats;
        floats
            .borrow_mut()
            .insert(self.key, Bounds::new(origin, own));
        self.child.prepaint_at(origin, window, cx);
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

/// How far a view is scrolled along one axis, and how far it can be.
#[derive(Clone, Copy)]
pub struct Reach {
    pub offset: Pixels,
    pub most: Pixels,
    pub view: Pixels,
}

type Write = Rc<dyn Fn(Pixels, &mut Window, &mut App)>;

/// What a scrollbar reads and moves.
#[derive(Clone)]
pub struct Track {
    pub read: Rc<dyn Fn(&App) -> Reach>,
    pub write: Write,
}

/// How thick a scrollbar is, with the room around its thumb.
pub const BAR: Pixels = px(12.);

/// A bar along the right or bottom edge of what it is laid over. It paints
/// nothing when everything is in view.
pub struct Scrollbar {
    pub id: GripId,
    pub shared: Rc<Shared>,
    pub track: Track,
    pub across: bool,
    pub color: Hsla,
}

impl Scrollbar {
    /// The thumb, and how far the view moves for each pixel it is dragged.
    fn thumb(&self, bounds: Bounds<Pixels>, cx: &App) -> Option<(Bounds<Pixels>, f32)> {
        let reach = (self.track.read)(cx);
        if reach.most < px(1.) || reach.view <= px(0.) {
            return None;
        }
        let long = if self.across {
            bounds.size.width
        } else {
            bounds.size.height
        };
        let length = (long * (reach.view / (reach.view + reach.most)))
            .max(px(24.))
            .min(long);
        let room = long - length;
        let at = room * (reach.offset / reach.most).clamp(0., 1.);
        let thick = px(6.);
        let thumb = if self.across {
            Bounds::new(
                point(bounds.left() + at, bounds.bottom() - thick - px(3.)),
                size(length, thick),
            )
        } else {
            Bounds::new(
                point(bounds.right() - thick - px(3.), bounds.top() + at),
                size(thick, length),
            )
        };
        let per = if room > px(0.) { reach.most / room } else { 0. };
        Some((thumb, per))
    }
}

impl Element for Scrollbar {
    type RequestLayoutState = ();
    type PrepaintState = Option<Hitbox>;

    no_identity!();

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style {
            position: Position::Absolute,
            ..Style::default()
        };
        style.inset.right = px(0.).into();
        style.inset.bottom = px(0.).into();
        if self.across {
            style.size.width = relative(1.).into();
            style.size.height = BAR.into();
        } else {
            style.size.width = BAR.into();
            style.size.height = relative(1.).into();
        }
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Hitbox> {
        let shows = self.thumb(bounds, cx).is_some();
        let key = self.id.0;
        if shows {
            self.shared.bars.borrow_mut().insert(self.id, bounds);
        } else {
            self.shared.bars.borrow_mut().remove(&self.id);
        }
        if self.across {
            let mut barred = self.shared.barred.borrow_mut();
            let changed = if shows {
                barred.insert(key)
            } else {
                barred.remove(&key)
            };
            if changed {
                let shared = self.shared.clone();
                window.defer(cx, move |_, cx| shared.redraw(key, cx));
            }
        }
        shows.then(|| window.insert_hitbox(bounds, HitboxBehavior::BlockMouseExceptScroll))
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        hitbox: &mut Option<Hitbox>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (Some((thumb, per)), Some(hitbox)) = (self.thumb(bounds, cx), hitbox) else {
            return;
        };
        window.paint_quad(fill(thumb, self.color).corner_radii(px(3.)));
        let (id, across) = (self.id, self.across);
        let along = move |at: Point<Pixels>| if across { at.x } else { at.y };
        window.on_mouse_event({
            let (track, shared) = (self.track.clone(), self.shared.clone());
            let hitbox = hitbox.clone();
            move |event: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble
                    || event.button != MouseButton::Left
                    || !hitbox.is_hovered(window)
                {
                    return;
                }
                cx.stop_propagation();
                window.prevent_default();
                let at = along(event.position);
                let reach = (track.read)(cx);
                // Pressing beside the thumb moves by one page.
                if at < along(thumb.origin) {
                    (track.write)(reach.offset - reach.view, window, cx);
                } else if at > along(thumb.bottom_right()) {
                    (track.write)(reach.offset + reach.view, window, cx);
                } else {
                    shared.gripped.set(Some(id));
                    shared.scrolling.set((at, reach.offset));
                }
            }
        });
        window.on_mouse_event({
            let (track, shared) = (self.track.clone(), self.shared.clone());
            move |event: &MouseMoveEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture || shared.gripped.get() != Some(id) {
                    return;
                }
                if event.pressed_button.is_none() {
                    shared.gripped.set(None);
                    return;
                }
                let (from, offset) = shared.scrolling.get();
                let moved = (along(event.position) - from) * per;
                (track.write)(offset + moved, window, cx);
            }
        });
        let shared = self.shared.clone();
        window.on_mouse_event(move |_: &MouseUpEvent, phase, _, _| {
            if phase == DispatchPhase::Capture && shared.gripped.get() == Some(id) {
                shared.gripped.set(None);
            }
        });
    }
}
