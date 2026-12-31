//! How each control looks and what its keys and presses do.

use crate::canvas::Shape;
use crate::editor::{Editor, EditorText};
use crate::frame::{Frame, Phase, Press, Scrollbar, Track};
use crate::look::{self, Around, State};
use crate::part::{Draw, Extras, Shared};
use crate::semantics;
use crate::view::Say;
use crate::vocabulary;
use gpui::{
    AccessibleAction, AnyElement, App, AppContext, CursorStyle, Div, ElementId, FlexDirection,
    FocusHandle, FontStyle, FontWeight, HighlightStyle, Image, ImageFormat, InteractiveElement,
    IntoElement, KeyDownEvent, ObjectFit, ParentElement, PathBuilder, Rgba, Role, SharedString,
    Stateful, StatefulInteractiveElement, StrikethroughStyle, Styled, StyledImage, StyledText,
    UnderlineStyle, Window, canvas, div, img, point, px, relative, rgba,
};
use roc_gui_wire::event::Modifiers;
use roc_gui_wire::tree::{Key, Kind, Node, Tree};
use std::rc::Rc;

/// A knob is light in both appearances, as it lies on a colored track.
const KNOB_FACE: u32 = 0xffffff;
const KNOB_HELD: u32 = 0xe0e0e6;

/// Small signs that a font may lack.
#[derive(Clone, Copy)]
enum Sign {
    Check,
    Open,
    Cross,
}

fn sign(sign: Sign, side: f32, color: Rgba) -> AnyElement {
    let runs: &[&[[f32; 2]]] = match sign {
        Sign::Check => &[&[[0.2, 0.52], [0.42, 0.74], [0.8, 0.28]]],
        Sign::Open => &[&[[0.22, 0.38], [0.5, 0.66], [0.78, 0.38]]],
        Sign::Cross => &[&[[0.28, 0.28], [0.72, 0.72]], &[[0.72, 0.28], [0.28, 0.72]]],
    };
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            for run in runs {
                let mut path = PathBuilder::stroke(px(side / 9.));
                for (at, [x, y]) in run.iter().enumerate() {
                    let to = bounds.origin + point(px(x * side), px(y * side));
                    if at == 0 {
                        path.move_to(to);
                    } else {
                        path.line_to(to);
                    }
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            }
        },
    )
    .w(px(side))
    .h(px(side))
    .flex_none()
    .into_any_element()
}

/// What `node` says of a number, once `vocabulary::check` has read it.
pub fn number(node: &Node, name: &str, usual: f64) -> f64 {
    node.attr(name)
        .and_then(|word| word.parse().ok())
        .unwrap_or(usual)
}

pub fn plain(press: &KeyDownEvent) -> bool {
    !press.keystroke.modifiers.modified()
}

/// What a slider says when it is moved to `value`: the nearest step inside
/// its range, with as many decimals as the step and the least value have.
fn stepped(node: &Node, value: f64) -> String {
    let (min, max) = (number(node, "min", 0.), number(node, "max", 100.));
    let step = number(node, "step", 1.);
    let steps = ((value.clamp(min, max) - min) / step).round();
    let mut on = min + steps * step;
    if on > max + step * 1e-9 {
        on -= step;
    }
    let decimals = ["step", "min"]
        .iter()
        .filter_map(|name| node.attr(name)?.split_once('.'))
        .map(|(_, tail)| tail.len())
        .max()
        .unwrap_or(0);
    let text = format!("{on:.decimals$}");
    if text.trim_start_matches(['-', '0', '.']).is_empty() {
        return "0".into();
    }
    text
}

