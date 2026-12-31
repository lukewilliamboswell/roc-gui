//! Containers that a person moves things in: scrolled views, lists and
//! splits.

use crate::controls::{number, plain};
use crate::frame::{BAR, Phase, Press, Reach, Scrollbar, Track};
use crate::list::List;
use crate::look::{self, Around, State};
use crate::part::{Draw, Extras, Shared};
use crate::view::Say;
use crate::vocabulary;
use gpui::{
    App, Bounds, CursorStyle, Div, ElementId, FlexDirection, InteractiveElement, IntoElement,
    KeyDownEvent, ListOffset, ListSizingBehavior, ParentElement, Pixels, Point, Role, ScrollHandle,
    Stateful, StatefulInteractiveElement, Styled, Window, canvas, div, list, px,
};
use roc_gui_wire::tree::{Key, Node};
use std::cell::Cell;
use std::rc::Rc;

/// The scrollbars of a node, as grips tell them apart.
pub const DOWN: u32 = 1;
pub const ACROSS: u32 = 2;

impl Draw<'_> {
    pub fn scroll(
        &self,
        base: Stateful<Div>,
        key: Key,
        node: &Node,
        around: Around,
        extras: &mut Extras,
        cx: &mut App,
    ) -> Stateful<Div> {
        let axis = node.attr("axis").unwrap_or("down");
        let (across, down) = (axis != "down", axis != "across");
        let direction = if down {
            FlexDirection::Column
        } else {
            FlexDirection::Row
        };
        let mut within = around.within(node, direction);
        within.loose = true;
        within.width &= !across;
        within.height &= !down;
        let handle = self.shared.scroll(key);
        let mut view = div()
            .id("view")
            .flex_auto()
            .min_w(px(0.))
            .min_h(px(0.))
            .track_scroll(&handle);
        if across {
            view = view.overflow_x_scroll();
        }
        if down {
            view = view.overflow_y_scroll();
        } else {
            // A wheel that turns down belongs to what is inside or around it.
            view = view.restrict_scroll_to_axis();
        }
        let children = node
            .children
            .iter()
            .filter_map(|&child| self.element(child, within, cx))
            .collect::<Vec<_>>();
        let mut view = self.styled(view, node, direction, State::Idle);
        // The bar lies over the content. Beside a bar down there is still room
        // to press a row, but one along the bottom would cover the last row.
        if self.shared.barred.borrow().contains(&key) {
            let own = |name| node.attr(name).and_then(look::number);
            let own = own("padding-bottom").or(own("padding")).unwrap_or(0.);
            view = view.pb(px(own) + BAR);
        }
        if across && down {
            // The content is as wide as its widest child, and no narrower
            // than the view.
            let gap = node.attr("gap").and_then(look::number).unwrap_or(8.);
            let mut content = div()
                .flex()
                .flex_col()
                .flex_none()
                .min_w_full()
                .gap(px(gap));
            look::place(content.style(), node);
            view = view
                .flex_row()
                .items_start()
                .justify_start()
                .child(content.children(children));
        } else {
            view = view.children(children);
        }
        let bar = |across: bool| {
            let (read, write) = (handle.clone(), handle.clone());
            let shared = self.shared.clone();
            Scrollbar {
                id: (key, if across { ACROSS } else { DOWN }),
                shared: self.shared.clone(),
                track: Track {
                    read: Rc::new(move |_| reach(&read, across)),
                    write: Rc::new(move |to, _, cx| {
                        scroll_to(&write, across, to);
                        shared.redraw(key, cx);
                    }),
                },
                across,
                color: self.theme.thumb.into(),
            }
        };
        let focus = self.shared.focus(key, cx);
        extras.ring = Some(self.ring(node, &focus, 0.));
        let only = (across != down).then_some(across);
        let shared = self.shared.clone();
        base.relative()
            .flex()
            .flex_col()
            .child(view)
            .children(down.then(|| bar(false)))
            .children(across.then(|| bar(true)))
            .track_focus(&focus)
            .on_key_down(move |press: &KeyDownEvent, window, cx| {
                if !plain(press) || !free(&shared, press, window, cx) {
                    return;
                }
                let reach = |across| reach(&handle, across);
                if let Some((across, to)) = scrolled(press, only, reach) {
                    cx.stop_propagation();
                    scroll_to(&handle, across, to);
                    shared.redraw(key, cx);
                }
            })
    }

    pub fn split(
        &self,
        base: Stateful<Div>,
        key: Key,
        node: &Node,
        around: Around,
        cx: &mut App,
    ) -> Stateful<Div> {
        let across = node.attr("axis").is_none();
        let second = node.attr("pane").is_some();
        let folded = node.attr("collapsed").is_some();
        let size = number(node, "size", 0.);
        let direction = if across {
            FlexDirection::Row
        } else {
            FlexDirection::Column
        };
        let within = Around {
            fills: true,
            ..around.within(node, direction)
        };
        let panes = vocabulary::elements(self.tree, key).collect::<Vec<_>>();
        let mut pane = |at: usize| {
            let area = div().flex().flex_col().overflow_hidden();
            let sized = (at == 1) == second;
            if sized && folded {
                if let Some(&hidden) = panes.get(at) {
                    self.shared.hide(self.tree, hidden);
                }
                return area.size(px(0.)).flex_none();
            }
            let area = match (sized, across) {
                (true, true) => area.flex_none().w(px(size as f32)).h_full(),
                (true, false) => area.flex_none().h(px(size as f32)).w_full(),
                (false, _) => area.flex_1().min_w(px(0.)).min_h(px(0.)),
            };
            area.children(
                panes
                    .get(at)
                    .and_then(|&child| self.element(child, within, cx)),
            )
        };
        let (first, last) = (pane(0), pane(1));
        let focus = self.shared.focus(key, cx);
        let lit = self.focused == Some(key) || self.shared.held.get() == Some(key);
        let line = div().bg(if lit {
            self.accent(node)
        } else {
            self.theme.line
        });
        let thick = px(if lit { 3. } else { 1. });
        // It is easier to take hold of than the line that shows.
        let shared = self.shared.clone();
        let place = canvas(
            move |bounds: Bounds<Pixels>, _, _| {
                shared.handles.borrow_mut().insert(key, bounds);
            },
            |_, (), _, _| {},
        )
        .absolute()
        .size_full();
        let handle = div()
            .id("handle")
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .track_focus(&focus)
            .child(place);
        let (handle, cursor) = if across {
            let handle = handle.w(px(9.)).h_full().child(line.h_full().w(thick));
            (handle, CursorStyle::ResizeLeftRight)
        } else {
            let handle = handle.h(px(9.)).w_full().child(line.w_full().h(thick));
            (handle, CursorStyle::ResizeUpDown)
        };
        let shared = self.shared.clone();
        let handle = handle.on_key_down(move |press: &KeyDownEvent, window, cx| {
            if plain(press) && split_key(&shared, key, press, window, cx) {
                cx.stop_propagation();
            }
        });
        let shared = self.shared.clone();
        let pressed = Rc::new(move |press: Press, window: &mut Window, cx: &mut App| {
            let held = matches!(press.phase, Phase::Down | Phase::Move);
            shared.hold(held.then_some(key), cx);
            let handle = shared.handles.borrow().get(&key).copied();
            let Some(at) = handle.map(|handle| handle.origin + press.at) else {
                return;
            };
            match press.phase {
                Phase::Down => {
                    let split = Split::of(&shared, key);
                    let size = if split.folded { 0. } else { split.size };
                    shared.taken.set(Some((at, size)));
                }
                Phase::Move => split_drag(&shared, key, at, window, cx),
                Phase::Up | Phase::Cancel => shared.taken.set(None),
            }
        });
        self.styled(base, node, direction, State::Idle)
            .gap(px(0.))
            .items_stretch()
            .aria_numeric_value(size)
            .aria_min_numeric_value(number(node, "min", 0.))
            .aria_max_numeric_value(number(node, "max", 0.))
            .child(first)
            .child(self.grip((key, 1), Some(focus), Some(cursor), pressed, handle))
            .child(last)
    }

    pub fn list(
        &self,
        base: Stateful<Div>,
        key: Key,
        node: &Node,
        around: Around,
        extras: &mut Extras,
        cx: &mut App,
    ) -> Stateful<Div> {
        let mut lists = self.shared.lists.borrow_mut();
        let known = lists.entry(key).or_insert_with(|| {
            let list = List::new(self.tree, key);
            let still = self.shared.still.as_ref();
            if let Some(&(item_ix, offset_in_item)) = still.and_then(|still| still.lists.get(&key))
            {
                list.state.scroll_to(ListOffset {
                    item_ix,
                    offset_in_item,
                });
            }
            list
        });
        known.update(self.tree, key);
        let shared = self.shared.clone();
        known.state.set_scroll_handler(move |_, window, cx| {
            // The state is in use until this event is over.
            let shared = shared.clone();
            window.defer(cx, move |_, cx| {
                let stick = shared
                    .lists
                    .borrow_mut()
                    .get_mut(&key)
                    .is_some_and(List::moved);
                if stick {
                    shared.redraw(key, cx);
                }
            });
        });
        let (state, rows, seen) = (known.state.clone(), known.rows.clone(), known.seen.clone());
        let (start, count) = (known.start, known.count);
        drop(lists);
        let settled = around.settles(node);
        let row_height = px(number(node, "row-height", 28.) as f32);
        let gap = px(node.attr("gap").and_then(look::number).unwrap_or(8.));
        let within = Around {
            width: settled.0,
            height: false,
            ..around.within(node, FlexDirection::Column)
        };
        let drew = Rc::new(Cell::new((usize::MAX, 0)));
        let body = {
            let (shared, drew) = (self.shared.clone(), drew.clone());
            list(state.clone(), move |index, window, cx| {
                let (first, end) = drew.get();
                drew.set((first.min(index), end.max(index + 1)));
                let mut row = div()
                    .id(ElementId::Integer(index as u64))
                    .w_full()
                    .flex()
                    .flex_col()
                    .role(Role::ListItem)
                    .aria_position_in_set(index + 1)
                    .aria_size_of_set(count);
                if index + 1 < count {
                    row = row.pb(gap);
                }
                let given = index.checked_sub(start).and_then(|at| rows.get(at));
                let session = shared.session.borrow();
                let tree = session.tree();
                match given.filter(|&&child| tree.contains(child)) {
                    Some(&child) => {
                        let draw = Draw::new(&shared, tree, window);
                        row.children(draw.element(child, within, cx))
                    }
                    // The program has not given this row yet.
                    None => row.h(row_height),
                }
                .into_any_element()
            })
            .with_sizing_behavior(if settled.1 {
                ListSizingBehavior::Auto
            } else {
                ListSizingBehavior::Infer
            })
            .flex_auto()
            .min_h(px(0.))
            .w_full()
        };
        // Its turn comes once the rows are laid out. It says which are gone
        // from sight, and asks the program for those that it has not given.
        let shared = self.shared.clone();
        let after = canvas(
            move |_, window, cx| {
                let now = drew.get();
                let before = seen.replace(now);
                if before != now {
                    shared.hide_rows(key, before, now);
                }
                window.defer(cx, move |window, cx| {
                    let _ = shared
                        .app
                        .update(cx, |view, cx| view.fill_list(key, window, cx));
                });
            },
            |_, (), _, _| {},
        )
        .absolute()
        .size_0();
        let bar = {
            let read = state.clone();
            let shared = self.shared.clone();
            Scrollbar {
                id: (key, DOWN),
                shared: self.shared.clone(),
                track: Track {
                    read: Rc::new(move |_| List::reach(&read)),
                    write: Rc::new(move |to, _, cx| {
                        if let Some(list) = shared.lists.borrow_mut().get_mut(&key) {
                            list.scroll_by(to - List::reach(&list.state).offset);
                        }
                        shared.redraw(key, cx);
                    }),
                },
                across: false,
                color: self.theme.thumb.into(),
            }
        };
        let focus = self.shared.focus(key, cx);
        extras.ring = Some(self.ring(node, &focus, 0.));
        let shared = self.shared.clone();
        self.styled(base, node, FlexDirection::Column, State::Idle)
            .gap(px(0.))
            .relative()
            .aria_size_of_set(count)
            .child(body)
            .child(after)
            .child(bar)
            .track_focus(&focus)
            .on_key_down(move |press: &KeyDownEvent, window, cx| {
                if !plain(press) || !free(&shared, press, window, cx) {
                    return;
                }
                if let Some(list) = shared.lists.borrow_mut().get_mut(&key) {
                    let now = List::reach(&list.state);
                    match press.keystroke.key.as_str() {
                        "home" => list.reveal_row(0),
                        "end" => list.go_to_end(),
                        _ => match scrolled(press, Some(false), |_| now) {
                            Some((_, to)) => list.scroll_by(to - now.offset),
                            None => return,
                        },
                    }
                }
                cx.stop_propagation();
                shared.redraw(key, cx);
            })
    }
}

