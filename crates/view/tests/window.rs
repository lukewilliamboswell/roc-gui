//! What the window itself does: it fills with its content's background, and
//! takes keys whether or not a control has focus.

mod common;

use common::Bench;
use roc_gui_wire::build::Commands;
use roc_gui_wire::event::kind;

/// Buttons 10, 20 and 30, of which 20 is disabled, and a shortcut on 40 for
/// `keymap`.
fn page(keymap: &str) -> Commands {
    let mut out = Commands::new();
    out.element(1, 0, 0, "gui-window")
        .attr(1, "bg", Some("#ff0000"));
    for id in [10, 20, 30] {
        out.element(id, 1, 0, "gui-button")
            .text(id + 1, id, 0, "Press")
            .listen_with(id, id, "click", kind::CLICK, 0);
    }
    out.attr(20, "enabled", Some("false"));
    out.element(40, 1, 0, "gui-shortcut")
        .prop(40, 4, keymap)
        .listen_with(40, 40, "keydown", kind::KEY, 16);
    out
}

fn bench(command: bool, keymap: &str) -> Bench {
    Bench::with(command, &page(keymap), |_, _, _| Commands::new())
}

/// The handlers that heard something.
fn heard(bench: &Bench) -> Vec<u32> {
    bench.heard.borrow().iter().map(|(_, id, _)| *id).collect()
}

#[test]
fn the_background_fills_the_window() {
    let mut bench = bench(false, "pa-----1:x");
    let image = bench.cx.capture_screenshot(bench.window.into()).unwrap();
    // Pixels are blue, green, red and alpha.
    let corner = image.pixels().last().unwrap();
    assert_eq!((corner[0], corner[1], corner[2]), (0, 0, 255));
}

#[test]
fn a_shortcut_works_before_anything_has_focus() {
    let mut bench = bench(false, "pa-----1:x");
    assert_eq!(bench.focused(), None);
    bench.press("x");
    assert_eq!(heard(&bench), [40]);
}

#[test]
fn a_shortcut_works_after_the_focused_control_is_gone() {
    let mut bench = Bench::new(&page("pa-----1:x"), |_, handler, _| {
        let mut out = Commands::new();
        if handler == 30 {
            out.remove(30);
        }
        out
    });
    bench.press("shift-tab");
    assert_eq!(bench.focused(), Some(30));
    bench.press("enter");
    assert_eq!(bench.focused(), None);
    bench.press("x");
    assert_eq!(heard(&bench), [30, 40]);
}

/// Two controls take the focus and are disabled before a frame shows either.
#[test]
fn a_shortcut_works_after_the_focused_control_is_disabled() {
    let mut bench = Bench::new(&page("pa-----1:x"), |_, handler, _| {
        let mut out = Commands::new();
        if handler < 40 {
            out.attr(handler, "enabled", Some("false"));
        }
        out
    });
    bench
        .window
        .update(&mut bench.cx, |view, window, cx| {
            for id in [10, 30] {
                let key = view.session().borrow().tree().key(id).unwrap();
                view.focus_key(key, window, cx);
                let said = view.session().borrow_mut().event(id, id, &[0]);
                view.settle(said, window, cx);
            }
        })
        .unwrap();
    bench.draw();
    assert_eq!(bench.focused(), None);
    bench.press("x");
    assert_eq!(heard(&bench), [10, 30, 40]);
}

#[test]
fn tab_moves_through_the_enabled_controls_and_around() {
    let mut bench = bench(false, "pa-----1:x");
    let mut visited = Vec::new();
    for keys in ["tab", "tab", "tab", "shift-tab", "shift-tab"] {
        bench.press(keys);
        visited.push(bench.focused().unwrap());
    }
    assert_eq!(visited, [10, 30, 10, 30, 10]);
}

#[test]
fn the_host_says_which_key_is_primary() {
    let primary = "pa----P1:s";
    for (command, right, wrong) in [(false, "ctrl-s", "cmd-s"), (true, "cmd-s", "ctrl-s")] {
        let mut bench = bench(command, primary);
        bench.press(wrong);
        assert!(heard(&bench).is_empty(), "{wrong} is not primary");
        bench.press(right);
        assert_eq!(heard(&bench), [40], "{right} is primary");
    }
}

/// A wide blue picture that covers the window, though it only says to grow.
#[test]
fn a_picture_that_grows_fills_its_room() {
    const BLUE: &str = "PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHdpZHRoPSI0MCIgaGVpZ2h0PSIxMCI+PHJlY3Qgd2lkdGg9IjQwIiBoZWlnaHQ9IjEwIiBmaWxsPSIjMDAwMGZmIi8+PC9zdmc+";
    let mut out = Commands::new();
    out.element(1, 0, 0, "gui-window")
        .attr(1, "bg", Some("#ff0000"))
        .element(2, 1, 0, "gui-image")
        .attr(2, "label", Some("Blue"))
        .attr(2, "source", Some(BLUE))
        .attr(2, "fit", Some("cover"))
        .attr(2, "grow", Some("true"));
    let mut bench = Bench::new(&out, |_, _, _| Commands::new());
    bench.draw();
    let image = bench.cx.capture_screenshot(bench.window.into()).unwrap();
    let corner = image.pixels().last().unwrap();
    assert_eq!((corner[0], corner[1], corner[2]), (255, 0, 0));
}
