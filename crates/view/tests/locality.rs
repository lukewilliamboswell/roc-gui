//! A change draws what it touches and leaves the rest as it was.

mod common;

use common::Bench;
use roc_gui_wire::build::Commands;

const PANES: u32 = 8;
const LINES: u32 = 100;

/// A window with panes side by side, each holding many lines of text. The
/// text of line `l` in pane `p` is node `1000 * p + 2 * l + 1`.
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
    let before = bench.drawn();
    assert!(before.elements >= u64::from(2 + PANES * (1 + LINES)));

    bench.tell(1, 1, &[]);
    let after = bench.drawn();
    assert_eq!(after.views - before.views, 4, "one pane and what holds it");
    assert_eq!(after.elements - before.elements, u64::from(3 + LINES));

    // Drawing again with no news draws nothing but the root.
    bench.draw();
    let idle = bench.drawn();
    assert_eq!(
        (idle.views - after.views, idle.elements - after.elements),
        (1, 0)
    );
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