impl Draw<'_> {
    pub fn text(&self, base: Stateful<Div>, node: &Node) -> Stateful<Div> {
        // A block, so that lines wrap and align within its width.
        let mut element = self
            .styled(base, node, FlexDirection::Row, State::Idle)
            .block();
        if node.attr("min-width").is_none() {
            element = element.min_w(px(0.));
        }
        let mut text = String::new();
        let mut highlights = Vec::new();
        let mut families = Vec::new();
        for &child in &node.children {
            let start = text.len();
            text.push_str(&semantics::text(self.tree, child));
            let span = self.tree.node(child);
            if !matches!(span.kind, Kind::Element(_)) {
                continue;
            }
            let range = start..text.len();
            let paint = |name| {
                span.attr(name)
                    .and_then(|word| look::color(word, self.theme.dark))
                    .map(Into::into)
            };
            let has = |name| span.attr(name).is_some();
            let highlight = HighlightStyle {
                color: paint("fg"),
                background_color: paint("bg"),
                font_weight: span
                    .attr("font-weight")
                    .and_then(look::number)
                    .map(FontWeight),
                font_style: has("italic").then_some(FontStyle::Italic),
                underline: has("underline").then(|| UnderlineStyle {
                    thickness: px(1.),
                    ..Default::default()
                }),
                strikethrough: has("strike").then(|| StrikethroughStyle {
                    thickness: px(1.),
                    ..Default::default()
                }),
                fade_out: None,
            };
            if has("font-face") {
                families.push((range.clone(), self.shared.fonts.monospace.clone()));
            }
            highlights.push((range, highlight));
        }
        if highlights.is_empty() {
            return element.child(SharedString::from(text));
        }
        element.child(
            StyledText::new(text)
                .with_highlights(highlights)
                .with_font_family_overrides(families),
        )
    }

    pub fn button(
        &self,
        base: Stateful<Div>,
        key: Key,
        node: &Node,
        around: Around,
        extras: &mut Extras,
        cx: &mut App,
    ) -> Stateful<Div> {
        let state = self.state(key, node);
        let theme = &self.theme;
        let on = node.attr("pressed") == Some("true");
        let mut element = look::face(rigid(base, node), theme, state, node, on).justify_center();
        if on {
            element = element
                .bg(theme.accent)
                .border_color(theme.accent)
                .text_color(theme.on_accent);
        }
        let within = around.within(node, FlexDirection::Row);
        let element = self
            .styled(element, node, FlexDirection::Row, state)
            .children(
                node.children
                    .iter()
                    .filter_map(|&child| self.element(child, within, cx)),
            );
        if state == State::Disabled {
            return element;
        }
        let ring = self.ring(node, &self.shared.focus(key, cx), 6.);
        let shared = self.shared.clone();
        self.pressable(element, key, ring, extras, move |held, window, cx| {
            click(&shared, key, crate::view::modifiers(&held), window, cx)
        })
    }

    pub fn toggle(
        &self,
        base: Stateful<Div>,
        key: Key,
        node: &Node,
        switch: bool,
        extras: &mut Extras,
        cx: &mut App,
    ) -> Stateful<Div> {
        let state = self.state(key, node);
        let on = node.attr("checked") == Some("true");
        let theme = &self.theme;
        let (face, line) = if on {
            (theme.accent, theme.accent)
        } else if state == State::Held {
            (theme.down, theme.line)
        } else {
            (theme.face, theme.line)
        };
        let mark = div()
            .flex()
            .flex_none()
            .items_center()
            .border_1()
            .border_color(line)
            .bg(face);
        let mark = if switch {
            let knob = div().size(px(14.)).rounded(px(7.)).bg(if on {
                gpui::rgb(KNOB_FACE)
            } else {
                theme.faint
            });
            let mark = if on { mark.justify_end() } else { mark };
            mark.w(px(34.))
                .h(px(20.))
                .p(px(2.))
                .rounded(px(10.))
                .child(knob)
        } else {
            mark.size(px(18.))
                .rounded(px(4.))
                .justify_center()
                .children(on.then(|| sign(Sign::Check, 14., theme.on_accent)))
        };
        let mut element = rigid(base, node).items_center();
        if state == State::Disabled {
            element = element.opacity(0.5);
        }
        let caption = semantics::text(self.tree, key);
        let element = self
            .styled(element, node, FlexDirection::Row, state)
            .child(mark)
            .children((!caption.is_empty()).then(|| SharedString::from(caption)));
        if state == State::Disabled {
            return element;
        }
        let ring = self.ring(node, &self.shared.focus(key, cx), 4.);
        let shared = self.shared.clone();
        self.pressable(element, key, ring, extras, move |held, window, cx| {
            click(&shared, key, crate::view::modifiers(&held), window, cx)
        })
    }

    pub fn slider(
        &self,
        base: Stateful<Div>,
        key: Key,
        node: &Node,
        extras: &mut Extras,
        cx: &mut App,
    ) -> Stateful<Div> {
        const KNOB: f32 = 18.;
        let (min, max) = (number(node, "min", 0.), number(node, "max", 100.));
        let value = number(node, "value", min).clamp(min, max);
        let part = if max > min {
            ((value - min) / (max - min)) as f32
        } else {
            0.
        };
        let state = self.state(key, node);
        let theme = &self.theme;
        let full = div()
            .h_full()
            .w(relative(part))
            .rounded(px(2.))
            .bg(theme.accent);
        let knob = div()
            .absolute()
            .top(px(2. - KNOB / 2.))
            .left(relative(part))
            .ml(px(-KNOB / 2.))
            .size(px(KNOB))
            .rounded(px(KNOB / 2.))
            .border_1()
            .border_color(theme.line)
            .bg(if state == State::Held {
                gpui::rgb(KNOB_HELD)
            } else {
                gpui::rgb(KNOB_FACE)
            });
        let track = div()
            .relative()
            .w_full()
            .h(px(4.))
            .rounded(px(2.))
            .bg(theme.line)
            .child(full)
            .child(knob);
        // The knob's middle moves over the room without its two ends.
        let room = div()
            .w_full()
            .h(px(KNOB))
            .px(px(KNOB / 2.))
            .flex()
            .items_center()
            .child(track);
        let mut element = base.items_center();
        if node.attr("width").is_none() && node.attr("min-width").is_none() {
            element = element.min_w(px(120.));
        }
        if state == State::Disabled {
            element = element.opacity(0.5);
        }
        let element = self
            .styled(element, node, FlexDirection::Row, state)
            .aria_numeric_value(value)
            .aria_min_numeric_value(min)
            .aria_max_numeric_value(max)
            .aria_numeric_value_step(number(node, "step", 1.))
            .child(room);
        if state == State::Disabled {
            return element;
        }
        let focus = self.shared.focus(key, cx);
        extras.ring = Some(self.ring(node, &focus, 9.));
        let shared = self.shared.clone();
        extras.pressed = Some(Rc::new(move |press, window, cx| {
            let held = matches!(press.phase, Phase::Down | Phase::Move);
            shared.hold(held.then_some(key), cx);
            if press.phase == Phase::Cancel {
                return;
            }
            let room = (press.size.width - px(KNOB)).max(px(1.));
            let part = f64::from(((press.at.x - px(KNOB / 2.)) / room).clamp(0., 1.));
            set_slider(&shared, key, window, cx, move |_, min, max, _| {
                min + part * (max - min)
            });
        }));
        let shared = self.shared.clone();
        element
            .track_focus(&focus)
            .on_key_down(move |press: &KeyDownEvent, window, cx| {
                if !plain(press) {
                    return;
                }
                let by = match press.keystroke.key.as_str() {
                    "right" | "up" => 1.,
                    "left" | "down" => -1.,
                    "pageup" => 10.,
                    "pagedown" => -10.,
                    "home" => f64::NEG_INFINITY,
                    "end" => f64::INFINITY,
                    _ => return,
                };
                cx.stop_propagation();
                set_slider(&shared, key, window, cx, move |value, min, max, step| {
                    (value + by * step).clamp(min, max)
                });
            })
    }

    pub fn select(
        &self,
        base: Stateful<Div>,
        key: Key,
        node: &Node,
        extras: &mut Extras,
        cx: &mut App,
    ) -> Stateful<Div> {
        let value = node.attr("value").unwrap_or_default();
        let options = vocabulary::elements(self.tree, key).collect::<Vec<_>>();
        let chosen = options
            .iter()
            .position(|&option| self.tree.node(option).attr("value") == Some(value));
        let shown = chosen.map(|at| SharedString::from(semantics::text(self.tree, options[at])));
        let label = match &shown {
            Some(text) => div().child(text.clone()),
            None => {
                let hint = node.attr("placeholder").unwrap_or_default().to_owned();
                div().text_color(self.theme.faint).child(hint)
            }
        };
        let element = self
            .opener(base, key, node, label, extras, cx)
            .aria_value(shown.unwrap_or_default());
        let Some(lit) = self.shared.lit(key) else {
            return element;
        };
        let rows = options.iter().enumerate().map(|(at, &option)| {
            let tick = if Some(at) == chosen {
                let theme = &self.theme;
                sign(
                    Sign::Check,
                    12.,
                    if at == lit {
                        theme.on_accent
                    } else {
                        theme.ink
                    },
                )
            } else {
                div().size(px(12.)).flex_none().into_any_element()
            };
            let text = SharedString::from(semantics::text(self.tree, option));
            let row = self
                .choice(key, option, at, true)
                .child(tick)
                .child(text.clone())
                .role(Role::ListBoxOption)
                .aria_label(text)
                .aria_selected(Some(at) == chosen);
            let shared = self.shared.clone();
            self.chooser(option, None, row, move |window, cx| {
                click(&shared, option, Modifiers::default(), window, cx)
            })
        });
        let panel = self.choices(key).role(Role::ListBox).children(rows);
        element.child(self.below(key, panel))
    }

    pub fn menu(
        &self,
        base: Stateful<Div>,
        key: Key,
        node: &Node,
        extras: &mut Extras,
        cx: &mut App,
    ) -> Stateful<Div> {
        let caption = node.attr("caption").unwrap_or_default().to_owned();
        let label = div().child(caption);
        let element = self.opener(base, key, node, label, extras, cx);
        if self.shared.lit(key).is_none() {
            return element;
        }
        let items = vocabulary::elements(self.tree, key).enumerate();
        let rows = items.map(|(at, item)| {
            let node = self.tree.node(item);
            if vocabulary::tag(node) == "gui-divider" {
                return div()
                    .flex_none()
                    .h(px(1.))
                    .my(px(4.))
                    .bg(self.theme.line)
                    .into_any_element();
            }
            let text = SharedString::from(semantics::text(self.tree, item));
            let enabled = semantics::enabled(node);
            let row = self
                .choice(key, item, at, enabled)
                .child(text.clone())
                .role(Role::MenuItem)
                .aria_label(text)
                .aria_disabled(!enabled);
            if !enabled {
                return Frame::plain(item, self.shared, row);
            }
            let shared = self.shared.clone();
            self.chooser(item, None, row, move |window, cx| {
                click(&shared, item, Modifiers::default(), window, cx)
            })
        });
        let panel = self.choices(key).role(Role::Menu).children(rows);
        element.child(self.below(key, panel))
    }

    /// Make a row or a tab do something when it is clicked. The press gives
    /// `focus` the keyboard.
    fn chooser(
        &self,
        row: Key,
        focus: Option<FocusHandle>,
        element: Stateful<Div>,
        act: impl Fn(&mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let act = Rc::new(act);
        let ask = act.clone();
        let element = element.on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
            ask(window, cx)
        });
        let pressed = Rc::new(move |press: Press, window: &mut Window, cx: &mut App| {
            match (press.phase, &focus) {
                (Phase::Down, Some(focus)) => window.focus(focus, cx),
                (Phase::Up, _) if press.over => act(window, cx),
                _ => {}
            }
        });
        let grip = self.grip((row, 0), None, pressed, element);
        Frame::plain(row, self.shared, grip)
    }

    /// The button that opens a list of choices.
    fn opener(
        &self,
        base: Stateful<Div>,
        key: Key,
        node: &Node,
        label: Div,
        extras: &mut Extras,
        cx: &mut App,
    ) -> Stateful<Div> {
        let state = self.state(key, node);
        let label = label.flex_1().min_w(px(0.)).truncate();
        let element = look::face(rigid(base, node), &self.theme, state, node, false);
        let element = self
            .styled(element, node, FlexDirection::Row, state)
            .aria_expanded(self.shared.lit(key).is_some())
            .child(label)
            .child(sign(Sign::Open, 12., self.theme.faint));
        if state == State::Disabled {
            return element;
        }
        let focus = self.shared.focus(key, cx);
        extras.ring = Some(self.ring(node, &focus, 6.));
        extras.cursor = Some(CursorStyle::PointingHand);
        let shared = self.shared.clone();
        let toggle = move |window: &mut Window, cx: &mut App| {
            click(&shared, key, Modifiers::default(), window, cx)
        };
        let ask = toggle.clone();
        // It opens as the button goes down, as people expect of a menu.
        extras.pressed = Some(Rc::new(move |press, window, cx| {
            if press.phase == Phase::Down {
                toggle(window, cx);
            }
        }));
        let shared = self.shared.clone();
        element
            .track_focus(&focus)
            .on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
                ask(window, cx)
            })
            .on_key_down(move |press: &KeyDownEvent, window, cx| {
                if plain(press) && opener_key(&shared, key, press, window, cx) {
                    cx.stop_propagation();
                }
            })
    }

    pub fn tabs(
        &self,
        base: Stateful<Div>,
        key: Key,
        node: &Node,
        extras: &mut Extras,
        cx: &mut App,
    ) -> Stateful<Div> {
        let value = node.attr("value").unwrap_or_default();
        let theme = self.theme;
        let focus = self.shared.focus(key, cx);
        let tabs = vocabulary::elements(self.tree, key).map(|tab| {
            let of = self.tree.node(tab);
            let chosen = of.attr("value").unwrap_or_default() == value;
            let text = SharedString::from(semantics::text(self.tree, tab));
            let closing = (of.attr("closable").is_some() && node.listens("close")).then(|| {
                let cross = div()
                    .id("close")
                    .rounded(px(4.))
                    .hover(move |style| style.bg(theme.down))
                    .role(Role::Button)
                    .aria_label(SharedString::from(format!("Close {text}")))
                    .child(sign(Sign::Cross, 16., theme.faint));
                let shared = self.shared.clone();
                let pressed = Rc::new(move |press: Press, window: &mut Window, cx: &mut App| {
                    if press.phase == Phase::Up && press.over {
                        close_tab(&shared, tab, window, cx);
                    }
                });
                self.grip((tab, 1), Some(CursorStyle::PointingHand), pressed, cross)
            });
            let mut face = div()
                .id(ElementId::Integer(tab as u64))
                .flex()
                .flex_none()
                .items_center()
                .gap(px(6.))
                .px(px(12.))
                .py(px(6.))
                .border_b_2()
                .border_color(if chosen { theme.accent } else { rgba(0) })
                .text_color(if chosen { theme.ink } else { theme.faint });
            if !chosen {
                face = face.hover(move |style| style.bg(theme.over));
            }
            let face = face
                .role(Role::Tab)
                .aria_label(text.clone())
                .aria_selected(chosen)
                .child(text)
                .children(closing);
            let shared = self.shared.clone();
            self.chooser(tab, Some(focus.clone()), face, move |window, cx| {
                click(&shared, tab, Modifiers::default(), window, cx)
            })
        });
        let element = base.border_b_1().border_color(theme.line);
        let mut element = self.styled(element, node, FlexDirection::Row, State::Idle);
        if node.attr("gap").is_none() {
            element = element.gap(px(0.));
        }
        extras.ring = Some(self.ring(node, &focus, 4.));
        let shared = self.shared.clone();
        element
            .overflow_x_scroll()
            .track_scroll(&self.shared.scroll(key))
            .children(tabs)
            .track_focus(&focus)
            .on_key_down(move |press: &KeyDownEvent, window, cx| {
                if plain(press) && tabs_key(&shared, key, press, window, cx) {
                    cx.stop_propagation();
                }
            })
    }

    /// The editor of a field. It lives as long as the node.
    fn editor_of(&self, key: Key, node: &Node, many: bool, cx: &mut App) -> gpui::Entity<Editor> {
        if let Some(editor) = self.shared.editors.borrow().get(&key) {
            return editor.clone();
        }
        let shared = self.shared.clone();
        let focus = shared.focus(key, cx);
        let text = node.attr("value").unwrap_or_default();
        let editor = cx.new(|_| {
            let mut editor = Editor::new(key, shared.clone(), focus, many, text);
            let still = shared.still.as_ref();
            if let Some(held) = still.and_then(|still| still.editors.get(&key)) {
                editor.resume(held);
            }
            editor
        });
        // Its news, such as a moved caret, is news of the part around it.
        let shared = Rc::downgrade(self.shared);
        cx.observe(&editor, move |_, cx| {
            if let Some(shared) = shared.upgrade() {
                shared.redraw(key, cx);
            }
        })
        .detach();
        self.shared.editors.borrow_mut().insert(key, editor.clone());
        editor
    }

    #[allow(clippy::too_many_arguments)]
    pub fn editor(
        &self,
        base: Stateful<Div>,
        key: Key,
        node: &Node,
        many: bool,
        around: Around,
        extras: &mut Extras,
        cx: &mut App,
    ) -> Stateful<Div> {
        let state = if semantics::enabled(node) {
            State::Idle
        } else {
            State::Disabled
        };
        let word = |name| SharedString::from(node.attr(name).unwrap_or_default().to_owned());
        let editor = self.editor_of(key, node, many, cx);
        editor.update(cx, |editor, _| {
            editor.enabled = state == State::Idle;
            editor.read_only = node.attr("read-only").is_some();
            editor.placeholder = word("placeholder");
        });
        let theme = &self.theme;
        let mut element = base
            .relative()
            .items_center()
            .px(px(10.))
            .py(px(6.))
            .rounded(px(6.))
            .border_1()
            .border_color(theme.line)
            .bg(theme.face)
            .text_color(theme.ink);
        if state == State::Disabled {
            element = element.opacity(0.5);
        }
        if node.attr("width").is_none() && node.attr("min-width").is_none() {
            element = element.min_w(px(120.));
        }
        let element = self
            .styled(element, node, FlexDirection::Row, state)
            .aria_value(word("value"))
            .aria_placeholder(word("placeholder"))
            .child(EditorText {
                editor: editor.clone(),
                fills: around.settles(node).1,
                faint: theme.faint.into(),
                accent: self.accent(node).into(),
            })
            .children(many.then(|| {
                let (read, write) = (editor.clone(), editor.clone());
                Scrollbar {
                    id: (key, 1),
                    shared: self.shared.clone(),
                    track: Track {
                        read: Rc::new(move |cx| read.read(cx).reach()),
                        write: Rc::new(move |to, _, cx| {
                            write.update(cx, |editor, cx| editor.scroll_to(to, cx))
                        }),
                    },
                    across: false,
                    color: theme.thumb.into(),
                }
            }));
        if state == State::Disabled {
            return element;
        }
        let focus = self.shared.focus(key, cx);
        let mut ring = self.ring(node, &focus, 6.);
        ring.always = true;
        extras.ring = Some(ring);
        extras.cursor = Some(CursorStyle::IBeam);
        let pressed = editor.clone();
        let shared = self.shared.clone();
        extras.pressed = Some(Rc::new(move |press, window, cx| {
            // The editor counts from the window's corner.
            let place = shared.places.borrow().get(&key).copied();
            if let Some(place) = place {
                let at = press.at + place.bounds.origin;
                let press = Press { at, ..press };
                pressed.update(cx, |editor, cx| editor.press(press, window, cx));
            }
        }));
        element
            .track_focus(&focus)
            .on_key_down(move |press: &KeyDownEvent, window, cx| {
                if editor.update(cx, |editor, cx| editor.key(&press.keystroke, window, cx)) {
                    cx.stop_propagation();
                }
            })
    }

    pub fn image(&self, base: Stateful<Div>, key: Key, node: &Node, cx: &mut App) -> Stateful<Div> {
        let known = self.shared.images.borrow().get(&key).cloned();
        let picture = known.unwrap_or_else(|| {
            let picture = node
                .attr("source")
                .and_then(decode)
                .and_then(|image| image.to_image_data(cx.svg_renderer()).ok());
            self.shared.images.borrow_mut().insert(key, picture.clone());
            picture
        });
        let element = self.styled(base, node, FlexDirection::Row, State::Idle);
        let Some(picture) = picture else {
            // What a browser does for a picture it can't read: its words.
            let label = node.attr("label").unwrap_or_default().to_owned();
            return element
                .items_center()
                .text_color(self.theme.faint)
                .child(label);
        };
        let mut shown = img(picture)
            .object_fit(match node.attr("fit") {
                Some("cover") => ObjectFit::Cover,
                Some("fill") => ObjectFit::Fill,
                Some("none") => ObjectFit::None,
                _ => ObjectFit::Contain,
            })
            .grayscale(node.attr("grayscale").is_some())
            .max_w_full()
            .max_h_full();
        if node.attr("width").is_some() || node.attr("grow").is_some() {
            shown = shown.w_full();
        }
        if node.attr("height").is_some() {
            shown = shown.h_full();
        }
        if let Some(radius) = node.attr("radius").and_then(look::number) {
            shown = shown.rounded(px(radius));
        }
        element.child(shown)
    }

    /// The shapes of the canvas at `key`, or none for another element.
    pub fn shapes(&self, key: Key) -> Vec<Shape> {
        vocabulary::elements(self.tree, key)
            .filter_map(|child| Shape::of(self.tree.node(child), &self.theme))
            .collect()
    }

    pub fn canvas(&self, base: Stateful<Div>, key: Key, node: &Node) -> Stateful<Div> {
        // A named shape is an element, so that a person who can't see it, and
        // a specification, can find it.
        let named = vocabulary::elements(self.tree, key).filter_map(|child| {
            let node = self.tree.node(child);
            let name = node.attr("label")?.to_owned();
            let ([left, top], [right, bottom]) = Shape::of(node, &self.theme)?.figure.corners();
            let element = div()
                .id(ElementId::Integer(child as u64))
                .size_full()
                .role(Role::GraphicsObject)
                .aria_label(SharedString::from(name));
            self.shared.made.add("gui-shape");
            Some(
                div()
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .w(px(right - left))
                    .h(px(bottom - top))
                    .child(Frame::plain(child, self.shared, element)),
            )
        });
        let shapes = self.shapes(key);
        let fonts = self.shared.fonts.clone();
        let paint = canvas(
            |_, _, _| {},
            move |bounds, (), window, cx| {
                for shape in &shapes {
                    shape.paint(bounds.origin, &fonts, window, cx);
                }
            },
        );
        self.styled(base, node, FlexDirection::Column, State::Idle)
            .relative()
            .overflow_hidden()
            .child(paint.absolute().inset_0().size_full())
            .children(named)
    }

    pub fn divider(&self, base: Stateful<Div>, node: &Node, around: Around) -> Stateful<Div> {
        let element = base.flex_none().bg(self.theme.line);
        let mut element = self.styled(element, node, FlexDirection::Row, State::Idle);
        let across = around.along == FlexDirection::Row;
        let (thick, long) = if across {
            ("width", "height")
        } else {
            ("height", "width")
        };
        if node.attr(thick).is_none() {
            element = if across {
                element.w(px(1.))
            } else {
                element.h(px(1.))
            };
        }
        // It crosses its container however that aligns its children.
        if node.attr(long).is_none() {
            element.style().align_self = Some(gpui::AlignSelf::Stretch);
        }
        element
    }
}

