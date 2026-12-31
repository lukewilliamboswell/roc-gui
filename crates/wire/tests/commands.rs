//! Every command, checked against bytes that were written out by hand from
//! the protocol's tables.

use roc_gui_wire::batch::{self, Applied, Call, Edge, Effect, NAMES, OPCODES, RefOp, Stage};
use roc_gui_wire::build::{Commands, HoleSpec, HoleValue, TemplateNode, TemplateSpec};
use roc_gui_wire::event::{kind, policy};
use roc_gui_wire::tree::{Kind, Listener, MAX_DEPTH, ROOT, Tree};

/// A string: its length and its bytes.
fn text(words: &str) -> Vec<u8> {
    let mut out = (words.len() as u32).to_le_bytes().to_vec();
    out.extend_from_slice(words.as_bytes());
    out
}

fn batch(parts: &[&[u8]]) -> Vec<u8> {
    let mut out = vec![0];
    parts.iter().for_each(|part| out.extend_from_slice(part));
    out
}

fn apply(tree: &mut Tree, parts: &[&[u8]]) -> Applied {
    let applied = batch::apply(tree, &batch(parts)).unwrap();
    tree.check_invariants().unwrap();
    applied
}

/// The reason that a batch is refused for, after which the tree is as it was.
fn refused(tree: &mut Tree, parts: &[&[u8]]) -> String {
    let before = tree.canonical();
    let error = batch::apply(tree, &batch(parts)).expect_err("the batch is malformed");
    tree.check_invariants().unwrap();
    assert_eq!(tree.canonical(), before, "{error}");
    error
}

