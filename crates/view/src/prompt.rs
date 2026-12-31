//! A question that the host asks in the window, on a desktop that has no such
//! dialog of its own.
//!
//! GPUI draws one that only a pointer can answer. This one takes the keyboard,
//! says to assistive technology what it is, and has the colors of the window.

use crate::look::Theme;
use crate::view::AppView;
use gpui::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, KeyDownEvent, ParentElement, PromptButton, PromptResponse,
    Render, Role, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder, px, rgba,
};

struct Question {
    message: SharedString,
    detail: Option<SharedString>,
    answers: Vec<(PromptButton, FocusHandle)>,
    /// The answer that changes nothing.
    safe: usize,
    /// The window that is asked about, for its colors.
    around: Option<Entity<AppView>>,
}

/// Have every question of [`Window::prompt`] asked in the window.
pub fn install(cx: &mut App) {
    cx.set_prompt_builder(|_, message, detail, answers, handle, window, cx| {
        let question = Question {
            message: message.to_owned().into(),
            detail: detail.map(|detail| detail.to_owned().into()),
            answers: answers
                .iter()
                .map(|answer| (answer.clone(), cx.focus_handle()))
                .collect(),
            safe: answers
                .iter()
                .position(PromptButton::is_cancel)
                .unwrap_or(0),
            around: window.root::<AppView>().flatten(),
        };
        let question = cx.new(|_| question);
        handle.with_view(question, window, cx)
    });
}

impl EventEmitter<PromptResponse> for Question {}

impl Focusable for Question {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.answers[self.safe].1.clone()
    }
}

impl Question {
    /// The focus stays among the answers.
    fn step(&self, back: bool, window: &mut Window, cx: &mut App) {
        let count = self.answers.len();
        let at = self
            .answers
            .iter()
            .position(|(_, focus)| focus.is_focused(window))
            .unwrap_or(self.safe);
        let next = (at + if back { count - 1 } else { 1 }) % count;
        window.focus(&self.answers[next].1, cx);
    }

    fn key(&mut self, press: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match press.keystroke.key.as_str() {
            "tab" => self.step(press.keystroke.modifiers.shift, window, cx),
            "left" | "up" => self.step(true, window, cx),
            "right" | "down" => self.step(false, window, cx),
            "escape" => cx.emit(PromptResponse(self.safe)),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }
}

impl Render for Question {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let around = self.around.as_ref();
        let theme = Theme::new(around.is_some_and(|view| view.read(cx).is_dark(window)));
        let answers = self
            .answers
            .iter()
            .enumerate()
            .map(|(at, (answer, focus))| {
                let is_focused = focus.is_focused(window);
                div()
                    .id(at)
                    .track_focus(focus)
                    .role(Role::Button)
                    .aria_label(answer.label().clone())
                    .p(px(2.))
                    .rounded(px(8.))
                    .border_2()
                    .border_color(rgba(0))
                    .when(is_focused, |ring| ring.border_color(theme.accent))
                    .child(
                        div()
                            .px(px(12.))
                            .py(px(6.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(theme.line)
                            .bg(theme.face)
                            .hover(|face| face.bg(theme.over))
                            .child(answer.label().clone()),
                    )
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.stop_propagation();
                        cx.emit(PromptResponse(at));
                    }))
            })
            .collect::<Vec<_>>();
        let panel = div()
            .id("question")
            .role(Role::AlertDialog)
            .aria_label(self.message.clone())
            .when_some(self.detail.clone(), |panel, detail| {
                panel.aria_description(detail)
            })
            .on_key_down(cx.listener(Self::key))
            .flex()
            .flex_col()
            .gap(px(12.))
            .w(px(380.))
            .max_w_full()
            .p(px(20.))
            .rounded(px(12.))
            .border_1()
            .border_color(theme.line)
            .bg(theme.panel)
            .text_color(theme.ink)
            .text_size(px(14.))
            .shadow_lg()
            .child(
                div()
                    .text_size(px(17.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.message.clone()),
            )
            .children(self.detail.clone())
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap(px(6.))
                    .children(answers),
            );
        div()
            .id("shade")
            .occlude()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000066))
            .child(panel)
    }
}