/// A control keeps the size of its content unless its style says otherwise.
fn rigid(mut base: Stateful<Div>, node: &Node) -> Stateful<Div> {
    if node.attr("width") != Some("fill") && node.attr("grow").is_none() {
        base.style().flex_shrink = Some(0.);
    }
    base.whitespace_nowrap()
}

fn set_slider(
    shared: &Shared,
    key: Key,
    window: &mut Window,
    cx: &mut App,
    to: impl FnOnce(f64, f64, f64, f64) -> f64,
) {
    let word = {
        let session = shared.session.borrow();
        let node = session.tree().node(key);
        let (min, max) = (number(node, "min", 0.), number(node, "max", 100.));
        let value = number(node, "value", min);
        let word = stepped(node, to(value, min, max, number(node, "step", 1.)));
        if word.parse() == Ok(value) {
            return;
        }
        word
    };
    shared.say(key, "change", Say::Word(word), window, cx);
}

/// Set a slider to a number, as near as its steps come to it.
pub fn set_number(shared: &Shared, key: Key, word: &str, window: &mut Window, cx: &mut App) {
    let slider = shared.live(key).is_some_and(|(tag, _)| tag == "gui-slider");
    if let Some(to) = word
        .parse::<f64>()
        .ok()
        .filter(|to| slider && to.is_finite())
    {
        set_slider(shared, key, window, cx, |_, _, _, _| to);
    }
}

