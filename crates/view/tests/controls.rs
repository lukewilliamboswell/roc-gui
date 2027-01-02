//! Each control does the same for a pointer and for the keyboard, and tells
//! the program what it asks for.

mod common;

use common::{Bench, TEXT, echo};
use gpui::{point, px};
use roc_gui_wire::build::Commands;

fn window() -> Commands {
    let mut out = Commands::new();
    out.element(1, 0, 0, "gui-window")
        .attr(1, "title", Some("Test"))
        .attr(1, "align", Some("start"));
    out
}

fn said(handler: u32, words: &[&str]) -> Vec<(u32, String)> {
    words
        .iter()
        .map(|word| (handler, (*word).to_owned()))
        .collect()
}

#[test]
fn a_checkbox_changes_by_click_and_by_space() {
    let mut page = window();
    page.element(2, 1, 0, "gui-checkbox")
        .attr(2, "checked", Some("false"))
        .listen_with(2, 7, "change", TEXT, 0)
        .text(3, 2, 0, "Remember")
        .element(4, 1, 0, "gui-switch")
        .attr(4, "checked", Some("true"))
        .attr(4, "enabled", Some("false"))
        .listen_with(4, 8, "change", TEXT, 0);
    let mut bench = Bench::new(&page, echo(&[(7, 2, "checked")]));
    bench.click(2);
    assert_eq!(bench.focused(), Some(2));
    bench.press("space");
    assert_eq!(bench.said(), said(7, &["true", "false"]));
    // Leaving the control before letting go takes the press back.
    let at = bench.middle(2);
    bench.drag(at, at + point(px(300.), px(300.)));
    bench.click(4);
    assert_eq!(bench.said(), []);
}

#[test]
fn a_slider_moves_in_steps_inside_its_range() {
    let mut page = window();
    page.element(2, 1, 0, "gui-slider")
        .attr(2, "value", Some("1"))
        .attr(2, "min", Some("0"))
        .attr(2, "max", Some("2"))
        .attr(2, "step", Some("0.25"))
        .attr(2, "width", Some("218"))
        .listen_with(2, 7, "change", TEXT, 0);
    let mut bench = Bench::new(&page, echo(&[(7, 2, "value")]));
    let bounds = bench.place(2).unwrap();
    // The knob's middle has 200 pixels, so 25 to a step.
    let at = |x: f32| point(bounds.left() + px(9. + x), bounds.center().y);
    bench.drag(at(100.), at(140.));
    assert_eq!(bench.said(), said(7, &["1.25", "1.50"]));
    for key in ["right", "end", "right", "home", "pageup", "left"] {
        bench.press(key);
    }
    assert_eq!(
        bench.said(),
        said(7, &["1.75", "2.00", "0", "2.00", "1.75"])
    );
}

fn select() -> Commands {
    let mut page = window();
    page.element(2, 1, 0, "gui-select")
        .attr(2, "value", Some("b"))
        .listen_with(2, 7, "change", TEXT, 0);
    for (at, (value, text)) in [("a", "Apple"), ("b", "Banana"), ("c", "Cherry")]
        .into_iter()
        .enumerate()
    {
        let id = 10 + 2 * at as u32;
        page.element(id, 2, 0, "gui-option")
            .attr(id, "value", Some(value))
            .text(id + 1, id, 0, text);
    }
    page
}

#[test]
fn a_select_opens_and_takes_a_choice() {
    let mut bench = Bench::new(&select(), echo(&[(7, 2, "value")]));
    assert_eq!(bench.place(10), None);
    bench.click(2);
    assert!(bench.place(10).is_some());
    bench.click(14);
    assert_eq!(bench.said(), said(7, &["c"]));
    assert_eq!(bench.place(10), None, "a choice closes it");

    // Choosing what is chosen says nothing.
    bench.press("down");
    bench.press("enter");
    assert_eq!(bench.said(), []);
    // A letter goes to the choice that starts with it.
    bench.press("space");
    bench.press("a");
    bench.press("enter");
    assert_eq!(bench.said(), said(7, &["a"]));

    bench.press("enter");
    bench.press("escape");
    assert_eq!(bench.place(10), None);
    // A press elsewhere closes it, and a press on its button does too.
    bench.click(2);
    bench.click_at(point(px(700.), px(500.)));
    assert_eq!(bench.place(10), None);
    bench.click(2);
    bench.click(2);
    assert_eq!(bench.place(10), None);
    assert_eq!(bench.said(), []);
}

