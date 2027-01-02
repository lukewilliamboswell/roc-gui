//! A person types into a field, and the program has the last word.

mod common;

use common::{Bench, TEXT, echo};
use gpui::{point, px};
use roc_gui_wire::build::Commands;

/// The listener policy of a field whose program takes what it is sent.
const EDITED: u32 = 64;

fn field(tag: &str, value: &str, policies: u32) -> Commands {
    let mut out = Commands::new();
    out.element(1, 0, 0, "gui-window")
        .attr(1, "title", Some("Test"))
        .element(2, 1, 0, tag)
        .attr(2, "value", Some(value))
        .attr(2, "label", Some("Name"))
        .listen_with(2, 7, "input", TEXT, policies);
    if tag == "gui-text-field" {
        out.listen_with(2, 8, "submit", TEXT, 0);
    }
    out
}

fn value(bench: &mut Bench) -> String {
    bench.attr(2, "value").unwrap()
}

#[test]
fn typing_reaches_the_program_letter_by_letter() {
    for policies in [0, EDITED] {
        // One program sets the value, and the other takes it in silence.
        let mut bench = Bench::new(&field("gui-text-field", "", policies), move |_, h, text| {
            let mut out = Commands::new();
            if h == 7 && policies == 0 {
                out.attr(2, "value", Some(std::str::from_utf8(text).unwrap()));
            }
            out
        });
        bench.press("tab");
        bench.type_text("Zoë");
        bench.press("enter");
        let heard = [(7, "Z"), (7, "Zo"), (7, "Zoë"), (8, "")];
        assert_eq!(bench.said(), heard.map(|(at, text)| (at, text.to_owned())));
        assert_eq!(value(&mut bench), "Zoë");
        bench.press("backspace");
        assert_eq!(value(&mut bench), "Zo");
    }
}

#[test]
fn the_program_can_change_or_refuse_an_edit() {
    // Upper case, and no more than three letters.
    let mut bench = Bench::new(&field("gui-text-field", "", 0), |_, _, text| {
        let text = std::str::from_utf8(text).unwrap().to_uppercase();
        let mut out = Commands::new();
        if text.len() <= 3 {
            out.attr(2, "value", Some(&text));
        }
        out
    });
    bench.press("tab");
    bench.type_text("abcde");
    assert_eq!(value(&mut bench), "ABC");
    // The caret is where the typing was.
    bench.press("left");
    bench.press("backspace");
    bench.type_text("x");
    assert_eq!(value(&mut bench), "AXC");
    // What was refused is no step on the way back.
    bench.type_text("y");
    for _ in 0..12 {
        bench.press("ctrl-z");
    }
    assert_eq!(value(&mut bench), "");
}

#[test]
fn keys_move_select_copy_and_undo() {
    let mut bench = Bench::new(
        &field("gui-text-field", "one two three", 0),
        echo(&[(7, 2, "value")]),
    );
    bench.press("tab");
    bench.press("ctrl-left");
    bench.press("ctrl-shift-left");
    bench.press("ctrl-x");
    assert_eq!(value(&mut bench), "one three");
    bench.press("home");
    bench.press("ctrl-v");
    assert_eq!(value(&mut bench), "two one three");
    bench.press("ctrl-z");
    bench.press("ctrl-z");
    assert_eq!(value(&mut bench), "one two three");
    bench.press("ctrl-shift-z");
    assert_eq!(value(&mut bench), "one three");
    bench.press("ctrl-a");
    bench.type_text("new");
    assert_eq!(value(&mut bench), "new");
    bench.press("ctrl-z");
    assert_eq!(
        value(&mut bench),
        "one three",
        "letters are undone together"
    );
    // An emoji of several code points is one step.
    bench.press("ctrl-a");
    bench.type_text("a👩‍🚀");
    bench.press("backspace");
    assert_eq!(value(&mut bench), "a");
}

#[test]
fn a_text_area_takes_lines_and_moves_between_them() {
    let mut bench = Bench::new(&field("gui-text-area", "", 0), echo(&[(7, 2, "value")]));
    bench.press("tab");
    bench.type_text("first");
    bench.press("enter");
    bench.type_text("a");
    bench.press("enter");
    bench.type_text("third");
    assert_eq!(value(&mut bench), "first\na\nthird");
    // The column is kept over the short line.
    bench.press("up");
    bench.press("up");
    bench.type_text("!");
    assert_eq!(value(&mut bench), "first!\na\nthird");
    bench.press("ctrl-end");
    bench.press("shift-up");
    bench.press("backspace");
    assert_eq!(value(&mut bench), "first!\na");
}

