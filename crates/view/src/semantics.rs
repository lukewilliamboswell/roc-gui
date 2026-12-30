//! What a node is to a person: the role and name that assistive technology
//! announces and that a specification locates it by.

use crate::vocabulary::{self, Element};
use gpui::{Bounds, Pixels};
use roc_gui_wire::tree::{Key, Kind, Node, ROOT, Tree};

pub fn element(node: &Node) -> Option<&'static Element> {
    match &node.kind {
        Kind::Element(tag) => vocabulary::element(tag),
        _ => None,
    }
}

/// The accessible name: a label, or else the text that a control shows. A
/// container has only the name it is given.
pub fn name(tree: &Tree, key: Key) -> String {
    let node = tree.node(key);
    match node.attr("label").or_else(|| node.attr("title")) {
        Some(label) => label.to_owned(),
        None if element(node).is_some_and(|known| known.named_by_text) => tree.caption(key),
        None => String::new(),
    }
}

/// Whether a person can act on the node.
pub fn enabled(node: &Node) -> bool {
    node.attr("enabled") != Some("false")
}

/// The controls that keyboard focus can rest on, in reading order.
pub fn stops(tree: &Tree) -> Vec<Key> {
    let mut found = Vec::new();
    let mut pending = vec![ROOT];
    while let Some(key) = pending.pop() {
        let node = tree.node(key);
        if element(node).is_some_and(|known| known.focusable) && enabled(node) {
            found.push(key);
        }
        pending.extend(node.children.iter().rev());
    }
    found
}

/// Every element with this role and name, in document order.
pub fn find(tree: &Tree, role: &str, wanted: &str) -> Vec<Key> {
    let mut found = Vec::new();
    let mut pending = vec![ROOT];
    while let Some(key) = pending.pop() {
        let node = tree.node(key);
        if element(node).is_some_and(|known| known.role_name == role) && name(tree, key) == wanted {
            found.push(key);
        }
        pending.extend(node.children.iter().rev());
    }
    found
}

/// The tree as indented text, for comparing two runs. It names no wire ids,
/// so equal trees from different command streams print the same.
pub fn dump(tree: &Tree) -> String {
    fn walk(tree: &Tree, key: Key, depth: usize, out: &mut String) {
        let node = tree.node(key);
        let indent = "  ".repeat(depth);
        match &node.kind {
            Kind::Element(tag) => {
                out.push_str(&format!("{indent}{tag}"));
                for (name, value) in &node.attrs {
                    out.push_str(&format!(" {name}={value:?}"));
                }
                for name in node.events() {
                    out.push_str(&format!(" on:{name}"));
                }
                out.push('\n');
            }
            Kind::Text => out.push_str(&format!("{indent}{:?}\n", node.text)),
            // Comments are the engine's own place markers.
            Kind::Comment => return,
        }
        for &child in &node.children {
            walk(tree, child, depth + 1, out);
        }
    }
    let mut out = String::new();
    for &child in &tree.node(ROOT).children {
        walk(tree, child, 0, &mut out);
    }
    out
}

/// Where a node was last laid out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub bounds: Bounds<Pixels>,
}
