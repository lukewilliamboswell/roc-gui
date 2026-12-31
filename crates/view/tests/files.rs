//! Files that a person drops on the window or pastes into it.

mod common;

use common::Bench;
use gpui::{AppContext, ExternalPaths, FileDropEvent, Pixels, PlatformInput, Point};
use roc_gui_wire::build::{Commands, HoleSpec, HoleValue, TemplateNode, TemplateSpec};
use roc_gui_wire::event::kind;
use std::path::PathBuf;

/// A zone above a button, and a listener for pasted files.
fn page() -> Commands {
    let mut out = Commands::new();
    out.element(1, 0, 0, "gui-window")
        .element(2, 1, 0, "gui-drop-zone")
        .attr(2, "label", Some("Pictures"))
        .attr(2, "filters", Some("image"))
        .attr(2, "height", Some("100"))
        .listen_with(2, 7, "drop", kind::FILES, 0)
        .element(3, 1, 0, "gui-button")
        .text(4, 3, 0, "Press")
        .listen_with(3, 8, "click", kind::CLICK, 0)
        .element(5, 1, 0, "gui-paste-files")
        .attr(5, "folders", Some("true"))
        .listen_with(5, 9, "paste", kind::FILES, 0);
    out
}

fn drop_at(bench: &mut Bench, position: Point<Pixels>) {
    let events = [
        FileDropEvent::Entered {
            position,
            paths: ExternalPaths(vec![PathBuf::from("a.png")].into()),
        },
        FileDropEvent::Pending { position },
        FileDropEvent::Submit { position },
    ];
    for event in events {
        bench
            .cx
            .update_window(bench.window.into(), |_, window, cx| {
                window.dispatch_event(PlatformInput::FileDrop(event), cx);
            })
            .unwrap();
        bench.draw();
    }
}

fn paste(bench: &mut Bench, paths: &[&str]) -> bool {
    let paths = paths.iter().map(PathBuf::from).collect();
    let taken = bench
        .window
        .update(&mut bench.cx, |view, window, cx| {
            view.paste(paths, window, cx)
        })
        .unwrap();
    bench.draw();
    taken
}

#[test]
fn files_reach_the_zone_under_the_pointer_and_no_other_element() {
    let mut bench = Bench::with_files(&page(), |_, _, _| Commands::new());
    let (zone, button) = (bench.middle(2), bench.middle(3));
    drop_at(&mut bench, button);
    assert!(bench.heard.borrow().is_empty());
    drop_at(&mut bench, zone);
    let record = b"[\"a.png\"] \"image\" false".to_vec();
    assert_eq!(*bench.heard.borrow(), [(2, 7, record)]);
}

#[test]
fn pasted_files_reach_their_listener() {
    let mut bench = Bench::with_files(&page(), |_, _, _| Commands::new());
    assert!(!paste(&mut bench, &[]));
    assert!(paste(&mut bench, &["a", "b"]));
    let record = b"[\"a\", \"b\"] \"\" true".to_vec();
    assert_eq!(*bench.heard.borrow(), [(5, 9, record)]);
}

#[test]
fn files_for_a_listener_that_went_are_let_go() {
    let mut bench = Bench::with_files(&page(), |_, _, _| {
        let mut out = Commands::new();
        out.remove(5);
        out
    });
    // The program removes the listener while the host still opens the files.
    let paths = vec![PathBuf::from("a")];
    bench
        .window
        .update(&mut bench.cx, |view, window, cx| {
            assert!(view.paste(paths, window, cx));
            let result = view.session().borrow_mut().event(3, 8, &[]);
            view.settle(result, window, cx);
        })
        .unwrap();
    bench.draw();
    assert_eq!(bench.heard.borrow().len(), 1);
    assert!(!paste(&mut bench, &["a"]));
}

#[test]
fn an_application_without_the_grant_has_no_drop_zone() {
    let mut start = Commands::new();
    start
        .element(1, 0, 0, "gui-window")
        .element(2, 1, 0, "gui-button")
        .text(3, 2, 0, "Press")
        .listen_with(2, 7, "click", kind::CLICK, 0);
    let mut bench = Bench::new(&start, |_, _, _| {
        let mut out = Commands::new();
        out.element(9, 1, 0, "gui-drop-zone");
        out
    });
    let at = bench.middle(2);
    let said = bench.stopped(|bench| bench.click_at(at));
    assert_eq!(
        said,
        ["the application shows a `Ui.drop_zone`, which needs `Grants.files`"]
    );
}

#[test]
fn files_reach_a_zone_in_a_row_of_a_template() {
    let zone = TemplateNode::Element {
        tag: "gui-drop-zone".into(),
        attrs: vec![
            ("label".into(), "Row".into()),
            ("height".into(), "100".into()),
            ("width".into(), "fill".into()),
        ],
        children: Vec::new(),
    };
    let template = TemplateSpec {
        root: TemplateNode::Element {
            tag: "gui-row".into(),
            attrs: Vec::new(),
            children: vec![zone],
        },
        holes: vec![(
            HoleSpec::Event {
                handler: 7,
                name: "drop".into(),
                kind: kind::FILES as u8,
                policies: 0,
            },
            vec![0],
        )],
    };
    let mut page = Commands::new();
    page.element(1, 0, 0, "gui-window")
        .template(1, &template.encode())
        .instantiate(2, 1, 0, 1, &[HoleValue::Event]);
    let mut bench = Bench::with_files(&page, |_, _, _| Commands::new());
    let at = bench.middle(2);
    drop_at(&mut bench, at);
    let heard = bench.heard.borrow().clone();
    assert_eq!(heard.len(), 1);
    assert_eq!(heard[0].0, 2);
}