/// Click a control, by pointer, by key or through assistive technology.
pub fn click(shared: &Shared, key: Key, held: Modifiers, window: &mut Window, cx: &mut App) {
    let Some((tag, around)) = shared.live(key) else {
        return;
    };
    let attr = |key: Key, name: &str| {
        let session = shared.session.borrow();
        session.tree().node(key).attr(name).map(str::to_owned)
    };
    match (tag, around) {
        ("gui-button", _) => shared.say(key, "click", Say::Click(held), window, cx),
        ("gui-checkbox" | "gui-switch", _) => {
            let on = attr(key, "checked").as_deref() == Some("true");
            let next = if on { "false" } else { "true" };
            shared.say(key, "change", Say::Word(next.into()), window, cx);
        }
        ("gui-select" | "gui-menu", _) => {
            let first = shared.lit(key).is_none().then(|| first_choice(shared, key));
            shared.open(first.map(|at| (key, at)), cx);
        }
        ("gui-option" | "gui-menu-item", Some(owner)) => {
            let at = {
                let session = shared.session.borrow();
                vocabulary::elements(session.tree(), owner).position(|row| row == key)
            };
            // The choices may have closed since they were seen.
            if let Some(at) = at.filter(|_| shared.lit(owner).is_some()) {
                choose(shared, owner, at, window, cx);
            }
        }
        ("gui-tab", Some(tabs)) => {
            let value = attr(key, "value").unwrap_or_default();
            if attr(tabs, "value").unwrap_or_default() != value {
                shared.say(tabs, "change", Say::Word(value), window, cx);
            }
        }
        _ => {}
    }
}

