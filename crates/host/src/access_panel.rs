//! The window in which a person sees what the application may reach, and takes
//! it back.
//!
//! The host draws it from the sealed grants. The application can't see it,
//! change it or stop it, and no locator finds what is in it: a list that the
//! application drew would only say what the application wants.

use crate::run::Native;
use gpui::{
    AnyElement, App, AppContext, Bounds, Context, ElementId, FocusHandle, FontWeight,
    InteractiveElement, IntoElement, KeyBinding, ParentElement, Render, StatefulInteractiveElement,
    Styled, Task, TitlebarOptions, Window, WindowBounds, WindowHandle, WindowOptions, actions, div,
    px, rgb, size,
};
use roc_gui_services::access::{Feature, Line};
use roc_gui_services::stored::Remembered;
use std::cell::Cell;
use std::rc::Rc;

actions!(roc_gui, [ShowAppAccess]);

/// Its own colors, so that nobody takes it for the application's window.
const GROUND: u32 = 0x1b2733;
const INK: u32 = 0xeef2f5;
const QUIET: u32 = 0xa9b8c5;
const EDGE: u32 = 0x3d5266;
const BUTTON: u32 = 0x8a3a2e;

struct Panel {
    native: Rc<Native>,
    focus: FocusHandle,
    remembered: Vec<Remembered>,
}

/// Open the window with Ctrl-Shift-A, or Command-Shift-A on a Mac.
pub fn install(native: Rc<Native>, cx: &mut App) {
    let keys = if cfg!(target_os = "macos") {
        "cmd-shift-a"
    } else {
        "ctrl-shift-a"
    };
    cx.bind_keys([KeyBinding::new(keys, ShowAppAccess, None)]);
    let open: Rc<Cell<Option<WindowHandle<Panel>>>> = Rc::default();
    cx.on_action(move |_: &ShowAppAccess, cx| {
        let shown = open.get().is_some_and(|window| {
            let front = window.update(cx, |_, window, _| window.activate_window());
            front.is_ok()
        });
        if shown {
            return;
        }
        let opening = show(native.clone(), cx);
        let open = open.clone();
        cx.spawn(async move |_| match opening.await {
            Ok(window) => open.set(Some(window)),
            Err(error) => eprintln!("roc-gui: can't show the access of the app: {error:#}"),
        })
        .detach();
    });
}

fn show(native: Rc<Native>, cx: &mut App) -> Task<anyhow::Result<WindowHandle<Panel>>> {
    let bounds = Bounds::centered(None, size(px(620.), px(480.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some("App access".into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    cx.open_window(options, |window, cx| {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        cx.new(|_| Panel {
            remembered: native.outside.jobs.keeper.remembered(),
            native,
            focus,
        })
    })
}

impl Panel {
    fn row(name: String, details: &[String], end: AnyElement) -> AnyElement {
        let details = details.iter().cloned();
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .py(px(10.))
            .border_b_1()
            .border_color(rgb(EDGE))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(name)
                    .children(
                        details.map(|line| div().text_sm().text_color(rgb(QUIET)).child(line)),
                    ),
            )
            .child(end)
            .into_any_element()
    }

    fn button(
        id: impl Into<ElementId>,
        label: &'static str,
        act: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id(id)
            .px(px(12.))
            .py(px(5.))
            .rounded(px(6.))
            .bg(rgb(BUTTON))
            .cursor_pointer()
            .border_2()
            .border_color(rgb(BUTTON))
            .tab_index(0)
            .focus(|style| style.border_color(rgb(INK)))
            .child(label)
            .on_click(cx.listener(move |panel, _, window, cx| {
                act(panel, window, cx);
                // The button may be gone, and keys go on from here.
                window.focus(&panel.focus, cx);
                cx.notify();
            }))
            .into_any_element()
    }
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lines = self.native.outside.access.lines();
        let is_empty = lines.is_empty();
        let mut rows = Vec::new();
        for (at, line) in lines.into_iter().enumerate() {
            let Line {
                feature,
                what,
                listed,
                withdrawn,
            } = line;
            let end = if withdrawn {
                div()
                    .text_color(rgb(QUIET))
                    .child("withdrawn")
                    .into_any_element()
            } else {
                Self::button(("withdraw", at), "Withdraw", withdraw(feature), cx)
            };
            rows.push(Self::row(what.to_owned(), &listed, end));
        }
        for (at, file) in self.remembered.clone().into_iter().enumerate() {
            let name = file.name.clone();
            let forget = move |panel: &mut Self, _: &mut Window, _: &mut Context<Self>| {
                let keeper = &panel.native.outside.jobs.keeper;
                keeper.forget(&file);
                panel.remembered = keeper.remembered();
            };
            let end = Self::button(("forget", at), "Forget", forget, cx);
            let details = ["It may open this file again without asking".to_owned()];
            rows.push(Self::row(name, &details, end));
        }
        div()
            .id("access")
            .track_focus(&self.focus)
            .on_key_down(|press, window, cx| {
                let held = press.keystroke.modifiers;
                match press.keystroke.key.as_str() {
                    "tab" if held.shift => window.focus_prev(cx),
                    "tab" => window.focus_next(cx),
                    "escape" => window.remove_window(),
                    _ => return,
                }
                cx.stop_propagation();
            })
            .size_full()
            .overflow_y_scroll()
            .p(px(20.))
            .bg(rgb(GROUND))
            .text_color(rgb(INK))
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::BOLD)
                    .child("What this application may do"),
            )
            .child(
                div()
                    .pb(px(8.))
                    .text_sm()
                    .text_color(rgb(QUIET))
                    .child(if is_empty {
                        "It can reach nothing outside of its own window and storage."
                    } else {
                        "What you withdraw is refused until it starts again."
                    }),
            )
            .children(rows)
    }
}

fn withdraw(feature: Feature) -> impl Fn(&mut Panel, &mut Window, &mut Context<Panel>) {
    move |panel, _, _| panel.native.outside.withdraw(feature)
}