#[test]
fn a_menu_passes_over_what_can_not_be_chosen() {
    let mut page = window();
    page.element(2, 1, 0, "gui-menu")
        .attr(2, "caption", Some("File"));
    page.element(10, 2, 0, "gui-menu-item")
        .attr(10, "enabled", Some("false"))
        .listen(10, 7, "click")
        .text(11, 10, 0, "Save");
    page.element(12, 2, 0, "gui-divider");
    for (id, handler, text) in [(14, 8, "Print"), (16, 9, "Quit")] {
        page.element(id, 2, 0, "gui-menu-item")
            .listen(id, handler, "click")
            .text(id + 1, id, 0, text);
    }
    let mut bench = Bench::new(&page, |_, _, _| Commands::new());
    let handlers = |bench: &mut Bench| {
        bench
            .said()
            .into_iter()
            .map(|(handler, _)| handler)
            .collect::<Vec<_>>()
    };
    bench.click(2);
    bench.press("enter");
    assert_eq!(handlers(&mut bench), [8], "the first that is enabled");
    bench.press("enter");
    bench.press("up");
    bench.press("down");
    bench.press("enter");
    assert_eq!(handlers(&mut bench), [9]);
    bench.press("enter");
    bench.click(10);
    assert!(handlers(&mut bench).is_empty());
    bench.click(16);
    assert_eq!(handlers(&mut bench), [9]);
}

#[test]
fn tabs_change_and_close() {
    let mut page = window();
    page.element(2, 1, 0, "gui-tabs")
        .attr(2, "value", Some("a"))
        .listen_with(2, 7, "change", TEXT, 0)
        .listen_with(2, 8, "close", TEXT, 0);
    for (id, value) in [(10, "a"), (12, "b"), (14, "c")] {
        page.element(id, 2, 0, "gui-tab")
            .attr(id, "value", Some(value))
            .attr(id, "closable", Some("true"))
            .text(id + 1, id, 0, "A tab");
    }
    let mut bench = Bench::new(&page, echo(&[(7, 2, "value")]));
    bench.click(12);
    bench.press("right");
    bench.press("right");
    bench.press("home");
    assert_eq!(bench.said(), said(7, &["b", "c", "a"]));
    bench.press("delete");
    // The cross is at the end of its tab.
    let tab = bench.place(14).unwrap();
    bench.click_at(point(tab.right() - px(20.), tab.center().y));
    assert_eq!(bench.said(), said(8, &["a", "c"]));
}

fn dialog() -> Commands {
    let mut out = Commands::new();
    out.element(20, 1, 0, "gui-dialog")
        .attr(20, "label", Some("Sure?"))
        .listen_with(20, 9, "close", TEXT, 0)
        .element(21, 20, 0, "gui-button")
        .listen(21, 10, "click")
        .text(22, 21, 0, "Yes")
        .element(23, 20, 0, "gui-button")
        .listen(23, 11, "click")
        .text(24, 23, 0, "No");
    out
}