/// Ask the program to close a tab.
pub fn close_tab(shared: &Shared, tab: Key, window: &mut Window, cx: &mut App) {
    let Some(("gui-tab", Some(tabs))) = shared.live(tab) else {
        return;
    };
    let value = {
        let session = shared.session.borrow();
        let node = session.tree().node(tab);
        let value = node.attr("value").unwrap_or_default().to_owned();
        node.attr("closable").map(|_| value)
    };
    if let Some(value) = value {
        shared.say(tabs, "close", Say::Word(value), window, cx);
    }
}

/// The row that a menu or select starts at when it opens: what is chosen, or
/// the first that can be.
fn first_choice(shared: &Shared, key: Key) -> usize {
    let session = shared.session.borrow();
    let tree = session.tree();
    let value = tree.node(key).attr("value");
    vocabulary::elements(tree, key)
        .position(|row| value.is_some() && tree.node(row).attr("value") == value)
        .or_else(|| next_choice(tree, key, None, true))
        .unwrap_or(0)
}

/// The row after or before `at` that can be chosen, or the first or last.
fn next_choice(tree: &Tree, key: Key, at: Option<usize>, forward: bool) -> Option<usize> {
    let mut rows = vocabulary::elements(tree, key)
        .map(|row| tree.node(row))
        .enumerate()
        .filter(|(_, node)| vocabulary::tag(node) != "gui-divider" && semantics::enabled(node))
        .map(|(at, _)| at);
    match (at, forward) {
        (Some(at), true) => rows.find(|&row| row > at),
        (Some(at), false) => rows.take_while(|&row| row < at).last(),
        (None, true) => rows.next(),
        (None, false) => rows.last(),
    }
}