#[test]
fn a_pointer_selects_text() {
    let mut bench = Bench::new(
        &field("gui-text-field", "one two", 0),
        echo(&[(7, 2, "value")]),
    );
    let bounds = bench.place(2).unwrap();
    let start = point(bounds.left() + px(12.), bounds.center().y);
    bench.down(start, 2);
    bench.up(start);
    bench.type_text("1");
    assert_eq!(value(&mut bench), "1 two");
    bench.drag(start, start + point(px(700.), px(0.)));
    bench.type_text("2");
    assert_eq!(value(&mut bench), "2");
}

#[test]
fn a_shortcut_that_types_waits_and_others_do_not() {
    let mut page = field("gui-text-field", "", 0);
    page.element(4, 1, 0, "gui-shortcut")
        .attr(4, "keymap-down", Some("pa-----1:apa----P1:a"))
        .listen_with(4, 9, "keydown", 4, 16);
    let mut bench = Bench::new(&page, echo(&[(7, 2, "value")]));
    bench.press("a");
    let handlers = |bench: &mut Bench| {
        let heard = std::mem::take(&mut *bench.heard.borrow_mut());
        heard.iter().map(|heard| heard.1).collect::<Vec<_>>()
    };
    assert_eq!(handlers(&mut bench), [9]);
    bench.press("tab");
    bench.type_text("a");
    assert_eq!(value(&mut bench), "a");
    assert_eq!(handlers(&mut bench), [7]);
}

#[test]
fn a_field_that_is_read_only_can_be_copied() {
    let mut page = field("gui-text-field", "keep", 0);
    page.attr(2, "read-only", Some("true"));
    let mut bench = Bench::new(&page, echo(&[(7, 2, "value")]));
    bench.press("tab");
    bench.type_text("x");
    bench.press("ctrl-a");
    bench.press("ctrl-x");
    bench.press("ctrl-z");
    assert_eq!(value(&mut bench), "keep");
    assert_eq!(bench.said(), []);
}

/// A program shows a field and asks for its text to be selected in one turn.
#[test]
fn the_text_of_a_new_field_can_be_selected() {
    const SELECT: u8 = 3;
    let mut bench = Bench::new(&field("gui-text-field", "", 0), |_, handler, text| {
        let mut out = Commands::new();
        if handler == 8 {
            out.element(3, 1, 0, "gui-text-field")
                .attr(3, "value", Some("before"))
                .listen_with(3, 9, "input", TEXT, 0)
                .refer(SELECT, 3);
        } else {
            out.attr(3, "value", Some(std::str::from_utf8(text).unwrap()));
        }
        out
    });
    bench.press("tab");
    bench.press("enter");
    assert_eq!(bench.focused(), Some(3));
    bench.type_text("x");
    assert_eq!(bench.attr(3, "value").unwrap(), "x");
}

#[test]
fn redo_ends_when_the_program_changes_the_text() {
    let mut bench = Bench::new(&field("gui-text-field", "", 0), |_, handler, text| {
        let mut out = Commands::new();
        match handler {
            7 => out.attr(2, "value", Some(std::str::from_utf8(text).unwrap())),
            _ => out.attr(2, "value", Some("é")),
        };
        out
    });
    bench.press("tab");
    bench.type_text("one two");
    bench.press("ctrl-z");
    assert_eq!(value(&mut bench), "one");
    bench.press("enter");
    assert_eq!(value(&mut bench), "é");
    bench.press("ctrl-shift-z");
    assert_eq!(value(&mut bench), "é");
}

#[test]
fn a_press_between_a_turn_and_its_frame_lands_in_the_new_text() {
    let mut page = field("gui-text-area", "a long line of text", 0);
    page.element(3, 1, 0, "gui-button").listen(3, 9, "click");
    for clicks in 1..=3 {
        for across in [12., 20., 100.] {
            let mut bench = Bench::new(&page, |_, handler, text| {
                let mut out = Commands::new();
                match handler {
                    9 => out.attr(2, "value", Some("éé")),
                    _ => out.attr(2, "value", Some(std::str::from_utf8(text).unwrap())),
                };
                out
            });
            let bounds = bench.place(2).unwrap();
            let at = point(bounds.left() + px(across), bounds.top() + px(14.));
            bench.press_after(3, 9, at, clicks);
            bench.up(at);
            bench.type_text("a");
            assert!(value(&mut bench).contains('a'));
        }
    }
}