#[test]
fn a_dialog_keeps_the_keyboard_and_gives_it_back() {
    let mut page = window();
    page.element(2, 1, 0, "gui-button")
        .listen(2, 7, "click")
        .text(3, 2, 0, "Delete")
        .element(4, 1, 0, "gui-shortcut")
        .attr(4, "keymap-down", Some("pa-----2:F2"))
        .listen_with(4, 8, "keydown", 4, 16);
    let mut bench = Bench::new(&page, |_, handler, _| match handler {
        7 => dialog(),
        9 => {
            let mut out = Commands::new();
            out.remove(20);
            out
        }
        _ => Commands::new(),
    });
    bench.press("f2");
    assert_eq!(bench.heard.borrow_mut().drain(..).count(), 1);
    bench.press("tab");
    bench.press("enter");
    assert_eq!(bench.focused(), Some(21));
    let mut stops = Vec::new();
    for _ in 0..3 {
        bench.press("tab");
        stops.push(bench.focused());
    }
    assert_eq!(stops, [Some(23), Some(21), Some(23)]);
    bench.said();
    // What is under it hears neither keys nor clicks.
    bench.press("f2");
    let place = bench.place(2).unwrap();
    bench.down(place.center(), 1);
    bench.up(place.center());
    assert_eq!(bench.said(), said(9, &[""]), "a press outside closes it");
    assert_eq!(bench.place(20), None);
    assert_eq!(bench.focused(), Some(2));
    bench.press("enter");
    bench.press("escape");
    assert_eq!(bench.place(20), None);
}

#[test]
fn a_popover_floats_beside_its_anchor_and_asks_to_close() {
    let mut page = window();
    page.element(2, 1, 0, "gui-popover")
        .attr(2, "label", Some("More"))
        .listen_with(2, 8, "close", TEXT, 0)
        .element(3, 2, 0, "gui-button")
        .listen(3, 7, "click")
        .text(4, 3, 0, "More")
        .element(5, 2, 0, "gui-text")
        .text(6, 5, 0, "Details");
    let mut bench = Bench::new(&page, |_, handler, _| {
        let mut out = Commands::new();
        out.attr(2, "show", (handler == 7).then_some("open"));
        out
    });
    assert_eq!(bench.place(5), None);
    bench.click(3);
    let (button, details) = (bench.place(3).unwrap(), bench.place(5).unwrap());
    assert!(details.top() > button.bottom());
    bench.click(5);
    assert!(bench.place(5).is_some());
    bench.said();
    bench.click_at(point(px(700.), px(500.)));
    assert_eq!(bench.said(), said(8, &[""]));
    assert_eq!(bench.place(5), None);
    // The focus is on the button, not in the panel.
    bench.click(3);
    bench.said();
    bench.press("escape");
    assert_eq!(bench.said(), said(8, &[""]));
    assert_eq!(bench.place(5), None);
}

#[test]
fn a_split_moves_by_drag_and_by_key_and_folds() {
    let mut page = window();
    page.element(2, 1, 0, "gui-split")
        .attr(2, "width", Some("fill"))
        .attr(2, "height", Some("200"))
        .attr(2, "size", Some("200"))
        .attr(2, "min", Some("100"))
        .attr(2, "max", Some("400"))
        .attr(2, "collapsible", Some("true"))
        .listen_with(2, 7, "resize", TEXT, 0)
        .element(3, 2, 0, "gui-column")
        .element(4, 2, 0, "gui-column");
    let mut bench = Bench::new(&page, |_, _, payload| {
        let word = std::str::from_utf8(payload).unwrap();
        let (size, state) = word.split_once(' ').unwrap();
        let mut out = Commands::new();
        out.attr(2, "size", Some(size));
        out.attr(2, "collapsed", (state == "folded").then_some("true"));
        out
    });
    assert_eq!(bench.place(3).unwrap().size.width, px(200.));
    let place = bench.place(2).unwrap();
    let at = |x: f32| point(place.left() + px(x), place.center().y);
    bench.drag(at(204.), at(304.));
    assert_eq!(bench.said().last().unwrap().1, "300 open");
    assert_eq!(bench.place(3).unwrap().size.width, px(300.));
    bench.press("left");
    bench.press("end");
    bench.press("enter");
    bench.press("enter");
    let words = ["284 open", "400 open", "400 folded", "400 open"];
    assert_eq!(bench.said(), said(7, &words));
    bench.drag(at(404.), at(20.));
    assert_eq!(bench.said().last().unwrap().1, "208 folded");
    assert_eq!(bench.place(3), None);
}