/// Take row `at` of the open menu or select, and close it.
fn choose(shared: &Shared, key: Key, at: usize, window: &mut Window, cx: &mut App) {
    let said = {
        let session = shared.session.borrow();
        let tree = session.tree();
        let Some(row) = vocabulary::elements(tree, key).nth(at) else {
            return;
        };
        let node = tree.node(row);
        if !semantics::enabled(node) || vocabulary::tag(node) == "gui-divider" {
            return;
        }
        match node.attr("value") {
            Some(value) if tree.node(key).attr("value") == Some(value) => None,
            Some(value) => Some((key, "change", Say::Word(value.to_owned()))),
            None => Some((row, "click", Say::Click(Modifiers::default()))),
        }
    };
    shared.open(None, cx);
    if let Some((key, event, say)) = said {
        shared.say(key, event, say, window, cx);
    }
}

/// Answers whether the menu or select at `key` took the key press.
fn opener_key(
    shared: &Shared,
    key: Key,
    press: &KeyDownEvent,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let word = press.keystroke.key.as_str();
    let Some(at) = shared.lit(key) else {
        let opens = matches!(word, "enter" | "space" | "down" | "up");
        if opens {
            shared.open(Some((key, first_choice(shared, key))), cx);
        }
        return opens;
    };
    let to = {
        let session = shared.session.borrow();
        let tree = session.tree();
        match word {
            "enter" | "space" | "escape" => None,
            "down" => next_choice(tree, key, Some(at), true),
            "up" => next_choice(tree, key, Some(at), false),
            "home" => next_choice(tree, key, None, true),
            "end" => next_choice(tree, key, None, false),
            // The focus moves on, and the choices close behind it.
            "tab" => {
                drop(session);
                shared.open(None, cx);
                return false;
            }
            // A letter goes to the next row that starts with it.
            _ if word.chars().count() == 1 => {
                let rows = vocabulary::elements(tree, key).collect::<Vec<_>>();
                (at + 1..rows.len()).chain(0..=at).find(|&at| {
                    rows.get(at).is_some_and(|&row| {
                        semantics::text(tree, row).to_lowercase().starts_with(word)
                            && semantics::enabled(tree.node(row))
                    })
                })
            }
            _ => None,
        }
    };
    match (word, to) {
        ("enter" | "space", _) => choose(shared, key, at, window, cx),
        ("escape", _) => shared.open(None, cx),
        (_, Some(to)) => {
            shared.open(Some((key, to)), cx);
            shared.scroll(key).scroll_to_item(to);
        }
        // While the choices are open no other control hears the keys.
        _ => {}
    }
    true
}

