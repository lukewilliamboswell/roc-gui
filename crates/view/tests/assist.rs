//! A mirror of the tree for assistive technology learns what changed and no
//! more, and what it asks for goes the way of the person's own input.

mod common;

use common::{Bench, TEXT, echo};
use roc_gui_view::assist::{Ask, News};
use roc_gui_wire::build::Commands;
use roc_gui_wire::tree::Key;

fn window() -> Commands {
    let mut out = Commands::new();
    out.element(1, 0, 0, "gui-window");
    out
}

fn follow(bench: &mut Bench) {
    bench
        .window
        .update(&mut bench.cx, |view, _, cx| view.follow(|_, _, _| {}, cx))
        .unwrap();
    bench.draw();
    news(bench);
}

fn news(bench: &mut Bench) -> News {
    bench.draw();
    bench
        .window
        .update(&mut bench.cx, |view, window, _| view.news(window))
        .unwrap()
}

fn key(bench: &mut Bench, node: u32) -> Key {
    bench
        .window
        .update(&mut bench.cx, |view, _, _| {
            view.session().borrow().tree().key(node).unwrap()
        })
        .unwrap()
}

fn ask(bench: &mut Bench, node: u32, ask: Ask) {
    let key = key(bench, node);
    bench
        .window
        .update(&mut bench.cx, |view, window, cx| {
            view.ask(key, ask, window, cx)
        })
        .unwrap();
    bench.draw();
}

/// The wire ids of what is in sight inside a node.
fn inside(bench: &mut Bench, node: u32) -> Vec<u32> {
    let key = key(bench, node);
    bench
        .window
        .update(&mut bench.cx, |view, window, _| {
            let inside = view.in_sight(key, window);
            let session = view.session().borrow();
            inside
                .iter()
                .map(|&key| session.tree().id(key).unwrap())
                .collect()
        })
        .unwrap()
}

fn said(words: &[(u32, &str)]) -> Vec<(u32, String)> {
    let owned = |&(handler, word): &(u32, &str)| (handler, word.to_owned());
    words.iter().map(owned).collect()
}

#[test]
fn asking_is_the_same_as_doing() {
    let mut page = window();
    page.element(2, 1, 0, "gui-button")
        .listen(2, 1, "click")
        .text(3, 2, 0, "Save")
        .element(4, 1, 0, "gui-checkbox")
        .attr(4, "checked", Some("false"))
        .listen_with(4, 2, "change", TEXT, 0)
        .element(5, 1, 0, "gui-slider")
        .attr(5, "value", Some("10"))
        .attr(5, "step", Some("5"))
        .listen_with(5, 3, "change", TEXT, 0)
        .element(6, 1, 0, "gui-text-field")
        .attr(6, "value", Some("old"))
        .listen_with(6, 4, "input", TEXT, roc_gui_wire::event::policy::EDITED)
        .element(7, 1, 0, "gui-button")
        .attr(7, "enabled", Some("false"))
        .listen(7, 5, "click")
        .element(8, 1, 0, "gui-tabs")
        .attr(8, "value", Some("a"))
        .listen_with(8, 6, "change", TEXT, 0)
        .listen_with(8, 7, "close", TEXT, 0);
    for (id, value) in [(9, "a"), (10, "b")] {
        page.element(id, 8, 0, "gui-tab")
            .attr(id, "value", Some(value))
            .attr(id, "closable", Some("true"));
    }
    let mut bench = Bench::new(&page, echo(&[(2, 4, "checked"), (6, 8, "value")]));
    for (node, wants) in [
        (2, Ask::Click),
        (4, Ask::Click),
        (4, Ask::Click),
        (5, Ask::Set("33".into())),
        (5, Ask::Set("far".into())),
        (6, Ask::Set("new".into())),
        (7, Ask::Click),
        (9, Ask::Click),
        (10, Ask::Click),
        (10, Ask::Close),
    ] {
        ask(&mut bench, node, wants);
    }
    let words = [
        (1, "\0\0"),
        (2, "true"),
        (2, "false"),
        (3, "35"),
        (4, "new"),
        (6, "b"),
        (7, "b"),
    ];
    assert_eq!(bench.said(), said(&words));
    assert_eq!(bench.focused(), Some(8), "tabs have the focus of a tab");
    ask(&mut bench, 7, Ask::Focus);
    assert_eq!(bench.focused(), Some(8), "a disabled button takes none");
    ask(&mut bench, 2, Ask::Focus);
    assert_eq!(bench.focused(), Some(2));
}