#[test]
fn tab_brings_a_control_into_view() {
    let mut page = window();
    page.element(2, 1, 0, "gui-scroll")
        .attr(2, "height", Some("100"));
    for at in 0..20 {
        let id = 10 + 2 * at;
        page.element(id, 2, 0, "gui-button")
            .listen(id, 7, "click")
            .text(id + 1, id, 0, "A button");
    }
    let mut bench = Bench::new(&page, |_, _, _| Commands::new());
    let view = bench.place(2).unwrap();
    bench.press("tab");
    assert_eq!(bench.focused(), Some(2), "a view that scrolls has the keys");
    for _ in 0..15 {
        bench.press("tab");
    }
    assert_eq!(bench.focused(), Some(38));
    let button = bench.place(38).unwrap();
    assert!(button.top() >= view.top() && button.bottom() <= view.bottom());

    let top = |bench: &mut Bench| bench.place(10).unwrap().top();
    bench.wheel(view.center(), -5000.);
    assert_eq!(top(&mut bench), view.top());
    bench.wheel(view.center(), 30.);
    assert_eq!(top(&mut bench), view.top() - px(30.));
    // The thumb is at the right edge.
    let thumb = point(view.right() - px(5.), view.top() + px(8.));
    bench.drag(thumb, thumb + point(px(0.), px(500.)));
    let last = bench.place(48).unwrap();
    assert!((last.bottom() - view.bottom()).abs() < px(1.));
}

#[test]
fn a_canvas_says_where_the_pointer_is_and_on_what() {
    let mut page = window();
    page.element(2, 1, 0, "gui-canvas")
        .attr(2, "width", Some("200"))
        .attr(2, "height", Some("100"))
        .listen_with(2, 7, "pointer", TEXT, 0)
        .listen_with(2, 8, "hover", TEXT, 0)
        .listen_with(2, 9, "wheel", TEXT, 0)
        .element(3, 2, 0, "gui-shape")
        .attr(3, "draw", Some("rect 10 10 50 50 0"))
        .attr(3, "key", Some("card"))
        .attr(3, "label", Some("A card"))
        .attr(3, "fill", Some("#336699"));
    let mut bench = Bench::new(&page, |_, _, _| Commands::new());
    let origin = bench.place(2).unwrap().origin;
    assert_eq!(
        bench.place(3).unwrap().origin,
        origin + point(px(10.), px(10.))
    );
    let at = |x: f32, y: f32| origin + point(px(x), px(y));
    bench.drag(at(20., 20.), at(120., 20.));
    bench.wheel(at(120., 30.), 40.);
    let heard = bench.said();
    let of = |handler| {
        heard
            .iter()
            .filter(|(at, _)| *at == handler)
            .map(|(_, word)| word.as_str())
            .collect::<Vec<_>>()
    };
    let drag = [
        "down 20 20 card",
        "move 70 20 card",
        "move 120 20 card",
        "up 120 20 card",
    ];
    assert_eq!(of(7), drag);
    assert_eq!(of(8).first(), Some(&"over 20 20 card"));
    assert_eq!(of(8).last(), Some(&"over 120 30"));
    assert_eq!(of(9), ["120 30 0 40"]);
}

