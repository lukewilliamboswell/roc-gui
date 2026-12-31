//! What the view can't show stops the application with a sentence. The window
//! stays, and takes no more from the program.

mod common;

use common::Bench;
use gpui::{point, px};
use roc_gui_wire::build::Commands;
use roc_gui_wire::event::kind;

fn page() -> Commands {
    let mut out = Commands::new();
    out.element(1, 0, 0, "gui-window")
        .element(2, 1, 0, "gui-button")
        .text(3, 2, 0, "Press")
        .listen_with(2, 7, "click", kind::CLICK, 0)
        .element(4, 1, 0, "gui-text-field")
        .attr(4, "label", Some("Name"))
        .listen_with(4, 8, "input", kind::TEXT, 0)
        .element(5, 1, 0, "gui-list")
        .attr(5, "label", Some("Rows"));
    out
}

/// Press the button, whose answer is `change`.
fn refuse(change: fn(&mut Commands)) -> String {
    let mut bench = Bench::new(&page(), move |_, _, _| {
        let mut out = Commands::new();
        change(&mut out);
        out
    });
    let at = bench.middle(2);
    let said = bench.stopped(|bench| {
        bench.click_at(at);
        // The window is still there, and still hears the person.
        bench.press("tab");
        bench.press("enter");
        bench.press("a");
        bench.click_at(point(px(20.), px(60.)));
    });
    assert_eq!(bench.heard.borrow().len(), 1, "the program heard more");
    said.first().expect("a fault").clone()
}

#[test]
fn an_unknown_part_of_the_vocabulary_is_named() {
    let element = |out: &mut Commands| {
        out.element(9, 1, 0, "gui-knob");
    };
    assert_eq!(refuse(element), "unknown element \"gui-knob\"");
    let attribute = |out: &mut Commands| {
        out.attr(2, "colour", Some("#ffffff"));
    };
    assert_eq!(refuse(attribute), "gui-button has no attribute \"colour\"");
    let event = |out: &mut Commands| {
        out.listen_with(2, 9, "twirl", kind::TEXT, 0);
    };
    assert_eq!(refuse(event), "gui-button has no event \"twirl\"");
}

#[test]
fn a_value_that_means_nothing_is_named() {
    let flag = |out: &mut Commands| {
        out.attr(2, "enabled", Some("perhaps"));
    };
    assert_eq!(refuse(flag), "gui-button: enabled can't be \"perhaps\"");
    let step = |out: &mut Commands| {
        out.element(9, 1, 0, "gui-slider")
            .attr(9, "value", Some("1"))
            .attr(9, "min", Some("0"))
            .attr(9, "max", Some("9"))
            .attr(9, "step", Some("0"));
    };
    assert_eq!(refuse(step), "gui-slider: step must be above 0");
}

#[test]
fn an_element_in_the_wrong_place_is_named() {
    let tab = |out: &mut Commands| {
        out.element(9, 1, 0, "gui-tab");
    };
    assert!(refuse(tab).starts_with("gui-tab belongs in "));
    let panes = |out: &mut Commands| {
        out.element(9, 1, 0, "gui-split")
            .attr(9, "size", Some("50"))
            .element(10, 9, 0, "gui-row");
    };
    assert_eq!(refuse(panes), "gui-split holds 1 elements, not 2");
    let page = |out: &mut Commands| {
        out.attr(5, "start", Some("4"))
            .attr(5, "count", Some("4"))
            .element(9, 5, 0, "gui-row");
    };
    assert_eq!(
        refuse(page),
        "gui-list: 1 rows from 4 are more than its count of 4"
    );
}
