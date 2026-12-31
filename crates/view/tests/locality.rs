//! A change draws what it touches and leaves the rest as it was.

mod common;

use common::Bench;
use roc_gui_wire::build::Commands;

const PANES: u32 = 8;
const LINES: u32 = 100;

/// A window with panes side by side, each holding many lines of text and a
/// button. The text of line `l` in pane `p` is node `1000 * p + 2 * l + 1`,
/// and the button is `1000 * p + 1`.
fn panes() -> Commands {
    let mut out = Commands::new();
    out.element(1, 0, 0, "gui-window")
        .attr(1, "title", Some("Panes"));
    out.element(2, 1, 0, "gui-row")
        .attr(2, "grow", Some("true"));
    for pane in 1..=PANES {
        let id = 1000 * pane;
        out.element(id, 2, 0, "gui-column")
            .attr(id, "grow", Some("true"));
        out.element(id + 1, id, 0, "gui-button")
            .listen(id + 1, 9, "click");
        for line in 1..=LINES {
            let text = id + 2 * line;
            out.element(text, id, 0, "gui-text");
            out.text(text + 1, text, 0, "a line");
        }
    }
    out
}

#[test]
fn a_change_in_one_pane_draws_one_pane() {
    let mut bench = Bench::new(&panes(), |_, _, _| {
        let mut out = Commands::new();
        out.set_text(1003, "a changed line");
        out
    });
    assert_eq!(bench.drawn().1, (2 + PANES * (2 + LINES)) as usize);

    bench.tell(1, 1, &[]);
    let one_pane = (4, (4 + LINES) as usize);
    assert_eq!(bench.drawn(), one_pane, "one pane and what holds it");

    // Drawing again with no news draws nothing but the root.
    bench.draw();
    assert_eq!(bench.drawn(), (1, 0));
}

#[test]
fn a_part_that_comes_to_fit_its_content_is_drawn_by_its_container() {
    let mut bench = Bench::new(&panes(), |_, handler, _| {
        let mut out = Commands::new();
        match handler {
            1 => out.attr(1000, "grow", None),
            _ => out.set_text(1003, "a much longer line than the others"),
        };
        out
    });
    let width = |bench: &mut Bench| {
        bench
            .window
            .update(&mut bench.cx, |view, _, _| {
                let session = view.session().borrow();
                let key = session.tree().key(1000).unwrap();
                view.place(key).unwrap().bounds.size.width
            })
            .unwrap()
    };
    let shared = width(&mut bench);
    bench.tell(1, 1, &[]);
    let fitted = width(&mut bench);
    assert!(fitted < shared);
    bench.tell(1, 2, &[]);
    assert!(width(&mut bench) > fitted);
}

#[test]
fn a_press_on_the_control_with_the_focus_draws_its_part() {
    let mut bench = Bench::new(&panes(), |_, _, _| Commands::new());
    let at = bench.middle(1001);
    bench.click_at(at);
    assert_eq!(bench.focused(), Some(1001));
    bench.drawn();
    bench.click_at(at);
    assert_eq!(bench.drawn(), (4, (4 + LINES) as usize));
    assert_eq!(bench.said().len(), 2);
}