pub fn reach(handle: &ScrollHandle, across: bool) -> Reach {
    let (offset, most, view) = (handle.offset(), handle.max_offset(), handle.bounds().size);
    if across {
        Reach {
            offset: -offset.x,
            most: most.x,
            view: view.width,
        }
    } else {
        Reach {
            offset: -offset.y,
            most: most.y,
            view: view.height,
        }
    }
}

pub fn scroll_to(handle: &ScrollHandle, across: bool, to: Pixels) {
    let to = -to.min(reach(handle, across).most).max(px(0.));
    let mut offset = handle.offset();
    if across {
        offset.x = to;
    } else {
        offset.y = to;
    }
    handle.set_offset(offset);
}

/// Whether a key press is free to scroll. A shortcut of the application has it
/// first, such as one that moves a selection through a list.
fn free(shared: &Shared, press: &KeyDownEvent, window: &mut Window, cx: &mut App) -> bool {
    let taken = shared
        .app
        .update(cx, |view, cx| view.offer(press, window, cx))
        .unwrap_or(true);
    if taken {
        cx.stop_propagation();
    }
    !taken
}

/// Where a key scrolls to, and whether that is sideways. `only` is the one
/// axis that there is.
fn scrolled(
    press: &KeyDownEvent,
    only: Option<bool>,
    reach: impl Fn(bool) -> Reach,
) -> Option<(bool, Pixels)> {
    const LINE: Pixels = px(40.);
    let key = press.keystroke.key.as_str();
    let across = match key {
        "left" | "right" => true,
        "up" | "down" => false,
        _ => only.unwrap_or(false),
    };
    if only.is_some_and(|only| only != across) {
        return None;
    }
    let now = reach(across);
    let page = (now.view - LINE).max(LINE);
    let to = match key {
        "up" | "left" => now.offset - LINE,
        "down" | "right" => now.offset + LINE,
        "pageup" => now.offset - page,
        "pagedown" | "space" => now.offset + page,
        "home" => px(0.),
        "end" => now.most,
        _ => return None,
    };
    Some((across, to.min(now.most).max(px(0.))))
}