/// Answers whether the tabs at `key` took the key press.
fn tabs_key(
    shared: &Shared,
    key: Key,
    press: &KeyDownEvent,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let (event, word, same) = {
        let session = shared.session.borrow();
        let tree = session.tree();
        let chosen = tree.node(key).attr("value").unwrap_or_default();
        let tabs = vocabulary::elements(tree, key)
            .map(|tab| tree.node(tab))
            .collect::<Vec<_>>();
        let value = |at: usize| tabs[at].attr("value").unwrap_or_default();
        let Some(last) = tabs.len().checked_sub(1) else {
            return false;
        };
        let now = (0..=last).find(|&at| value(at) == chosen);
        let at = now.unwrap_or(0);
        let (event, to) = match press.keystroke.key.as_str() {
            "left" => ("change", at.saturating_sub(1)),
            "right" => ("change", (at + 1).min(last)),
            "home" => ("change", 0),
            "end" => ("change", last),
            "delete" if now.is_some() && tabs[at].attr("closable").is_some() => ("close", at),
            _ => return false,
        };
        let same = event == "change" && value(to) == chosen;
        (event, value(to).to_owned(), same)
    };
    if !same {
        shared.say(key, event, Say::Word(word), window, cx);
    }
    true
}

/// The picture in a Base64 word, by what its bytes start with.
fn decode(word: &str) -> Option<Image> {
    let bytes = base64(word)?;
    let format = match bytes.as_slice() {
        [0x89, b'P', b'N', b'G', ..] => ImageFormat::PNG,
        [0xff, 0xd8, 0xff, ..] => ImageFormat::JPEG,
        [b'G', b'I', b'F', b'8', ..] => ImageFormat::GIF,
        [b'B', b'M', ..] => ImageFormat::BMP,
        [b'I', b'I', 42, 0, ..] | [b'M', b'M', 0, 42, ..] => ImageFormat::TIFF,
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => ImageFormat::WEBP,
        _ => {
            let head = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]);
            head.contains("<svg").then_some(ImageFormat::SVG)?
        }
    };
    Some(Image::from_bytes(format, bytes))
}

fn base64(word: &str) -> Option<Vec<u8>> {
    let word = word.trim_end_matches('=');
    let mut out = Vec::with_capacity(word.len() / 4 * 3 + 2);
    let (mut bits, mut count) = (0u32, 0);
    for byte in word.bytes() {
        let six = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = bits << 6 | u32::from(six);
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_reads_what_image_roc_writes() {
        assert_eq!(base64("TWFu").unwrap(), b"Man");
        assert_eq!(base64("TWE=").unwrap(), b"Ma");
        assert_eq!(base64("/+++").unwrap(), [255, 239, 190]);
        assert_eq!(base64(""), Some(Vec::new()));
        assert_eq!(base64("T*Fu"), None);
    }
}
