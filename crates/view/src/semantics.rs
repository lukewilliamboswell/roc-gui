//! What a node is to a person: the role and name that assistive technology
//! announces and that a specification locates it by.

use crate::vocabulary::{self, Element};
use gpui::{Bounds, Pixels};
use roc_gui_wire::tree::{Key, Kind, Node, Tree};

pub fn element(node: &Node) -> Option<&'static Element> {
    match &node.kind {
        Kind::Element(tag) => vocabulary::element(tag),
        _ => None,
    }
}

/// All the text inside a node.
pub fn text(tree: &Tree, key: Key) -> String {
    let node = tree.node(key);
    let mut out = node.text.clone();
    for &child in &node.children {
        if matches!(tree.node(child).kind, Kind::Text | Kind::Element(_)) {
            out.push_str(&text(tree, child));
        }
    }
    out
}

/// The accessible name: a label, or else the text that a control shows. A
/// container has only the name it is given.
pub fn name(tree: &Tree, key: Key) -> String {
    let node = tree.node(key);
    let given = ["label", "title", "caption"]
        .iter()
        .find_map(|name| node.attr(name));
    match given {
        Some(label) => label.to_owned(),
        None if element(node).is_some_and(|known| known.named_by_text) => text(tree, key),
        None => String::new(),
    }
}

/// What a control is set to: its text, number, size or choice, or whether it
/// is on.
pub fn value(node: &Node) -> Option<&str> {
    if vocabulary::tag(node) == "gui-split" {
        return node.attr("size");
    }
    ["value", "checked", "pressed"]
        .iter()
        .find_map(|name| node.attr(name))
}

/// Whether a person can act on the node.
pub fn enabled(node: &Node) -> bool {
    node.attr("enabled") != Some("false")
}

/// The controls inside `scope` that keyboard focus can rest on, in reading
/// order. `closed` says which children of a node are out of sight.
pub fn stops(tree: &Tree, scope: Key, closed: &dyn Fn(Key) -> Closed) -> Vec<Key> {
    let mut found = Vec::new();
    let mut pending = vec![scope];
    while let Some(key) = pending.pop() {
        let node = tree.node(key);
        if element(node).is_some_and(|known| known.focusable) && enabled(node) {
            found.push(key);
        }
        pending.extend(open_children(tree, key, closed(key)).into_iter().rev());
    }
    found
}

/// The children of a node that are in sight.
pub fn open_children(tree: &Tree, key: Key, closed: Closed) -> Vec<Key> {
    match closed {
        Closed::No => tree.node(key).children.to_vec(),
        Closed::First => vocabulary::elements(tree, key).skip(1).collect(),
        Closed::AfterFirst => vocabulary::elements(tree, key).take(1).collect(),
        Closed::All => Vec::new(),
    }
}

/// Which children of a node are out of sight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Closed {
    No,
    /// The first pane of a split, when it is folded away.
    First,
    /// All but the first, which is what a popover is beside, or a split's
    /// other pane.
    AfterFirst,
    All,
}

/// Where a node was last laid out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub bounds: Bounds<Pixels>,
}
