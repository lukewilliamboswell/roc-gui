//! A change to one node costs the same in a small tree and in a large one.
//! Work is counted, never timed.

mod support;

use roc_gui_wire::build::{Commands, HoleSpec, HoleValue, TemplateNode, TemplateSpec};
use roc_gui_wire::tree::Tree;
use support::{Counting, allocated};

#[global_allocator]
static ALLOCATOR: Counting = Counting;

const SIZES: [u32; 3] = [100, 1_000, 10_000];
/// The list whose children are the rows.
const LIST: u32 = 1;
const FIRST: u32 = 10;

/// A list of rows from a template, with a document key listener beside every
/// tenth.
fn page(rows: u32) -> Tree {
    let template = TemplateSpec {
        root: TemplateNode::Element {
            tag: "gui-row".into(),
            attrs: vec![("gap".into(), "8".into())],
            children: vec![TemplateNode::Text(String::new())],
        },
        holes: vec![
            (HoleSpec::Text, vec![0]),
            (HoleSpec::Attr("label".into()), vec![]),
        ],
    };
    let mut commands = Commands::new();
    commands
        .element(LIST, 0, 0, "gui-column")
        .template(1, &template.encode());
    for at in 0..rows {
        let holes = [
            HoleValue::Text(format!("row {at}")),
            HoleValue::Attr(Some("row".into())),
        ];
        commands.instantiate(FIRST + at, LIST, 0, 1, &holes);
        if at % 10 == 0 {
            let id = 1_000_000 + at;
            commands
                .element(id, 0, 0, "gui-shortcut")
                .listen_with(id, at, "keydown", 4, 16);
        }
    }
    let mut tree = Tree::new();
    commands.apply(&mut tree).unwrap();
    tree.take_changes();
    tree
}

/// What one batch did: the nodes it changed, moved and removed, the child
/// lists it changed, and its lookups of a child's place.
#[derive(Debug, PartialEq, Eq)]
struct Work {
    changed: usize,
    moved: usize,
    removed: usize,
    lists: usize,
    scans: u64,
}

fn measure(tree: &mut Tree, commands: &Commands) -> (Work, u64) {
    let scans = tree.scans();
    let (result, _, bytes) = allocated(|| commands.apply(tree));
    result.unwrap();
    let changes = tree.take_changes();
    let work = Work {
        changed: changes.changed.len(),
        moved: changes.moved.len(),
        removed: changes.removed.len(),
        lists: changes.structure.len(),
        scans: tree.scans() - scans,
    };
    (work, bytes)
}

#[test]
fn a_change_of_one_node_costs_the_same_at_every_size() {
    let work = |changed, moved, removed, lists, scans| Work {
        changed,
        moved,
        removed,
        lists,
        scans,
    };
    type Change = for<'a> fn(&'a mut Commands, u32) -> &'a mut Commands;
    // Each change is aimed at the middle or an end of `rows` rows.
    let cases: [(&str, Change, Work); 11] = [
        (
            "hole text",
            |out, rows| out.hole_text(FIRST + rows / 2, 0, "new"),
            work(1, 0, 0, 0, 0),
        ),
        (
            "the text that it is",
            |out, rows| out.hole_text(FIRST + rows / 2, 0, "new"),
            work(0, 0, 0, 0, 0),
        ),
        (
            "attribute",
            |out, rows| out.attr(FIRST + rows / 2, "gap", Some("9")),
            work(1, 0, 0, 0, 0),
        ),
        (
            "insert in the middle",
            |out, rows| out.element(2, 0, FIRST + rows / 2, "gui-row"),
            work(1, 0, 0, 1, 1),
        ),
        (
            "move from the end to the start",
            |out, rows| out.move_before(FIRST + rows - 1, FIRST),
            work(0, 1, 0, 1, 3),
        ),
        (
            "move to where it is",
            |out, rows| out.move_before(FIRST + rows - 1, FIRST),
            work(0, 0, 0, 0, 1),
        ),
        (
            "remove from the middle",
            |out, _| out.remove(2),
            work(0, 0, 1, 1, 1),
        ),
        (
            "listen for a document key",
            |out, rows| out.listen_with(FIRST + rows / 2, 1, "keydown", 4, 16),
            work(1, 0, 0, 0, 0),
        ),
        (
            "stop listening",
            |out, rows| out.unlisten(FIRST + rows / 2, "keydown"),
            work(1, 0, 0, 0, 0),
        ),
        (
            "listen for a click among document keys",
            |out, rows| out.listen_with(FIRST + rows / 2, 1, "click", 10, 0),
            work(1, 0, 0, 0, 0),
        ),
        (
            "remove one of the document key listeners",
            |out, rows| out.remove(1_000_000 + rows / 2 / 10 * 10),
            work(0, 0, 1, 1, 1),
        ),
    ];
    let mut trees = SIZES.map(page);
    for (name, change, expected) in &cases {
        for (tree, rows) in trees.iter_mut().zip(SIZES) {
            let mut commands = Commands::new();
            change(&mut commands, rows);
            let (work, bytes) = measure(tree, &commands);
            assert_eq!(&work, expected, "{name} among {rows} rows");
            // A search tree may split a few of its nodes, and no more. The
            // list of children doubles when it is full, which is rare.
            let limit = if work.lists > 0 && work.removed == 0 && work.changed > 0 {
                24 * u64::from(rows) + 16_384
            } else {
                16_384
            };
            assert!(
                bytes < limit,
                "{name} among {rows} rows takes {bytes} bytes"
            );
        }
    }
    for tree in &trees {
        tree.check_invariants().unwrap();
    }
}

/// Building and clearing cost in proportion to the rows.
#[test]
fn many_rows_cost_what_each_of_them_costs() {
    for rows in SIZES {
        let (tree, _, bytes) = allocated(|| page(rows));
        let nodes = tree.len() as u64;
        assert_eq!(nodes, u64::from(2 + 2 * rows + rows.div_ceil(10)));
        assert!(bytes / nodes < 3_000, "{} bytes a node", bytes / nodes);
        // A place is looked up only before a sibling, and all went last.
        assert_eq!(tree.scans(), 0);
        let mut tree = tree;
        let (work, bytes) = measure(&mut tree, Commands::new().clear(LIST));
        assert_eq!((work.removed, work.scans), (2 * rows as usize, 0));
        assert!(bytes / nodes < 200, "{} bytes a node", bytes / nodes);
    }
}
