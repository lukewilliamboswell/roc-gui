//! A question that the host asks is answered without a pointer, and holds the
//! keyboard until then.

mod common;

use common::{Bench, TEXT};
use gpui::{AppContext, PromptButton, PromptLevel};
use roc_gui_wire::build::Commands;
use std::cell::Cell;
use std::rc::Rc;

fn bench() -> Bench {
    let mut out = Commands::new();
    out.element(1, 0, 0, "gui-window")
        .element(2, 1, 0, "gui-text-field")
        .attr(2, "label", Some("Name"))
        .attr(2, "value", Some(""))
        .listen_with(2, 1, "input", TEXT, 0);
    let mut bench = Bench::new(&out, |_, _, _| Commands::new());
    bench.cx.update(roc_gui_view::prompt::install);
    bench.click(2);
    assert_eq!(bench.focused(), Some(2));
    bench
}

/// Ask, and have the answer put in what is returned.
fn ask(bench: &mut Bench) -> Rc<Cell<Option<usize>>> {
    let answer = Rc::new(Cell::new(None));
    let kept = answer.clone();
    bench
        .cx
        .update_window(bench.window.into(), |_, window, cx| {
            let answers = [PromptButton::ok("Leave"), PromptButton::cancel("Stay")];
            let asked = window.prompt(PromptLevel::Warning, "Leave?", None, &answers, cx);
            cx.spawn(async move |_| kept.set(asked.await.ok())).detach();
        })
        .unwrap();
    bench.draw();
    answer
}

#[test]
fn the_keyboard_answers_and_goes_back() {
    let mut bench = bench();
    // The answer that changes nothing has the keyboard first.
    for (keys, expected) in [
        (&["enter"][..], 1),
        (&["space"], 1),
        (&["tab", "enter"], 0),
        (&["shift-tab", "space"], 0),
        (&["tab", "tab", "enter"], 1),
        (&["left", "enter"], 0),
        (&["tab", "escape"], 1),
    ] {
        let answer = ask(&mut bench);
        for key in keys {
            assert_eq!(answer.get(), None, "{keys:?}");
            bench.press(key);
        }
        assert_eq!(answer.get(), Some(expected), "{keys:?}");
        assert_eq!(bench.focused(), Some(2), "{keys:?}");
    }
}

#[test]
fn nothing_reaches_the_application_meanwhile() {
    let mut bench = bench();
    ask(&mut bench);
    bench.type_text("x");
    bench.click(2);
    bench.type_text("y");
    assert_eq!(bench.said(), []);
    assert_eq!(bench.focused(), None);
}