/// The facts of a split that decide what a drag or a key asks for.
struct Split {
    across: bool,
    second: bool,
    size: f64,
    min: f64,
    max: f64,
    step: f64,
    folds: bool,
    folded: bool,
}

impl Split {
    fn of(shared: &Shared, key: Key) -> Self {
        let session = shared.session.borrow();
        let node = session.tree().node(key);
        Self {
            across: node.attr("axis").is_none(),
            second: node.attr("pane").is_some(),
            size: number(node, "size", 0.),
            min: number(node, "min", 0.),
            max: number(node, "max", f64::MAX),
            step: number(node, "step", 16.),
            folds: node.attr("collapsible").is_some(),
            folded: node.attr("collapsed").is_some(),
        }
    }

    /// Ask for a size, unless it is so already.
    fn ask(
        &self,
        size: f64,
        folded: bool,
        shared: &Shared,
        key: Key,
        window: &mut Window,
        cx: &mut App,
    ) {
        let size = size.clamp(self.min, self.max).round();
        if size == self.size && folded == self.folded {
            return;
        }
        let state = if folded { "folded" } else { "open" };
        let say = Say::Word(format!("{size} {state}"));
        shared.say(key, "resize", say, window, cx);
    }
}

fn split_drag(shared: &Shared, key: Key, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    let split = Split::of(shared, key);
    let place = shared.places.borrow().get(&key).copied();
    let Some(bounds) = place.map(|place| place.bounds) else {
        return;
    };
    let Some((from, before)) = shared.taken.get() else {
        return;
    };
    let moved = if split.across {
        at.x - from.x
    } else {
        at.y - from.y
    };
    let moved = f64::from(moved);
    let raw = before + if split.second { -moved } else { moved };
    // The divider keeps some room for the other pane.
    let long = if split.across {
        bounds.size.width
    } else {
        bounds.size.height
    };
    let raw = raw.min(f64::from(long - px(24.)));
    let folded = split.folds && raw < split.min / 2.;
    let size = if folded { split.size } else { raw };
    split.ask(size, folded, shared, key, window, cx);
}

/// Answers whether the split at `key` took the key press.
fn split_key(
    shared: &Shared,
    key: Key,
    press: &KeyDownEvent,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let split = Split::of(shared, key);
    // The keys move the divider, which makes the second pane smaller.
    let step = if split.second {
        -split.step
    } else {
        split.step
    };
    let (size, folded) = match (press.keystroke.key.as_str(), split.across) {
        ("enter", _) if split.folds => (split.size, !split.folded),
        ("left", true) | ("up", false) => (split.size - step, false),
        ("right", true) | ("down", false) => (split.size + step, false),
        ("home", _) => (split.min, false),
        ("end", _) => (split.max, false),
        _ => return false,
    };
    split.ask(size, folded, shared, key, window, cx);
    true
}