#[test]
fn a_box_hears_the_pointer_come_and_go_and_its_size() {
    let mut page = window();
    page.element(2, 1, 0, "gui-row")
        .attr(2, "width", Some("100"))
        .attr(2, "height", Some("50"))
        .listen_with(2, 7, "inside", TEXT, 0)
        .listen_with(2, 8, "size", 7, 8);
    let mut bench = Bench::new(&page, |_, handler, _| {
        let mut out = Commands::new();
        if handler == 9 {
            out.attr(2, "width", Some("120"));
        }
        out
    });
    let sizes = |bench: &mut Bench| {
        let heard = std::mem::take(&mut *bench.heard.borrow_mut());
        heard
            .into_iter()
            .filter(|(_, handler, _)| *handler == 8)
            .map(|(_, _, bytes)| bytes)
            .collect::<Vec<_>>()
    };
    assert_eq!(sizes(&mut bench), [[100, 0, 0, 0, 50, 0, 0, 0]]);
    bench.tell(2, 9, &[]);
    assert_eq!(sizes(&mut bench), [[120, 0, 0, 0, 50, 0, 0, 0]]);
    let at = bench.middle(2);
    bench.click_at(at);
    bench.click_at(point(px(500.), px(500.)));
    assert_eq!(bench.said(), said(7, &["true", "false"]));
}

#[test]
fn a_choice_inside_a_popover_leaves_it_open() {
    let mut page = window();
    page.element(2, 1, 0, "gui-popover")
        .attr(2, "label", Some("More"))
        .attr(2, "show", Some("open"))
        .listen_with(2, 8, "close", TEXT, 0)
        .element(3, 2, 0, "gui-button")
        .text(4, 3, 0, "More")
        .element(5, 2, 0, "gui-select")
        .attr(5, "value", Some("a"))
        .listen_with(5, 7, "change", TEXT, 0);
    for (id, value) in [(10, "a"), (12, "b"), (14, "c"), (16, "d")] {
        page.element(id, 5, 0, "gui-option")
            .attr(id, "value", Some(value))
            .text(id + 1, id, 0, value);
    }
    let mut bench = Bench::new(&page, echo(&[(7, 5, "value")]));
    bench.click(5);
    bench.click(16);
    assert_eq!(bench.said(), said(7, &["d"]));
    assert_eq!(bench.place(16), None);
    // Where the choices were is outside of the popover again.
    bench.click(5);
    let last = bench.middle(16);
    bench.press("escape");
    bench.said();
    bench.click_at(last);
    assert_eq!(bench.said(), said(8, &[""]));
}

#[test]
fn tab_closes_the_choices_in_either_direction() {
    let mut page = window();
    page.element(8, 1, 0, "gui-button").text(9, 8, 0, "Before");
    page.extend(&{
        let mut select = Commands::new();
        select
            .element(2, 1, 0, "gui-select")
            .attr(2, "value", Some("a"))
            .listen_with(2, 7, "change", TEXT, 0)
            .element(10, 2, 0, "gui-option")
            .attr(10, "value", Some("a"))
            .text(11, 10, 0, "Apple");
        select
    });
    page.element(4, 1, 0, "gui-button").text(5, 4, 0, "After");
    let mut bench = Bench::new(&page, |_, _, _| Commands::new());
    for (key, next) in [("tab", 4), ("shift-tab", 8)] {
        bench.click(2);
        assert!(bench.place(10).is_some());
        bench.press(key);
        assert_eq!((bench.place(10), bench.focused()), (None, Some(next)));
    }
}

#[test]
fn a_slider_that_went_is_let_go() {
    let mut page = window();
    page.element(2, 1, 0, "gui-slider")
        .attr(2, "value", Some("1"))
        .attr(2, "min", Some("0"))
        .attr(2, "max", Some("2"))
        .attr(2, "step", Some("1"))
        .attr(2, "width", Some("200"))
        .listen_with(2, 7, "change", TEXT, 0)
        .element(3, 1, 0, "gui-button")
        .listen(3, 9, "click");
    let mut bench = Bench::new(&page, |_, handler, _| {
        let mut out = Commands::new();
        if handler == 9 {
            out.remove(2);
        }
        out
    });
    let at = bench.middle(2);
    // The last frame still has it.
    bench.press_after(3, 9, at, 1);
    assert_eq!(bench.said(), said(9, &[""]));
}