#[test]
fn only_what_is_in_sight_is_told() {
    let mut page = window();
    page.element(2, 1, 0, "gui-menu")
        .attr(2, "caption", Some("File"));
    page.element(3, 2, 0, "gui-menu-item")
        .listen(3, 1, "click")
        .text(4, 3, 0, "Quit");
    page.element(5, 1, 0, "gui-popover")
        .element(6, 5, 0, "gui-text")
        .element(7, 5, 0, "gui-text");
    page.element(8, 1, 0, "gui-split")
        .attr(8, "size", Some("100"))
        .attr(8, "collapsed", Some("true"))
        .element(9, 8, 0, "gui-text")
        .element(10, 8, 0, "gui-text");
    page.element(11, 1, 0, "gui-list")
        .attr(11, "height", Some("100"))
        .attr(11, "gap", Some("0"));
    for row in 100..400 {
        page.element(row, 11, 0, "gui-row")
            .attr(row, "height", Some("20"));
    }
    let mut bench = Bench::new(&page, |_, _, _| {
        let mut out = Commands::new();
        out.attr(5, "show", Some("open"));
        out
    });
    follow(&mut bench);
    assert_eq!(inside(&mut bench, 2), [0; 0]);
    assert_eq!(inside(&mut bench, 5), [6]);
    assert_eq!(inside(&mut bench, 8), [10]);
    let rows = inside(&mut bench, 11).len();
    assert!((5..20).contains(&rows), "{rows} rows are told of");

    ask(&mut bench, 2, Ask::Click);
    let menu = key(&mut bench, 2);
    assert!(news(&mut bench).inside.contains(&menu));
    assert_eq!(inside(&mut bench, 2), [3]);
    ask(&mut bench, 3, Ask::Click);
    let popover = key(&mut bench, 5);
    let news = news(&mut bench);
    assert!(news.inside.contains(&menu) && news.inside.contains(&popover));
    assert_eq!(inside(&mut bench, 2), [0; 0]);
    assert_eq!(inside(&mut bench, 5), [6, 7]);
}

#[test]
fn news_follows_what_changed() {
    let mut page = window();
    page.element(2, 1, 0, "gui-row")
        .attr(2, "height", Some("40"))
        .attr(2, "width", Some("fill"));
    page.element(3, 2, 0, "gui-button")
        .listen(3, 1, "click")
        .text(4, 3, 0, "0");
    for id in 10..200 {
        page.element(id, 1, 0, "gui-text");
    }
    let mut bench = Bench::new(&page, |_, _, _| {
        let mut out = Commands::new();
        out.set_text(4, "1");
        out
    });
    follow(&mut bench);
    assert!(news(&mut bench).is_empty());
    ask(&mut bench, 3, Ask::Click);
    let (button, text) = (key(&mut bench, 3), key(&mut bench, 4));
    let news = news(&mut bench);
    assert_eq!(news.spoken.into_iter().collect::<Vec<_>>(), [button, text]);
    assert!(news.inside.is_empty() && news.placed.len() <= 1);
}

#[test]
fn an_edit_that_the_program_takes_as_it_is_is_news() {
    let mut page = window();
    page.element(2, 1, 0, "gui-text-field").listen_with(
        2,
        1,
        "input",
        TEXT,
        roc_gui_wire::event::policy::EDITED,
    );
    let mut bench = Bench::new(&page, |_, _, _| Commands::new());
    follow(&mut bench);
    ask(&mut bench, 2, Ask::Set("Ada".into()));
    let field = key(&mut bench, 2);
    assert!(news(&mut bench).spoken.contains(&field));
    let value = bench
        .window
        .update(&mut bench.cx, |view, _, _| {
            view.spoken(field).unwrap().value
        })
        .unwrap();
    assert_eq!(value.as_deref(), Some("Ada"));
}