/// `gui-row` 1 holds the text 2 "a", the element 3 and the comment 4 "c".
fn small() -> Tree {
    let mut tree = Tree::new();
    apply(
        &mut tree,
        &[
            // ELEM node parent before, namespace HTML, no prefix, container 0.
            &[8, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            &text("gui-row"),
            &[0],
            // TEXTNODE node parent before text.
            &[10, 2, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0],
            &text("a"),
            &[8, 4, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            &text("gui-text"),
            &[0],
            // COMMENT, before node 4: the parent does not count then.
            &[26, 3, 0, 0, 0, 0, 0, 0, 0, 4, 0, 0, 0],
            &text("c"),
        ],
    );
    tree.take_changes();
    tree
}

fn ids(tree: &Tree, parent: u32) -> Vec<Option<u32>> {
    let node = tree.node(tree.key(parent).unwrap());
    node.children.iter().map(|&key| tree.id(key)).collect()
}

#[test]
fn nodes_are_made_changed_moved_and_removed() {
    let mut tree = small();
    assert_eq!(ids(&tree, 1), [Some(2), Some(3), Some(4)]);
    let kind = |id| tree.node(tree.key(id).unwrap()).kind.canonical();
    assert_eq!([1, 2, 3].map(kind), ["element:gui-row", "text", "comment"]);

    // SETTEXT, then ATTR without a namespace (as the engine writes it).
    apply(
        &mut tree,
        &[
            &[12, 2, 0, 0, 0],
            &text("b"),
            &[9, 4, 0, 0, 0, 3, 0, 0, 0, 0],
            &text("label"),
            &[1],
            &text(""),
        ],
    );
    let label = tree.key(4).unwrap();
    assert_eq!(tree.node(tree.key(2).unwrap()).text, "b");
    assert_eq!(tree.node(label).attr("label"), Some(""));

    // Tea names the HTML namespace instead, and means the same attribute.
    apply(
        &mut tree,
        &[&[9, 4, 0, 0, 0, 0, 0, 0, 0, 0], &text("label"), &[0]],
    );
    assert_eq!(tree.node(label).attr("label"), None);

    // MOVE 4 before 2, MOVE 2 to the end.
    apply(&mut tree, &[&[4, 4, 0, 0, 0, 2, 0, 0, 0]]);
    assert_eq!(ids(&tree, 1), [Some(4), Some(2), Some(3)]);
    apply(&mut tree, &[&[4, 2, 0, 0, 0, 0, 0, 0, 0]]);
    assert_eq!(ids(&tree, 1), [Some(4), Some(3), Some(2)]);

    // REMOVE 3, then its id is free for another node, with another key.
    let old = tree.key(3).unwrap();
    apply(
        &mut tree,
        &[
            &[5, 3, 0, 0, 0],
            &[10, 3, 0, 0, 0, 4, 0, 0, 0, 0, 0, 0, 0],
            &text("new"),
        ],
    );
    assert!(!tree.contains(old) && tree.key(3).unwrap() != old);
    assert_eq!(ids(&tree, 4), [Some(3)]);

    // CLEAR 1, of site 9.
    apply(&mut tree, &[&[6, 1, 0, 0, 0, 9, 0, 0, 0]]);
    assert!(ids(&tree, 1).is_empty() && tree.key(3).is_none());
    assert_eq!(tree.len(), 2);
}

#[test]
fn names_and_containers_that_mean_nothing_here_are_refused() {
    let mut tree = small();
    let element = |namespace: &[u8], prefix: &str, local: &str, container: u8| {
        [
            &[8, 9, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0][..],
            namespace,
            &text(prefix),
            &text(local),
            &[container],
        ]
        .concat()
    };
    apply(&mut tree, &[&element(&[0], "", "gui-row", 0)]);
    apply(&mut tree, &[&[5, 9, 0, 0, 0]]);
    let uri = [&[4][..], &text("urn:x")].concat();
    let empty = [&[4][..], &text("")].concat();
    for bad in [
        element(&[1], "", "g", 0),
        element(&[2], "", "mi", 0),
        element(&[3], "", "gui-row", 0),
        element(&uri, "", "gui-row", 0),
        element(&empty, "", "gui-row", 0),
        element(&[5], "", "gui-row", 0),
        element(&[0], "x", "gui-row", 0),
        element(&[0], "", "", 0),
        element(&[0], "", "template", 1),
        element(&[0], "", "gui-row", 2),
    ] {
        refused(&mut tree, &[&bad]);
    }
    let attribute = |namespace: &[u8], prefix: &str, local: &str| {
        [
            &[9, 4, 0, 0, 0][..],
            namespace,
            &text(prefix),
            &text(local),
            &[1],
            &text("v"),
        ]
        .concat()
    };
    for bad in [
        attribute(&[1], "", "label"),
        attribute(&uri, "", "label"),
        attribute(&[3], "xlink", "href"),
        attribute(&[3], "", ""),
    ] {
        refused(&mut tree, &[&bad]);
    }
}

#[test]
fn commands_that_do_not_fit_their_node_are_refused() {
    let mut tree = small();
    let label = [&[3, 0, 0, 0, 0][..], &text("label"), &[1], &text("x")].concat();
    let click = [&[7, 0, 0, 0][..], &text("click"), &[10, 0, 0, 0, 0]].concat();
    for bad in [
        // ATTR, LISTEN, UNLISTEN and PROP on text, and children of a comment.
        [&[9, 2, 0, 0, 0][..], &label].concat(),
        [&[11, 2, 0, 0, 0][..], &click].concat(),
        [&[38, 2, 0, 0, 0][..], &text("click")].concat(),
        [&[21, 2, 0, 0, 0, 1][..], &text("x")].concat(),
        [
            &[10, 9, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0][..],
            &text("child"),
        ]
        .concat(),
        vec![6, 2, 0, 0, 0, 0, 0, 0, 0],
        // SETTEXT on an element and on a comment.
        [&[12, 1, 0, 0, 0][..], &text("x")].concat(),
        [&[12, 3, 0, 0, 0][..], &text("x")].concat(),
        // Nodes that are not there, or are the root.
        vec![5, 9, 0, 0, 0],
        vec![5, 0, 0, 0, 0],
        vec![4, 0, 0, 0, 0, 0, 0, 0, 0],
        vec![4, 2, 0, 0, 0, 9, 0, 0, 0],
        vec![23, 9, 0, 0, 0],
        // MOVE before a node of another parent.
        vec![4, 2, 0, 0, 0, 1, 0, 0, 0],
        // An id in use, the root's id and the reserved one.
        [&[10, 2, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0][..], &text("")].concat(),
        [&[10, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0][..], &text("")].concat(),
        [
            &[10, 255, 255, 255, 255, 1, 0, 0, 0, 0, 0, 0, 0][..],
            &text(""),
        ]
        .concat(),
        // Presence 2, invalid UTF-8 and a hole of what is not a row.
        [&[9, 1, 0, 0, 0, 3, 0, 0, 0, 0][..], &text("label"), &[2]].concat(),
        vec![12, 2, 0, 0, 0, 1, 0, 0, 0, 255],
        [&[2, 1, 0, 0, 0, 0][..], &text("x")].concat(),
    ] {
        refused(&mut tree, &[&bad]);
    }
}

#[test]
fn a_listener_is_added_replaced_and_removed() {
    let mut tree = small();
    let listen = |handler: u8, kind: u8, policies: u8| {
        [
            &[11, 4, 0, 0, 0, handler, 0, 0, 0][..],
            &text("keydown"),
            &[kind, policies, 0, 0, 0],
        ]
        .concat()
    };
    // PROP 4 is the keymap of `keydown`; `Core.encode_keymap` gives these.
    apply(
        &mut tree,
        &[
            &[21, 4, 0, 0, 0, 4],
            &text("poC----1:kkaC----1:ka*"),
            &listen(7, kind::KEY, 16),
        ],
    );
    let key = tree.key(4).unwrap();
    let heard = Listener {
        handler: 7,
        kind: 4,
        policies: policy::DOCUMENT,
    };
    assert_eq!(tree.mounted_event(key, "keydown"), Some((4, heard)));
    let document = |tree: &Tree| -> Vec<_> { tree.document_key_listeners("keydown").collect() };
    assert_eq!(document(&tree), [(key, 4, heard)]);

    // RELEASE ends what the window hears for it, and UNLISTEN the rest.
    apply(&mut tree, &[&[23, 4, 0, 0, 0]]);
    assert_eq!(document(&tree), []);
    apply(&mut tree, &[&listen(8, kind::KEY, 16)]);
    assert_eq!(document(&tree).len(), 1);
    apply(&mut tree, &[&[38, 4, 0, 0, 0], &text("keydown")]);
    assert_eq!(document(&tree), []);
    assert_eq!(tree.mounted_event(key, "keydown"), None);
    // An UNLISTEN of nothing has no effect.
    apply(&mut tree, &[&[38, 4, 0, 0, 0], &text("keydown")]);

    for bad in [
        listen(7, 1, 0),
        listen(7, 4, 1),
        listen(7, 4, 128),
        listen(7, 11, 0),
    ] {
        refused(&mut tree, &[&bad]);
    }
}

#[test]
fn properties_keep_their_values_beside_the_attributes() {
    let mut tree = small();
    let prop = |id: u8, value: &str| [&[21, 4, 0, 0, 0, id][..], &text(value)].concat();
    for (id, value) in [
        (1, "typed"),
        (2, "true"),
        (2, "false"),
        (3, "zone"),
        (4, "pa-----6:Escape"),
        (5, ""),
    ] {
        apply(&mut tree, &[&prop(id, value)]);
    }
    let node = tree.node(tree.key(4).unwrap());
    let kept = [
        "value",
        "checked",
        "pointer-zone",
        "keymap-down",
        "keymap-up",
    ];
    assert_eq!(
        kept.map(|name| node.attr(name).unwrap()),
        ["typed", "false", "zone", "pa-----6:Escape", ""]
    );
    // The browser's own properties, unknown ones, and values of no meaning.
    for (id, value) in [
        (0, ""),
        (6, "open"),
        (7, "true"),
        (8, "<b>"),
        (9, ""),
        (2, "yes"),
        (2, ""),
        (4, "pa"),
        (5, "x"),
    ] {
        refused(&mut tree, &[&prop(id, value)]);
    }
}

/// A row with a hole of each kind, by hand:
/// `gui-row(gap=8)[ text, gui-text[ text ], comment ]`.
fn template() -> Vec<u8> {
    [
        &[1, 0, 0, 0, 0, 0][..],
        &text("gui-row"),
        &[0, 1, 3, 0, 0, 0, 0],
        &text("gap"),
        &text("8"),
        &[3, 2],
        &text(""),
        &[1, 0, 0, 0, 0, 0],
        &text("gui-text"),
        &[0, 0, 1, 2],
        &text(""),
        &[3],
        &text("c"),
        // Seven holes. A path step is a container and a child index.
        &[7, 1, 1, 0, 0],
        &[2, 1, 0, 1, 3, 0, 0, 0, 0],
        &text("label"),
        &[3, 0, 9],
        &text("click"),
        &[10, 2, 0, 0, 0],
        &[4, 2, 0, 1, 0, 0],
        &[5, 1, 0, 1],
        &[6, 0, 1],
        &[3, 1, 0, 1, 4],
        &text("keydown"),
        &[4, 16, 0, 0, 0],
    ]
    .concat()
}

/// TEMPLATE 5, then INST 20 and 21 with the ids 30+ and 40+ in their holes.
fn rows() -> Tree {
    let mut tree = small();
    let template = template();
    let row = |id: u8, before: u8, words: &str| {
        [
            &[1, id, 0, 0, 0, 1, 0, 0, 0, before, 0, 0, 0, 5, 0, 0, 0][..],
            &text(words),
            &[1],
            &text("named"),
            &[id + 10, 0, 0, 0],
            &[id + 20, 0, 0, 0],
            &text("value"),
        ]
        .concat()
    };
    apply(
        &mut tree,
        &[
            &[7, 5, 0, 0, 0],
            &(template.len() as u32).to_le_bytes(),
            &template,
            &row(20, 0, "first"),
            &row(21, 20, "second"),
        ],
    );
    tree
}

#[test]
fn a_row_is_a_copy_of_its_template_with_its_holes_filled() {
    let mut tree = rows();
    assert_eq!(
        ids(&tree, 1),
        [Some(2), Some(3), Some(4), Some(21), Some(20)]
    );
    let row = tree.key(20).unwrap();
    let children = tree.node(row).children.to_vec();
    let named = children[1];
    assert_eq!(tree.node(row).attr("gap"), Some("8"));
    assert_eq!(tree.node(row).attr("value"), Some("value"));
    assert_eq!(tree.node(children[0]).text, "first");
    assert_eq!(tree.node(named).attr("label"), Some("named"));
    assert!(matches!(tree.node(children[2]).kind, Kind::Comment));
    assert_eq!(tree.key(30).unwrap(), tree.node(named).children.to_vec()[0]);
    assert_eq!(tree.reference(40), Some(named));
    // An event inside the row names the row and the handler of its hole.
    let click = tree.event(named, "click").unwrap();
    assert_eq!((click.0, click.1.handler, click.1.policies), (20, 9, 2));
    let heard = |tag: &str, event: &str| Some((tag.to_owned(), event.to_owned()));
    assert_eq!(tree.listening(20, 9), heard("gui-row", "click"));
    assert_eq!(tree.listening(20, 4), heard("gui-text", "keydown"));
    assert_eq!(tree.listening(20, 99), None);
    let heard: Vec<_> = tree.document_key_listeners("keydown").collect();
    assert_eq!(
        heard
            .iter()
            .map(|at| (at.1, at.2.handler))
            .collect::<Vec<_>>(),
        [(21, 4), (20, 4)]
    );

    // TEXT hole 0, HATTR hole 1 twice and HPROP hole 5 of row 20.
    apply(
        &mut tree,
        &[
            &[2, 20, 0, 0, 0, 0],
            &text("newer"),
            &[3, 20, 0, 0, 0, 1, 0],
        ],
    );
    assert_eq!(tree.node(children[0]).text, "newer");
    assert_eq!(tree.node(named).attr("label"), None);
    apply(
        &mut tree,
        &[
            &[3, 20, 0, 0, 0, 1, 1],
            &text("again"),
            &[22, 20, 0, 0, 0, 5],
            &text("typed"),
        ],
    );
    assert_eq!(tree.node(named).attr("label"), Some("again"));
    assert_eq!(tree.node(row).attr("value"), Some("typed"));

    // The other row has its own nodes.
    let other = tree.key(21).unwrap();
    assert_eq!(tree.caption(other), "second");
    assert_eq!(tree.node(other).attr("value"), Some("value"));

    // A part placed before the placeholder leaves the holes where they are.
    apply(
        &mut tree,
        &[
            &[10, 50, 0, 0, 0, 0, 0, 0, 0, 30, 0, 0, 0],
            &text("part"),
            &[2, 20, 0, 0, 0, 0],
            &text("still"),
        ],
    );
    assert_eq!(tree.node(children[0]).text, "still");
    assert_eq!(tree.caption(named), "part");

    // RELEASE of the row covers what its elements registered.
    apply(&mut tree, &[&[23, 20, 0, 0, 0]]);
    assert_eq!(tree.document_key_listeners("keydown").count(), 1);
    // Removing the row frees every id in it.
    apply(&mut tree, &[&[5, 20, 0, 0, 0]]);
    assert!([20, 30, 40, 50].iter().all(|&id| tree.target(id).is_none()));

    // A template defined again does not change the rows of the first one.
    apply(
        &mut tree,
        &[
            &[7, 5, 0, 0, 0, 6, 0, 0, 0, 2, 0, 0, 0, 0, 0],
            &[2, 21, 0, 0, 0, 0],
            &text("old row"),
            &[1, 20, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 5, 0, 0, 0],
        ],
    );
    assert_eq!(tree.caption(other), "old row");
    assert!(matches!(tree.node(tree.key(20).unwrap()).kind, Kind::Text));
}

#[test]
fn a_row_that_can_not_be_made_leaves_no_trace() {
    let mut tree = rows();
    let row = |id: u8, before: u8, template: u8, bind: u8, name: u8| {
        [
            &[
                1, id, 0, 0, 0, 1, 0, 0, 0, before, 0, 0, 0, template, 0, 0, 0,
            ][..],
            &text("x"),
            &[0],
            &[bind, 0, 0, 0, name, 0, 0, 0],
            &text("v"),
        ]
        .concat()
    };
    apply(&mut tree, &[&row(60, 0, 5, 61, 62)]);
    for bad in [
        row(60, 0, 5, 71, 72), // The row's id is taken,
        row(40, 0, 5, 71, 72), // also as a reference;
        row(70, 0, 5, 2, 72),  // its placeholder's id,
        row(70, 0, 5, 71, 1),  // its reference,
        row(70, 0, 5, 70, 72), // two of them alike,
        row(70, 0, 5, 71, 71),
        row(70, 99, 5, 71, 72), // no such sibling,
        row(70, 0, 6, 71, 72),  // and no such template.
    ] {
        refused(&mut tree, &[&bad]);
        assert!(tree.target(71).is_none() && tree.target(72).is_none());
    }
    // It breaks off in its last hole.
    let whole = row(70, 0, 5, 71, 72);
    for end in 1..whole.len() {
        refused(&mut tree, &[&whole[..end]]);
    }
    // Updates that name a wrong hole, or a hole of another kind.
    for bad in [
        [&[2, 20, 0, 0, 0, 7][..], &text("x")].concat(),
        [&[2, 20, 0, 0, 0, 1][..], &text("x")].concat(),
        [&[3, 20, 0, 0, 0, 0, 1][..], &text("x")].concat(),
        [&[22, 20, 0, 0, 0, 1][..], &text("x")].concat(),
    ] {
        refused(&mut tree, &[&bad]);
    }
}

#[test]
fn malformed_templates_are_refused() {
    let mut tree = small();
    let define = |bytes: &[u8]| {
        [
            &[7, 5, 0, 0, 0][..],
            &(bytes.len() as u32).to_le_bytes(),
            bytes,
        ]
        .concat()
    };
    // `gui-row[ text ]`, with one hole.
    let with = |hole: &[u8]| {
        define(
            &[
                &[1, 0, 0, 0, 0, 0][..],
                &text("gui-row"),
                &[0, 0, 1, 2],
                &text(""),
                &[1],
                hole,
            ]
            .concat(),
        )
    };
    apply(&mut tree, &[&with(&[1, 1, 0, 0])]);
    let click = |kind: u8| [&[3, 0, 0][..], &text("click"), &[kind, 0, 0, 0, 0]].concat();
    apply(&mut tree, &[&with(&click(10))]);
    let on_text = [&[2, 1, 0, 0, 3, 0, 0, 0, 0][..], &text("label")].concat();
    for bad in [
        with(&[1, 1, 0, 1]),    // No such child,
        with(&[1, 1, 1, 0]),    // another container,
        with(&[1, 0]),          // text in an element,
        with(&[4, 0]),          // a part in place of one,
        with(&on_text),         // an attribute of text,
        with(&[5, 1, 0, 0]),    // a reference to text,
        with(&[6, 0, 6]),       // a property of the browser,
        with(&[7, 0]),          // no such kind of hole,
        with(&click(3)),        // and a kind that is no click's.
        with(&[1, 1, 0, 0, 0]), // One byte too many.
        define(&[4, 0]),        // No such kind of node.
        define(&[]),
    ] {
        refused(&mut tree, &[&bad]);
    }
    // Two ids for one node.
    let twice = [
        &[1, 0, 0, 0, 0, 0][..],
        &text("gui-row"),
        &[0, 0, 1, 2],
        &text(""),
        &[2, 4, 1, 0, 0, 4, 1, 0, 0],
    ]
    .concat();
    refused(&mut tree, &[&define(&twice)]);
    let template = template();
    for end in 0..template.len() {
        refused(&mut tree, &[&define(&template[..end])]);
    }
}

#[test]
fn effects_are_read_field_by_field() {
    let mut tree = small();
    let applied = apply(
        &mut tree,
        &[
            // SERVICE_FX 2^53 - 1, kind 257, every 16 ms, two handles, a body.
            &[32, 255, 255, 255, 255, 255, 255, 31, 0, 1, 1, 16, 0, 0, 0],
            &[2, 0, 0, 0, 7, 0, 0, 0, 0, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 1],
            &[3, 0, 0, 0, 4, 5, 6],
            // SERVICE_CMD kind 2, no handles and no body.
            &[33, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            // SERVICE_WAIT 1 as `SERVICE_FX`, SERVICE_SEND 1 as 9, SERVICE_DROP 2.
            &[34, 1, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0, 0, 0],
            &[0, 0, 0, 0, 1, 0, 0, 0, 9],
            &[35, 1, 0, 0, 0, 0, 0, 0, 0, 9, 0, 0, 0, 0, 0, 0, 0],
            &[36, 2, 0, 0, 0, 0, 0, 0, 0],
            // CANCEL 9, GUARD on, NOTICE.
            &[14, 9, 0, 0, 0, 0, 0, 0, 0],
            &[25, 1],
            &[37],
            &text("said"),
        ],
    );
    let call = |kind, progress_ms, handles: &[u64], body: &[u8]| Call {
        kind,
        progress_ms,
        handles: handles.to_vec(),
        body: body.to_vec(),
    };
    assert_eq!(
        applied.effects,
        [
            Effect::Request {
                id: (1 << 53) - 1,
                call: call(257, 16, &[7, (1 << 56) + 8], &[4, 5, 6]),
            },
            Effect::Command(call(2, 0, &[], &[])),
            Effect::Wait {
                ticket: 1,
                call: call(3, 0, &[], &[9]),
            },
            Effect::Send { ticket: 1, id: 9 },
            Effect::Drop { ticket: 2 },
            Effect::Cancel { id: 9 },
            Effect::Guard(true),
            Effect::Notice("said".into()),
        ]
    );
    assert!(tree.take_changes().changed.is_empty());

    let request = |opcode: u8, id: [u8; 8], kind: u8, every: u8| {
        [
            &[opcode][..],
            &id,
            &[kind, 0, every, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        ]
        .concat()
    };
    let one = [1, 0, 0, 0, 0, 0, 0, 0];
    let past = [0, 0, 0, 0, 0, 0, 32, 0];
    apply(&mut tree, &[&request(32, one, 1, 0)]);
    for bad in [
        request(32, [0; 8], 1, 0),
        request(32, past, 1, 0),
        request(34, [0; 8], 1, 0),
        request(32, one, 0, 0),
        request(32, one, 1, 15),
        vec![33, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        [&[14][..], &[0; 8]].concat(),
        [&[36][..], &past].concat(),
        [&[35][..], &one, &[0; 8]].concat(),
        [&[35][..], &past, &one].concat(),
        vec![25, 2],
        // More handles, or a longer body, than there are bytes.
        vec![33, 1, 0, 255, 255, 255, 255, 0, 0, 0, 0],
        vec![33, 1, 0, 0, 0, 0, 0, 255, 255, 255, 255, 1],
    ] {
        refused(&mut tree, &[&bad]);
    }
}

#[test]
fn a_reference_command_means_the_node_of_its_moment() {
    let mut tree = rows();
    let (row, named) = (tree.key(20), tree.reference(40));
    let applied = apply(
        &mut tree,
        &[
            &[18, 1, 40, 0, 0, 0],
            &[18, 2, 20, 0, 0, 0],
            &[18, 3, 20, 0, 0, 0],
            &[18, 4, 20, 0, 0, 0],
            &[18, 5, 20, 0, 0, 0],
            // Into view: center, nearest, smoothly.
            &[18, 6, 20, 0, 0, 0, 1, 3, 2],
            // To 300 pixels from the top, keeping the left, at once.
            &[18, 7, 20, 0, 0, 0, 3, 44, 1, 0, 0, 0, 1],
            &[18, 7, 20, 0, 0, 0, 1, 2, 0],
            // The id then names another node, which the commands don't mean.
            &[5, 20, 0, 0, 0, 10, 20, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0],
            &text(""),
        ],
    );
    let ops: Vec<_> = applied
        .effects
        .iter()
        .map(|effect| match effect {
            Effect::Reference { op, target } => (*op, *target),
            other => panic!("{other:?}"),
        })
        .collect();
    let to = |top, left| RefOp::ScrollTo {
        top,
        left,
        smooth: false,
    };
    let into = RefOp::IntoView {
        block: 1,
        inline: 3,
        smooth: true,
    };
    assert_eq!(
        ops,
        [
            (RefOp::Focus, named),
            (RefOp::Blur, row),
            (RefOp::FocusSelect, row),
            (RefOp::ApplyValue, row),
            (RefOp::FocusWithoutScroll, row),
            (into, row),
            (to(Edge::At(300), Edge::Keep), row),
            (to(Edge::Start, Edge::End), row),
        ]
    );
    for bad in [
        &[18, 0, 1, 0, 0, 0][..],
        &[18, 8, 1, 0, 0, 0],
        &[18, 1, 99, 0, 0, 0],
        &[18, 6, 1, 0, 0, 0, 4, 0, 0],
        &[18, 6, 1, 0, 0, 0, 0, 0, 3],
        &[18, 7, 1, 0, 0, 0, 4, 0, 0],
        &[18, 7, 1, 0, 0, 0, 0, 0, 3],
    ] {
        refused(&mut tree, &[bad]);
    }
}

#[test]
fn a_transition_ends_a_marked_batch() {
    let whole = [&[1, 24, 2, 0, 0, 0][..], &text("fade"), &text("slide")].concat();
    let applied = batch::apply(&mut Tree::new(), &whole).unwrap();
    assert_eq!((applied.commands, applied.by_opcode[24]), (1, 1));
    assert!(applied.effects.is_empty());
    for bad in [
        [&[0][..], &whole[1..]].concat(),
        [&whole[..], &[25, 0]].concat(),
        [&whole[..], &whole[1..]].concat(),
        vec![1],
        vec![1, 25, 0],
        vec![2],
        vec![1, 24, 255, 255, 255, 255],
    ] {
        assert!(batch::apply(&mut Tree::new(), &bad).is_err(), "{bad:?}");
    }
    assert_eq!(
        batch::apply(&mut Tree::new(), &[]).unwrap(),
        Applied::default()
    );
    assert_eq!(batch::apply(&mut Tree::new(), &[0]).unwrap().commands, 0);
}

#[test]
fn a_start_is_framed_by_its_commands() {
    let begin = [28, 0, 0, 0, 0, 0];
    let stage = |bytes: &[u8]| batch::apply(&mut Tree::new(), bytes).map(|done| done.stage);
    assert_eq!(stage(&batch(&[&begin, &[29]])), Ok(Stage::Cold));
    assert_eq!(stage(&[0, 30]), Ok(Stage::Complete));
    assert_eq!(stage(&[0, 25, 0, 30]), Ok(Stage::Complete));
    assert_eq!(stage(&[0]), Ok(Stage::Ordinary));
    let deferred = [31, 1, 1, 0, 0, 0, 0, 0, 0, 0];
    for bad in [
        batch(&[&begin]),
        batch(&[&begin, &[29], &[25, 0]]),
        batch(&[&begin, &[30]]),
        batch(&[&begin, &deferred, &[29]]),
        batch(&[&[25, 0], &begin, &[29]]),
        batch(&[&[28, 1, 0, 0, 0, 0, 29]]),
        vec![0, 29],
        vec![0, 30, 25, 0],
        vec![1, 28, 0, 0, 0, 0, 0, 29],
        vec![1, 30],
        vec![0, 31, 1, 0, 0, 0, 0, 0, 0, 0, 0],
        vec![0, 31, 2, 1, 0, 0, 0, 0, 0, 0, 0],
    ] {
        assert!(stage(&bad).is_err(), "{bad:?}");
    }
    let applied = batch::apply(&mut Tree::new(), &batch(&[&deferred])).unwrap();
    assert_eq!(
        applied.effects,
        [Effect::Opportunity {
            run: true,
            generation: 1
        }]
    );
}

#[test]
fn reserved_and_unknown_opcodes_are_refused() {
    for opcode in [0, 13, 15, 16, 17, 19, 20, 27, 39, 255] {
        let error = batch::apply(&mut Tree::new(), &[0, opcode]).unwrap_err();
        assert_eq!(error, format!("unknown opcode {opcode}"));
    }
    let named = NAMES.iter().filter(|name| !name.is_empty()).count();
    assert_eq!((OPCODES, named), (39, 31));
}

/// Depth is counted over the tree and the template together, so nothing that
/// walks the tree can run out of stack.
#[test]
fn nesting_ends_at_the_limit() {
    let mut tree = Tree::new();
    let mut commands = Commands::new();
    for id in 1..=MAX_DEPTH as u32 {
        commands.element(id, id - 1, 0, "gui-row");
    }
    commands.apply(&mut tree).unwrap();
    tree.check_invariants().unwrap();
    let too_deep = |tree: &mut Tree, commands: &Commands| {
        let before = tree.len();
        assert!(commands.apply(tree).unwrap_err().contains("too deeply"));
        assert_eq!(tree.len(), before);
    };
    let last = MAX_DEPTH as u32;
    too_deep(&mut tree, Commands::new().element(999, last, 0, "gui-row"));

    let leaf = TemplateNode::Text(String::new());
    let element = |child| TemplateNode::Element {
        tag: "gui-row".into(),
        attrs: Vec::new(),
        children: vec![child],
    };
    let template = TemplateSpec {
        root: element(element(leaf)),
        holes: vec![(HoleSpec::Text, vec![0, 0])],
    }
    .encode();
    let filled = [HoleValue::Text("deep".into())];
    let mut define = Commands::new();
    define.template(1, &template).apply(&mut tree).unwrap();
    too_deep(
        &mut tree,
        Commands::new().instantiate(999, last - 2, 0, 1, &filled),
    );
    Commands::new()
        .instantiate(999, last - 3, 0, 1, &filled)
        .apply(&mut tree)
        .unwrap();
    tree.check_invariants().unwrap();
    assert_eq!(tree.node(ROOT).children.len(), 1);

    // A template alone is as deep at most, whatever its bytes say.
    let deep = |levels: usize| {
        let mut bytes = Vec::new();
        for _ in 0..levels {
            bytes.extend([1, 0, 0, 0, 0, 0, 1, 0, 0, 0, b'x', 0, 0, 1]);
        }
        bytes.extend([2, 0, 0, 0, 0, 0]);
        bytes
    };
    let mut define = Commands::new();
    define.template(2, &deep(MAX_DEPTH));
    define.apply(&mut tree).unwrap();
    for levels in [MAX_DEPTH + 1, 100_000] {
        let mut define = Commands::new();
        define.template(2, &deep(levels));
        assert!(define.apply(&mut tree).is_err());
    }
}
