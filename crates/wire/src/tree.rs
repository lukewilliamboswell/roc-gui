//! The retained node tree and the commands that change it.
//!
//! Ported from roc-native-windows `235419790947`, `host/src/wire.rs`, and
//! extended to protocol 28 with `UNLISTEN` (38).

use crate::reader::Reader;
use crate::{Result, event, keymap};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

/// How deeply nodes may nest below the root.
pub const MAX_DEPTH: usize = 256;
/// The most nodes a tree may hold. One small command can clone a large
/// template, so the size of a batch does not bound the tree that it makes.
pub const MAX_NODES: usize = 1 << 20;
/// The most template bytes that all live rows together may repeat.
pub const MAX_ROW_BYTES: usize = 1 << 28;

pub type Key = usize;
pub const ROOT: Key = 0;

/// Policy bit on opcode 11 (`LISTEN`) marking a document-level key listener
/// (`Engine.on_document_key` in `roc-signals`).
pub const DOCUMENT_KEY_POLICY: u32 = 16;
/// Policy bit marking the listener of an edited attribute
/// (`Engine.attr_edited` in `roc-signals`): the program takes the text it is
/// sent as the attribute's value, and answers only when it wants another.
pub const EDITED_POLICY: u32 = 64;
/// Listener payload kind for keyboard events (`Engine.on_key` / `Engine.on_document_key`).
pub const KEY_LISTENER_KIND: u8 = 4;
#[derive(Clone)]
pub enum Kind {
    Element(String),
    Text,
    Comment,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Listener {
    pub handler: u32,
    pub kind: u8,
    pub policies: u32,
}

/// No slot: the end of a sibling chain or of the free list.
const NIL: u32 = u32::MAX;
/// The key a free slot holds.
const FREE: Key = Key::MAX;

#[derive(Clone, Copy)]
struct Slot {
    key: Key,
    prev: u32,
    next: u32,
}

/// A node's children in order: a doubly linked list threaded through a
/// slab the parent owns, so inserting before a sibling, removing and
/// moving are O(1) and walking stays inside one allocation (wire-3,
/// reconcile-12). Each child records its slot (`Node::slot`), so the tree
/// finds a child without a scan. Removed slots are reused, so the slab is
/// as large as the most children the node has held at once. Indexing is
/// O(index); `as_slice` builds a flat copy once per change for callers
/// that need a slice.
#[derive(Clone)]
pub struct Children {
    slots: Vec<Slot>,
    head: u32,
    tail: u32,
    free: u32,
    len: usize,
    flat: std::cell::OnceCell<Box<[Key]>>,
}

impl Default for Children {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            head: NIL,
            tail: NIL,
            free: NIL,
            len: 0,
            flat: std::cell::OnceCell::new(),
        }
    }
}

impl Children {
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn iter(&self) -> ChildIter<'_> {
        ChildIter {
            slots: &self.slots,
            front: self.head,
            back: self.tail,
            left: self.len,
        }
    }

    pub fn first(&self) -> Option<&Key> {
        self.iter().next()
    }

    pub fn last(&self) -> Option<&Key> {
        self.iter().next_back()
    }

    /// The child at `index`, walking from the nearer end.
    pub fn get(&self, index: usize) -> Option<&Key> {
        if index >= self.len {
            None
        } else if index <= self.len / 2 {
            self.iter().nth(index)
        } else {
            self.iter().nth_back(self.len - 1 - index)
        }
    }

    /// The children as a slice, built once after each change.
    pub fn as_slice(&self) -> &[Key] {
        self.flat.get_or_init(|| self.iter().copied().collect())
    }

    pub fn to_vec(&self) -> Vec<Key> {
        self.iter().copied().collect()
    }

    /// Whether slot `at` holds `key`.
    fn holds(&self, at: u32, key: Key) -> bool {
        key != FREE
            && self
                .slots
                .get(at as usize)
                .is_some_and(|slot| slot.key == key)
    }

    /// The child after the one in slot `at`.
    fn next_after(&self, at: u32) -> Option<Key> {
        let next = self.slots[at as usize].next;
        (next != NIL).then(|| self.slots[next as usize].key)
    }

    /// The child before the one in slot `at`.
    fn prev_before(&self, at: u32) -> Option<Key> {
        let prev = self.slots[at as usize].prev;
        (prev != NIL).then(|| self.slots[prev as usize].key)
    }

    /// Link `key` in before the child in slot `before`, or last, and
    /// return its slot.
    fn link(&mut self, key: Key, before: Option<u32>) -> u32 {
        self.flat.take();
        let (prev, next) = match before {
            Some(at) => (self.slots[at as usize].prev, at),
            None => (self.tail, NIL),
        };
        let slot = Slot { key, prev, next };
        let at = if self.free != NIL {
            let at = self.free;
            self.free = self.slots[at as usize].next;
            self.slots[at as usize] = slot;
            at
        } else {
            self.slots.push(slot);
            u32::try_from(self.slots.len() - 1).expect("fewer than 2^32 children")
        };
        match prev {
            NIL => self.head = at,
            prev => self.slots[prev as usize].next = at,
        }
        match next {
            NIL => self.tail = at,
            next => self.slots[next as usize].prev = at,
        }
        self.len += 1;
        at
    }

    /// Unlink the child in slot `at`, a live slot, and free the slot.
    fn unlink(&mut self, at: u32) {
        self.flat.take();
        let Slot { prev, next, .. } = self.slots[at as usize];
        match prev {
            NIL => self.head = next,
            prev => self.slots[prev as usize].next = next,
        }
        match next {
            NIL => self.tail = prev,
            next => self.slots[next as usize].prev = prev,
        }
        self.slots[at as usize] = Slot {
            key: FREE,
            prev: NIL,
            next: self.free,
        };
        self.free = at;
        self.len -= 1;
    }

    /// Check the links: the chain from `head` visits `len` live slots
    /// with matching back links and ends at `tail`, the free list holds
    /// every other slot, and the flat copy, if built, matches.
    #[cfg(any(test, feature = "build"))]
    fn check(&self) -> std::result::Result<(), String> {
        let mut seen = vec![false; self.slots.len()];
        let (mut at, mut prev, mut count) = (self.head, NIL, 0);
        while at != NIL {
            let slot = self
                .slots
                .get(at as usize)
                .ok_or(format!("child link to missing slot {at}"))?;
            if std::mem::replace(&mut seen[at as usize], true) {
                return Err(format!("child slot {at} is linked twice"));
            }
            if slot.key == FREE || slot.prev != prev {
                return Err(format!("child slot {at} has a bad back link or is free"));
            }
            (prev, at, count) = (at, slot.next, count + 1);
        }
        if prev != self.tail || count != self.len {
            return Err(format!(
                "child chain ends at {prev} after {count} slots; tail {} len {}",
                self.tail, self.len
            ));
        }
        let mut at = self.free;
        while at != NIL {
            let slot = self
                .slots
                .get(at as usize)
                .ok_or(format!("free link to missing slot {at}"))?;
            if std::mem::replace(&mut seen[at as usize], true) || slot.key != FREE {
                return Err(format!("free slot {at} is linked twice or live"));
            }
            at = slot.next;
        }
        if seen.contains(&false) {
            return Err("a child slot is neither linked nor free".into());
        }
        if let Some(flat) = self.flat.get()
            && !flat.iter().eq(self.iter())
        {
            return Err("the flat child list is stale".into());
        }
        Ok(())
    }
}

/// The children in order, from either end.
#[derive(Clone)]
pub struct ChildIter<'a> {
    slots: &'a [Slot],
    front: u32,
    back: u32,
    left: usize,
}

impl<'a> Iterator for ChildIter<'a> {
    type Item = &'a Key;

    fn next(&mut self) -> Option<&'a Key> {
        if self.left == 0 {
            return None;
        }
        let slot = &self.slots[self.front as usize];
        self.front = slot.next;
        self.left -= 1;
        Some(&slot.key)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.left, Some(self.left))
    }
}

impl DoubleEndedIterator for ChildIter<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        if self.left == 0 {
            return None;
        }
        let slot = &self.slots[self.back as usize];
        self.back = slot.prev;
        self.left -= 1;
        Some(&slot.key)
    }
}

impl ExactSizeIterator for ChildIter<'_> {}

impl<'a> IntoIterator for &'a Children {
    type Item = &'a Key;
    type IntoIter = ChildIter<'a>;

    fn into_iter(self) -> ChildIter<'a> {
        self.iter()
    }
}

impl std::fmt::Debug for Children {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl PartialEq<[Key]> for Children {
    fn eq(&self, other: &[Key]) -> bool {
        self.iter().eq(other)
    }
}

impl<const N: usize> PartialEq<[Key; N]> for Children {
    fn eq(&self, other: &[Key; N]) -> bool {
        self.iter().eq(other)
    }
}

#[derive(Clone)]
pub struct Node {
    pub kind: Kind,
    pub text: String,
    pub children: Children,
    pub attrs: BTreeMap<String, String>,
    listeners: BTreeMap<String, Listener>,
    parent: Option<Key>,
    /// This node's slot in its parent's `children`.
    slot: u32,
    id: Option<u32>,
    /// What this node was cloned from, when it is the root of a row.
    row: Option<Box<Row>>,
    /// The mount number of each document key listener that is registered.
    document: BTreeMap<String, u64>,
    /// The ref ids that point here, so forgetting the node drops exactly
    /// its refs instead of sweeping every ref (wire-4).
    refs: Vec<u32>,
    /// The tree revision of this node's creation or last value change.
    revision: u64,
    /// The newest revision of any change at or below this node: a value
    /// change, a created node or a changed child list.
    subtree_revision: u64,
}

impl Node {
    fn new(kind: Kind, text: String) -> Self {
        Self {
            kind,
            text,
            children: Children::default(),
            attrs: BTreeMap::new(),
            listeners: BTreeMap::new(),
            parent: None,
            slot: NIL,
            id: None,
            row: None,
            document: BTreeMap::new(),
            refs: Vec::new(),
            revision: 0,
            subtree_revision: 0,
        }
    }

    /// The names this node listens for.
    pub fn events(&self) -> impl Iterator<Item = &str> {
        self.listeners.keys().map(String::as_str)
    }

    /// The number of the handler that hears an event.
    pub fn handler(&self, name: &str) -> Option<u32> {
        self.listeners.get(name).map(|listener| listener.handler)
    }

    pub fn listens(&self, name: &str) -> bool {
        self.listeners.contains_key(name)
    }

    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.get(name).map(String::as_str)
    }

    /// The tree revision at which this node was created or its text,
    /// attributes or listeners last changed value.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The newest tree revision of any change in this node's subtree, so a
    /// collection can skip its rows while it is no newer than the revision
    /// it last synced at.
    pub fn subtree_revision(&self) -> u64 {
        self.subtree_revision
    }

    /// Set or remove an attribute, and say whether its value changed.
    fn set_attr(&mut self, name: String, value: Option<String>) -> bool {
        match value {
            Some(value) => match self.attrs.get_mut(&name) {
                Some(old) if *old == value => false,
                Some(old) => {
                    *old = value;
                    true
                }
                None => {
                    self.attrs.insert(name, value);
                    true
                }
            },
            None => self.attrs.remove(&name).is_some(),
        }
    }

    fn set_text(&mut self, text: String) -> bool {
        let changed = self.text != text;
        if changed {
            self.text = text;
        }
        changed
    }
}

/// What view commands changed since the last `Tree::take_changes`. Every
/// key here is live. `Surface::sync_changed` syncs exactly these.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    /// Nodes created, or whose text, attributes or listeners changed value.
    /// Setting a value to what it already is records nothing (wire-2).
    pub changed: BTreeSet<Key>,
    /// Nodes whose list of children changed.
    pub structure: BTreeSet<Key>,
    /// Nodes moved among their siblings. Nothing else changes place: a
    /// move keeps its parent, and every other child list change creates
    /// or removes nodes.
    pub moved: BTreeSet<Key>,
    /// Nodes removed since the last `Tree::take_changes`.
    pub removed: Vec<Key>,
}

/// A row's side of its template.
#[derive(Clone)]
struct Row {
    template: Rc<Template>,
    /// The node of each hole, in the template's order.
    targets: Vec<Key>,
}

enum HoleKind {
    Text,
    Attr(String),
    Event(String, Listener),
    Id,
    Ref,
    Prop(String),
}

struct Hole {
    kind: HoleKind,
    /// Which of the template's nodes it fills.
    at: usize,
}

struct Template {
    /// Every node, each parent before its children, with the index of its
    /// parent. The root names itself.
    nodes: Vec<(Node, usize)>,
    holes: Vec<Hole>,
    /// How far the deepest node is below the root.
    depth: usize,
    /// The size of its encoding, which bounds what a clone copies.
    bytes: usize,
}

/// What an `INST` command brings for one hole.
enum Filling {
    Text(String),
    Attr(Option<String>),
    Id(u32),
    Nothing,
}

impl Template {
    fn decode(bytes: &[u8]) -> Result<Self> {
        struct Shape {
            nodes: Vec<(Node, usize)>,
            children: Vec<Vec<usize>>,
            depth: usize,
        }

        fn node(
            reader: &mut Reader<'_>,
            shape: &mut Shape,
            parent: usize,
            depth: usize,
        ) -> Result<usize> {
            if depth > MAX_DEPTH {
                return Err("template nesting is too deep".into());
            }
            shape.depth = shape.depth.max(depth);
            let kind = reader.u8()?;
            let at = shape.nodes.len();
            let made = match kind {
                1 => {
                    let mut element =
                        Node::new(Kind::Element(reader.element_name()?), String::new());
                    reader.container()?;
                    for _ in 0..reader.u8()? {
                        let name = reader.attribute_name()?;
                        let value = reader.str()?;
                        check_value(&name, &value)?;
                        element.attrs.insert(name, value);
                    }
                    element
                }
                2 => Node::new(Kind::Text, reader.str()?),
                3 => Node::new(Kind::Comment, reader.str()?),
                kind => return Err(format!("unknown template node {kind}")),
            };
            shape.nodes.push((made, parent));
            shape.children.push(Vec::new());
            if kind == 1 {
                for _ in 0..reader.u8()? {
                    let child = node(reader, shape, at, depth + 1)?;
                    shape.children[at].push(child);
                }
            }
            Ok(at)
        }
        let mut reader = Reader::new(bytes);
        let mut shape = Shape {
            nodes: Vec::new(),
            children: Vec::new(),
            depth: 0,
        };
        node(&mut reader, &mut shape, 0, 0)?;
        let mut holes = Vec::new();
        let mut placeholders = BTreeSet::new();
        for _ in 0..reader.u8()? {
            let tag = reader.u8()?;
            let mut at = 0;
            for _ in 0..reader.u8()? {
                reader.container()?;
                let index = reader.u8()? as usize;
                at = *shape.children[at]
                    .get(index)
                    .ok_or("a hole's path leads to no node")?;
            }
            let kind = match tag {
                1 => HoleKind::Text,
                2 => HoleKind::Attr(reader.attribute_name()?),
                3 => {
                    let handler = u32::from(reader.u8()?);
                    let (event, listener) = listener(&mut reader, handler)?;
                    HoleKind::Event(event, listener)
                }
                4 => HoleKind::Id,
                5 => HoleKind::Ref,
                6 => HoleKind::Prop(property(reader.u8()?)?),
                other => return Err(format!("unknown hole type {other}")),
            };
            let fits = match (&kind, &shape.nodes[at].0.kind) {
                (HoleKind::Text, Kind::Text) => true,
                // Its id names the placeholder of a part that comes and goes.
                (HoleKind::Id, Kind::Text) => placeholders.insert(at),
                (HoleKind::Text | HoleKind::Id, _) => false,
                (_, kind) => matches!(kind, Kind::Element(_)),
            };
            if !fits {
                return Err(format!("a hole of type {tag} does not fit its node"));
            }
            holes.push(Hole { kind, at });
        }
        if !reader.done() {
            return Err("unread template data".into());
        }
        Ok(Self {
            nodes: shape.nodes,
            holes,
            depth: shape.depth,
            bytes: bytes.len(),
        })
    }

    /// Read what `INST` brings for each hole.
    fn fillings(&self, reader: &mut Reader<'_>) -> Result<Vec<Filling>> {
        self.holes
            .iter()
            .map(|hole| {
                Ok(match &hole.kind {
                    HoleKind::Text => Filling::Text(reader.str()?),
                    HoleKind::Attr(name) => {
                        let value = reader.presence()?;
                        if let Some(value) = &value {
                            check_value(name, value)?;
                        }
                        Filling::Attr(value)
                    }
                    HoleKind::Prop(name) => {
                        let value = reader.str()?;
                        check_value(name, &value)?;
                        Filling::Attr(Some(value))
                    }
                    HoleKind::Id | HoleKind::Ref => Filling::Id(reader.u32()?),
                    HoleKind::Event(..) => Filling::Nothing,
                })
            })
            .collect()
    }
}

/// The rest of a listener after its handler, checked.
fn listener(reader: &mut Reader<'_>, handler: u32) -> Result<(String, Listener)> {
    let name = reader.str()?;
    let kind = reader.u8()?;
    let policies = reader.u32()?;
    event::check_listener(&name, kind, policies)?;
    Ok((
        name,
        Listener {
            handler,
            kind,
            policies,
        },
    ))
}

/// Refuse a value that its attribute's readers could not use.
fn check_value(name: &str, value: &str) -> Result<()> {
    match name {
        "keymap-down" | "keymap-up" => keymap::decode(value).map(|_| ()),
        "checked" if !matches!(value, "true" | "false") => {
            Err(format!("checked is {value:?}, not true or false"))
        }
        _ => Ok(()),
    }
}

/// The attribute that an element property is kept as.
fn property(id: u8) -> Result<String> {
    match id {
        1 => Ok("value".into()),
        2 => Ok("checked".into()),
        3 => Ok("pointer-zone".into()),
        4 => Ok("keymap-down".into()),
        5 => Ok("keymap-up".into()),
        _ => Err(format!("unsupported property {id}")),
    }
}

pub struct Tree {
    nodes: BTreeMap<Key, Node>,
    ids: BTreeMap<u32, Key>,
    refs: BTreeMap<u32, Key>,
    templates: BTreeMap<u32, Rc<Template>>,
    /// The template bytes that the live rows repeat.
    row_bytes: usize,
    next: Key,
    /// Bumped by every command that changes a node's value or a child list.
    revision: u64,
    /// The revision of the last child-list change anywhere.
    structure_revision: u64,
    /// The revision of the last node removal anywhere.
    removed_revision: u64,
    changes: Changes,
    /// Child-slot lookups so far, a deterministic measure of tree work.
    scans: std::cell::Cell<u64>,
    /// Active document-level key registrations (`Engine.on_document_key`) by
    /// mount number, so reverse iteration finds the most recently mounted
    /// match. Each node lists its own.
    document_keys: BTreeMap<u64, (Key, String)>,
    /// How many document key listeners were ever mounted.
    mounts: u64,
    /// What every key names once the tree is abandoned.
    gone: Option<Box<Node>>,
}

impl Default for Tree {
    fn default() -> Self {
        Self::new()
    }
}

impl Tree {
    pub fn new() -> Self {
        let mut root = Node::new(Kind::Element(String::new()), String::new());
        root.id = Some(0);
        Self {
            nodes: BTreeMap::from([(ROOT, root)]),
            ids: BTreeMap::from([(0, ROOT)]),
            refs: BTreeMap::new(),
            templates: BTreeMap::new(),
            row_bytes: 0,
            next: 1,
            revision: 0,
            structure_revision: 0,
            removed_revision: 0,
            changes: Changes::default(),
            scans: std::cell::Cell::new(0),
            document_keys: BTreeMap::new(),
            mounts: 0,
            gone: None,
        }
    }

    /// Drop every node, because a batch stopped part way and what is here is
    /// no state that the application was ever in. The tree is empty from then
    /// on, and a key that a view still holds names an empty comment.
    pub(crate) fn abandon(&mut self) {
        *self = Self::new();
        self.gone = Some(Box::new(Node::new(Kind::Comment, String::new())));
    }

    pub fn node(&self, key: Key) -> &Node {
        match (self.nodes.get(&key), &self.gone) {
            (Some(node), _) => node,
            (None, Some(gone)) => gone,
            (None, None) => panic!("key {key} names no node"),
        }
    }

    pub fn parent(&self, key: Key) -> Option<Key> {
        self.nodes.get(&key)?.parent
    }

    pub fn contains(&self, key: Key) -> bool {
        self.nodes.contains_key(&key)
    }

    /// The sibling after `key`, O(1).
    pub fn next_sibling(&self, key: Key) -> Option<Key> {
        let node = self.nodes.get(&key)?;
        self.node(node.parent?).children.next_after(node.slot)
    }

    /// The sibling before `key`, O(1).
    pub fn prev_sibling(&self, key: Key) -> Option<Key> {
        let node = self.nodes.get(&key)?;
        self.node(node.parent?).children.prev_before(node.slot)
    }

    pub fn reference(&self, id: u32) -> Option<Key> {
        self.refs.get(&id).copied()
    }

    /// Bumped by every command that changed something.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The revision of the last change to any node's children. While it
    /// stays the same no node was created, removed or moved.
    pub fn structure_revision(&self) -> u64 {
        self.structure_revision
    }

    /// The revision of the last node removal anywhere. While it stays the
    /// same, every previously live `Key` is still in the tree.
    pub fn removed_revision(&self) -> u64 {
        self.removed_revision
    }

    /// Whether any child list changed since `structure_revision` returned
    /// `revision`: a node was created, removed or moved, or a list was
    /// cleared.
    pub fn structure_changed_since(&self, revision: u64) -> bool {
        self.structure_revision != revision
    }

    /// What changed since the last `take_changes`.
    pub fn changes(&self) -> &Changes {
        &self.changes
    }

    pub fn take_changes(&mut self) -> Changes {
        std::mem::take(&mut self.changes)
    }

    /// Whether any document-level key listeners are currently registered.
    pub fn has_document_keys(&self) -> bool {
        !self.document_keys.is_empty()
    }

    /// Active document-level key registrations for `event` (`"keydown"` or
    /// `"keyup"`), ordered most-recently-mounted first.
    pub fn document_key_listeners<'a>(
        &'a self,
        event: &'a str,
    ) -> impl Iterator<Item = (Key, u32, Listener)> + 'a {
        self.document_keys
            .values()
            .rev()
            .filter_map(move |(key, ev)| {
                if ev != event {
                    return None;
                }
                let (node, listener) = self.mounted_event(*key, event)?;
                (listener.kind == KEY_LISTENER_KIND
                    && (listener.policies & DOCUMENT_KEY_POLICY) != 0)
                    .then_some((*key, node, listener))
            })
    }

    pub fn event(&self, mut key: Key, name: &str) -> Option<(u32, Listener)> {
        loop {
            let node = self.nodes.get(&key)?;
            if let Some(&listener) = node.listeners.get(name) {
                let route = std::iter::successors(Some(key), |&key| self.node(key).parent)
                    .find_map(|key| self.node(key).id)?;
                return Some((route, listener));
            }
            key = node.parent?;
        }
    }

    pub fn mounted_event(&self, key: Key, name: &str) -> Option<(u32, Listener)> {
        let node = self.nodes.get(&key)?;
        let listener = *node.listeners.get(name)?;
        let route = std::iter::successors(Some(key), |&key| self.node(key).parent)
            .find_map(|key| self.node(key).id)?;
        Some((route, listener))
    }

    /// The kind of element that listens with this handler, and for what. The
    /// node of an event can be a row around it.
    pub fn listening(&self, node: u32, handler: u32) -> Option<(String, String)> {
        let mut inside = vec![self.key(node)?];
        while let Some(key) = inside.pop() {
            let node = self.node(key);
            let mut listeners = node.listeners.iter();
            let heard = listeners.find(|(_, listener)| listener.handler == handler);
            if let (Some((event, _)), Kind::Element(tag)) = (heard, &node.kind) {
                return Some((tag.clone(), event.clone()));
            }
            // What has an id of its own is a target of its own.
            let children = node.children.iter().rev();
            inside.extend(children.filter(|&&key| self.node(key).id.is_none()));
        }
        None
    }

    /// Take `value` as what the program knows the attribute to be. It is no
    /// change for the view, which shows the value already.
    pub(crate) fn assume_attr(&mut self, key: Key, name: &str, value: &str) {
        if let Some(node) = self.nodes.get_mut(&key) {
            node.set_attr(name.to_owned(), Some(value.to_owned()));
        }
    }

    pub fn caption(&self, key: Key) -> String {
        let node = self.node(key);
        let mut text = node.text.clone();
        for &child in &node.children {
            if matches!(self.node(child).kind, Kind::Text) {
                text.push_str(&self.node(child).text);
            }
        }
        text
    }

    /// The node a wire id names.
    pub fn key(&self, id: u32) -> Option<Key> {
        self.ids.get(&id).copied()
    }

    /// What a `REF` command names: a ref id, or else a node id.
    pub fn target(&self, id: u32) -> Option<Key> {
        self.refs.get(&id).or_else(|| self.ids.get(&id)).copied()
    }

    /// Child-slot lookups since the tree was made.
    pub fn scans(&self) -> u64 {
        self.scans.get()
    }

    /// How many nodes are live, the root included.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.len() == 1
    }

    /// The wire id of `key`, when it has one.
    pub fn id(&self, key: Key) -> Option<u32> {
        self.nodes.get(&key)?.id
    }

    fn get(&self, id: u32) -> Result<Key> {
        self.ids
            .get(&id)
            .copied()
            .ok_or_else(|| format!("unknown node {id}"))
    }

    /// The element that `id` names. Text and comments have no attributes,
    /// listeners or children.
    fn element(&self, id: u32) -> Result<Key> {
        let key = self.get(id)?;
        match self.node(key).kind {
            Kind::Element(_) => Ok(key),
            _ => Err(format!("node {id} is not an element")),
        }
    }

    fn node_mut(&mut self, key: Key) -> &mut Node {
        self.nodes.get_mut(&key).unwrap()
    }

    fn bump(&mut self) -> u64 {
        self.revision += 1;
        self.revision
    }

    /// Record that `key` was created or its value changed.
    fn touch(&mut self, key: Key) {
        let revision = self.bump();
        self.node_mut(key).revision = revision;
        self.changes.changed.insert(key);
        self.stamp_ancestors(key, revision);
    }

    /// Record that `parent`'s children changed.
    fn restructure(&mut self, parent: Key) {
        self.structure_revision = self.bump();
        self.changes.structure.insert(parent);
        self.stamp_ancestors(parent, self.structure_revision);
    }

    /// Stamp `key` and its ancestors with `revision`, O(depth).
    fn stamp_ancestors(&mut self, key: Key, revision: u64) {
        let mut at = Some(key);
        while let Some(key) = at {
            let node = self.node_mut(key);
            node.subtree_revision = revision;
            at = node.parent;
        }
    }

    fn allocate(&mut self, node: Node) -> Key {
        let key = self.next;
        self.next += 1;
        self.nodes.insert(key, node);
        key
    }

    /// Refuse an id that names something already, or that is reserved. Nodes
    /// and references share one pool of ids.
    fn vacant(&self, id: u32) -> Result<()> {
        if id == event::PRIVATE_NODE {
            return Err(format!("node {id} is reserved"));
        }
        if self.ids.contains_key(&id) || self.refs.contains_key(&id) {
            return Err(format!("duplicate node {id}"));
        }
        Ok(())
    }

    fn register(&mut self, key: Key, id: u32) {
        self.node_mut(key).id = Some(id);
        self.ids.insert(id, key);
    }

    /// Add or replace a listener, and say whether it changed.
    fn listen(&mut self, key: Key, name: String, listener: Listener) -> bool {
        if listener.kind == KEY_LISTENER_KIND && listener.policies & DOCUMENT_KEY_POLICY != 0 {
            if !self.node(key).document.contains_key(&name) {
                self.mounts += 1;
                let mount = self.mounts;
                self.document_keys.insert(mount, (key, name.clone()));
                self.node_mut(key).document.insert(name.clone(), mount);
            }
        } else {
            self.release_document_key(key, &name);
        }
        self.node_mut(key).listeners.insert(name, listener) != Some(listener)
    }

    fn release_document_key(&mut self, key: Key, name: &str) {
        if let Some(mount) = self.node_mut(key).document.remove(name) {
            self.document_keys.remove(&mount);
        }
    }

    /// Release every document key registration of `key`.
    fn release_document_keys(&mut self, key: Key) {
        let Some(node) = self.nodes.get_mut(&key) else {
            return;
        };
        for mount in std::mem::take(&mut node.document).into_values() {
            self.document_keys.remove(&mount);
        }
    }

    /// Fail unless `parent` may take `nodes` more nodes that reach `depth`
    /// levels below the new child.
    fn admit(&self, parent: Key, nodes: usize, depth: usize) -> Result<()> {
        if self.nodes.len() + nodes > MAX_NODES {
            return Err(format!("the tree would have more than {MAX_NODES} nodes"));
        }
        let above = std::iter::successors(Some(parent), |&key| self.node(key).parent).count();
        if above + depth > MAX_DEPTH {
            return Err("node tree is nested too deeply".into());
        }
        Ok(())
    }

    /// Where a new node goes: last in `parent_id`, or before the node
    /// `before_id`, whose parent then counts. The engine leaves `parent_id`
    /// at 0 when it names a sibling. Nothing changes yet.
    fn placement(&self, parent_id: u32, before_id: u32) -> Result<(Key, Option<Key>)> {
        let parent = self.element(parent_id)?;
        if before_id == 0 {
            return Ok((parent, None));
        }
        let before = self.get(before_id)?;
        let parent = self.node(before).parent;
        Ok((parent.ok_or("the root has no siblings")?, Some(before)))
    }

    /// The slot of `child` in `parent`'s children: one lookup, counted as
    /// one `tree-scan` step.
    fn slot_in(&self, parent: Key, child: Key) -> Option<u32> {
        self.scans.set(self.scans.get() + 1);
        let node = self.nodes.get(&child)?;
        (node.parent == Some(parent) && self.node(parent).children.holds(node.slot, child))
            .then_some(node.slot)
    }

    /// Insert a detached `key` into `parent` before `before`, a child of
    /// `parent`, in O(1).
    fn adopt(&mut self, key: Key, parent: Key, before: Option<Key>) -> Result<()> {
        let anchor = match before {
            Some(before) => Some(
                self.slot_in(parent, before)
                    .ok_or("anchor is outside parent")?,
            ),
            None => None,
        };
        let slot = self.node_mut(parent).children.link(key, anchor);
        let node = self.node_mut(key);
        node.parent = Some(parent);
        node.slot = slot;
        Ok(())
    }

    /// Take `key` out of its parent in O(1), returning the parent.
    fn detach(&mut self, key: Key) -> Result<Key> {
        let parent = self.node(key).parent.ok_or("cannot detach root node")?;
        let slot = self
            .slot_in(parent, key)
            .ok_or("node is missing from its parent")?;
        self.node_mut(parent).children.unlink(slot);
        let node = self.node_mut(key);
        node.parent = None;
        node.slot = NIL;
        Ok(parent)
    }

    /// Drop a detached subtree with its ids, refs and index entries.
    fn forget(&mut self, key: Key) {
        let mut pending = vec![key];
        while let Some(key) = pending.pop() {
            let node = self.nodes.remove(&key).expect("forgotten nodes are live");
            if let Some(id) = node.id {
                self.ids.remove(&id);
            }
            for id in node.refs {
                if self.refs.get(&id) == Some(&key) {
                    self.refs.remove(&id);
                }
            }
            for mount in node.document.values() {
                self.document_keys.remove(mount);
            }
            if let Some(row) = &node.row {
                self.row_bytes -= row.template.bytes;
            }
            self.changes.changed.remove(&key);
            self.changes.structure.remove(&key);
            self.changes.moved.remove(&key);
            self.changes.removed.push(key);
            pending.extend(&node.children);
        }
        self.removed_revision = self.bump();
    }

    fn clear(&mut self, parent: Key) {
        let children = std::mem::take(&mut self.node_mut(parent).children);
        if children.is_empty() {
            return;
        }
        for &child in &children {
            self.forget(child);
        }
        self.restructure(parent);
    }

    fn instantiate(&mut self, reader: &mut Reader<'_>) -> Result<()> {
        let id = reader.u32()?;
        let parent = reader.u32()?;
        let before = reader.u32()?;
        let template_id = reader.u32()?;
        // Check everything first, so that a refused row leaves no trace.
        let (parent, before) = self.placement(parent, before)?;
        let template = self
            .templates
            .get(&template_id)
            .ok_or_else(|| format!("unknown template {template_id}"))?
            .clone();
        let fillings = template.fillings(reader)?;
        self.admit(parent, template.nodes.len(), template.depth)?;
        if self.row_bytes + template.bytes > MAX_ROW_BYTES {
            return Err(format!(
                "the rows would repeat more than {MAX_ROW_BYTES} bytes of templates"
            ));
        }
        self.vacant(id)?;
        let mut named = BTreeSet::from([id]);
        for filling in &fillings {
            if let Filling::Id(id) = *filling {
                self.vacant(id)?;
                if !named.insert(id) {
                    return Err(format!("duplicate node {id}"));
                }
            }
        }

        let revision = self.bump();
        let row = self.next;
        for (node, above) in &template.nodes {
            let mut node = node.clone();
            node.revision = revision;
            node.subtree_revision = revision;
            let key = self.allocate(node);
            self.changes.changed.insert(key);
            if key != row {
                let above = row + above;
                let slot = self.node_mut(above).children.link(key, None);
                let node = self.node_mut(key);
                node.parent = Some(above);
                node.slot = slot;
            }
        }
        self.register(row, id);
        let mut targets = Vec::with_capacity(template.holes.len());
        for (hole, filling) in template.holes.iter().zip(fillings) {
            let key = row + hole.at;
            targets.push(key);
            match (&hole.kind, filling) {
                (HoleKind::Text, Filling::Text(text)) => self.node_mut(key).text = text,
                (HoleKind::Attr(name) | HoleKind::Prop(name), Filling::Attr(value)) => {
                    self.node_mut(key).set_attr(name.clone(), value);
                }
                (HoleKind::Id, Filling::Id(id)) => self.register(key, id),
                (HoleKind::Ref, Filling::Id(id)) => {
                    self.refs.insert(id, key);
                    self.node_mut(key).refs.push(id);
                }
                (HoleKind::Event(name, listener), _) => {
                    self.listen(key, name.clone(), *listener);
                }
                _ => unreachable!("each hole was read as its kind"),
            }
        }
        self.row_bytes += template.bytes;
        self.node_mut(row).row = Some(Box::new(Row { template, targets }));
        self.adopt(row, parent, before)?;
        self.restructure(parent);
        Ok(())
    }

    /// Apply view commands, leaving host effects to the caller. A command
    /// that fails leaves the tree as it was.
    pub fn command(&mut self, opcode: u8, reader: &mut Reader<'_>) -> Result<bool> {
        match opcode {
            1 => self.instantiate(reader)?,
            2 | 3 | 22 => {
                let id = reader.u32()?;
                let index = reader.u8()? as usize;
                let row = self
                    .node(self.get(id)?)
                    .row
                    .as_ref()
                    .ok_or_else(|| format!("node {id} is not a row"))?;
                let key = *row.targets.get(index).ok_or("unknown row hole")?;
                let template = row.template.clone();
                let kind = &template.holes[index].kind;
                if !self.nodes.contains_key(&key) {
                    return Err("row hole node was removed".into());
                }
                let changed = match (opcode, kind) {
                    (2, HoleKind::Text) => {
                        let text = reader.str()?;
                        self.node_mut(key).set_text(text)
                    }
                    (3, HoleKind::Attr(name)) => {
                        let value = reader.presence()?;
                        if let Some(value) = &value {
                            check_value(name, value)?;
                        }
                        self.node_mut(key).set_attr(name.clone(), value)
                    }
                    (22, HoleKind::Prop(name)) => {
                        let value = reader.str()?;
                        check_value(name, &value)?;
                        self.node_mut(key).set_attr(name.clone(), Some(value))
                    }
                    _ => return Err("command does not match row hole".into()),
                };
                if changed {
                    self.touch(key);
                }
            }
            4 => {
                let key = self.get(reader.u32()?)?;
                let before_id = reader.u32()?;
                let before = (before_id != 0).then(|| self.get(before_id)).transpose()?;
                if before != Some(key) {
                    let parent = self.node(key).parent.ok_or("cannot detach root node")?;
                    if before.is_some_and(|before| self.node(before).parent != Some(parent)) {
                        return Err("anchor is outside parent".into());
                    }
                    let slot = self
                        .slot_in(parent, key)
                        .ok_or("node is missing from its parent")?;
                    // Moving a node before its own next sibling changes nothing.
                    if self.node(parent).children.next_after(slot) != before {
                        self.detach(key)?;
                        self.adopt(key, parent, before)?;
                        self.restructure(parent);
                        self.changes.moved.insert(key);
                    }
                }
            }
            5 => {
                let key = self.get(reader.u32()?)?;
                let parent = self.detach(key)?;
                self.forget(key);
                self.restructure(parent);
            }
            6 => {
                let parent = self.element(reader.u32()?)?;
                reader.u32()?; // The site whose rows these are.
                self.clear(parent);
            }
            7 => {
                let id = reader.u32()?;
                let len = reader.u32()? as usize;
                let template = Template::decode(reader.raw(len)?)?;
                // The rows of an earlier template with this id keep theirs.
                self.templates.insert(id, Rc::new(template));
            }
            8 | 10 | 26 => {
                let id = reader.u32()?;
                let parent = reader.u32()?;
                let before = reader.u32()?;
                let node = match opcode {
                    8 => {
                        let name = reader.element_name()?;
                        reader.container()?;
                        Node::new(Kind::Element(name), String::new())
                    }
                    10 => Node::new(Kind::Text, reader.str()?),
                    _ => Node::new(Kind::Comment, reader.str()?),
                };
                self.vacant(id)?;
                let (parent, before) = self.placement(parent, before)?;
                self.admit(parent, 1, 0)?;
                let key = self.allocate(node);
                self.register(key, id);
                self.adopt(key, parent, before)?;
                self.touch(key);
                self.restructure(parent);
            }
            9 => {
                let key = self.element(reader.u32()?)?;
                let name = reader.attribute_name()?;
                let value = reader.presence()?;
                if let Some(value) = &value {
                    check_value(&name, value)?;
                }
                if self.node_mut(key).set_attr(name, value) {
                    self.touch(key);
                }
            }
            11 => {
                let key = self.element(reader.u32()?)?;
                let handler = reader.u32()?;
                let (name, listener) = listener(reader, handler)?;
                if self.listen(key, name, listener) {
                    self.touch(key);
                }
            }
            12 => {
                let id = reader.u32()?;
                let key = self.get(id)?;
                let text = reader.str()?;
                if !matches!(self.node(key).kind, Kind::Text) {
                    return Err(format!("node {id} is not text"));
                }
                if self.node_mut(key).set_text(text) {
                    self.touch(key);
                }
            }
            21 => {
                let key = self.element(reader.u32()?)?;
                let name = property(reader.u8()?)?;
                let value = reader.str()?;
                check_value(&name, &value)?;
                if self.node_mut(key).set_attr(name, Some(value)) {
                    self.touch(key);
                }
            }
            23 => {
                let key = self.get(reader.u32()?)?;
                self.release_document_keys(key);
                // A row's root owns what its template elements registered.
                let targets = match &self.node(key).row {
                    Some(row) => row.targets.clone(),
                    None => Vec::new(),
                };
                for target in targets {
                    self.release_document_keys(target);
                }
            }
            38 => {
                let key = self.element(reader.u32()?)?;
                let name = reader.str()?;
                self.release_document_key(key, &name);
                if self.node_mut(key).listeners.remove(&name).is_some() {
                    self.touch(key);
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}

/// A tree as nested values keyed by wire id and position, never by
/// `Key`, so trees built by different command sequences compare equal
/// when they hold the same nodes. Templates and row hole metadata are left
/// out.
#[cfg(any(test, feature = "build"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Canonical {
    pub root: CanonicalNode,
    /// Each live ref and the child-index path from the root to its target.
    pub refs: BTreeMap<u32, Vec<usize>>,
}

#[cfg(any(test, feature = "build"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CanonicalNode {
    pub id: Option<u32>,
    /// `element:<tag>`, `text` or `comment`.
    pub kind: String,
    pub text: String,
    pub attrs: BTreeMap<String, String>,
    pub listeners: BTreeMap<String, Listener>,
    pub children: Vec<CanonicalNode>,
}

#[cfg(any(test, feature = "build"))]
impl Kind {
    pub fn canonical(&self) -> String {
        match self {
            Kind::Element(tag) => format!("element:{tag}"),
            Kind::Text => "text".into(),
            Kind::Comment => "comment".into(),
        }
    }
}

#[cfg(any(test, feature = "build"))]
impl Tree {
    pub fn canonical(&self) -> Canonical {
        fn walk(tree: &Tree, key: Key) -> CanonicalNode {
            let node = tree.node(key);
            CanonicalNode {
                id: node.id,
                kind: node.kind.canonical(),
                text: node.text.clone(),
                attrs: node.attrs.clone(),
                listeners: node.listeners.clone(),
                children: node
                    .children
                    .iter()
                    .map(|&child| walk(tree, child))
                    .collect(),
            }
        }
        Canonical {
            root: walk(self, ROOT),
            refs: self
                .refs
                .iter()
                .map(|(&id, &key)| (id, self.path(key)))
                .collect(),
        }
    }

    /// The child-index path from the root to a live node.
    pub fn path(&self, mut key: Key) -> Vec<usize> {
        let mut path = Vec::new();
        while let Some(parent) = self.node(key).parent {
            let index = self
                .node(parent)
                .children
                .iter()
                .position(|&child| child == key);
            path.push(index.expect("parent lists its child"));
            key = parent;
        }
        path.reverse();
        path
    }

    /// Check every structural invariant the commands maintain, naming the
    /// first one broken:
    ///
    /// - the root is live, has wire id 0 and no parent;
    /// - each child's parent points back, and each parent lists each of its
    ///   children exactly once;
    /// - each child list's links are consistent (`Children::check`), and
    ///   each child's slot holds it in its parent's list;
    /// - every node is reachable from the root exactly once (no cycles, no
    ///   shared children, no orphaned keys), and every key is below `next`;
    /// - `ids` and the nodes carrying ids are a bijection;
    /// - every ref targets a live node, which lists the ref, and every ref a
    ///   node lists points to it;
    /// - every row hole names either a removed node or a node inside its row;
    /// - no id names both a node and a ref;
    /// - each document key registration is listed by its live node, which
    ///   has the listener;
    /// - recorded changes name only live nodes, no revision is ahead of the
    ///   tree's, and each subtree revision covers the node and its children.
    pub fn check_invariants(&self) -> std::result::Result<(), String> {
        let root = self.nodes.get(&ROOT).ok_or("the root node is missing")?;
        if root.parent.is_some() || root.id != Some(0) || self.ids.get(&0) != Some(&ROOT) {
            return Err("the root must be wire id 0 with no parent".into());
        }
        for (&key, node) in &self.nodes {
            if key >= self.next {
                return Err(format!("key {key} is not below next {}", self.next));
            }
            for &child in &node.children {
                let Some(child_node) = self.nodes.get(&child) else {
                    return Err(format!("{key} lists removed child {child}"));
                };
                if child_node.parent != Some(key) {
                    return Err(format!(
                        "child {child} of {key} names parent {:?}",
                        child_node.parent
                    ));
                }
            }
            if let Some(parent) = node.parent {
                if !self.nodes.contains_key(&parent) {
                    return Err(format!("{key} names removed parent {parent}"));
                }
            } else if key != ROOT {
                return Err(format!("{key} is orphaned: it has no parent"));
            }
            node.children
                .check()
                .map_err(|error| format!("children of {key}: {error}"))?;
            if let Some(parent) = node.parent
                && !self.nodes[&parent].children.holds(node.slot, key)
            {
                return Err(format!("{key}'s slot {} in {parent} is stale", node.slot));
            }
            if node.revision > self.revision || node.subtree_revision > self.revision {
                return Err(format!("{key} is at a future revision"));
            }
            if node.subtree_revision < node.revision {
                return Err(format!("{key}'s subtree revision is older than its own"));
            }
            if let Some(child) = node
                .children
                .iter()
                .find(|child| self.nodes[child].subtree_revision > node.subtree_revision)
            {
                return Err(format!(
                    "{key}'s subtree revision is older than child {child}'s"
                ));
            }
        }

        let mut seen = BTreeSet::new();
        let mut pending = vec![(ROOT, 0)];
        while let Some((key, depth)) = pending.pop() {
            if !seen.insert(key) {
                return Err(format!("{key} is reachable twice: a cycle or shared child"));
            }
            if depth > MAX_DEPTH {
                return Err(format!("{key} is {depth} levels below the root"));
            }
            let children = self.nodes[&key].children.iter();
            pending.extend(children.map(|&child| (child, depth + 1)));
        }
        if seen.len() != self.nodes.len() {
            let orphans: Vec<_> = self
                .nodes
                .keys()
                .filter(|key| !seen.contains(key))
                .collect();
            return Err(format!("unreachable keys {orphans:?}"));
        }

        for (&id, &key) in &self.ids {
            if self.nodes.get(&key).and_then(|node| node.id) != Some(id) {
                return Err(format!("id {id} names {key}, which does not carry it"));
            }
        }
        let carried = self.nodes.values().filter(|node| node.id.is_some()).count();
        if carried != self.ids.len() {
            return Err(format!(
                "{carried} nodes carry ids but {} are registered",
                self.ids.len()
            ));
        }

        for (&id, &key) in &self.refs {
            let node = self
                .nodes
                .get(&key)
                .ok_or(format!("ref {id} targets removed node {key}"))?;
            if node.refs.iter().filter(|&&other| other == id).count() != 1 {
                return Err(format!("ref {id} is not listed once on its target {key}"));
            }
        }
        for (&key, node) in &self.nodes {
            for id in &node.refs {
                if self.refs.get(id) != Some(&key) {
                    return Err(format!("{key} lists ref {id}, which points elsewhere"));
                }
            }
        }

        if let Some(id) = self.refs.keys().find(|id| self.ids.contains_key(id)) {
            return Err(format!("{id} names both a node and a ref"));
        }

        let mut row_bytes = 0;
        for (&key, node) in &self.nodes {
            let Some(row) = &node.row else { continue };
            row_bytes += row.template.bytes;
            if row.targets.len() != row.template.holes.len() {
                return Err(format!("row {key} has another number of holes"));
            }
            for &hole in &row.targets {
                if !self.nodes.contains_key(&hole) {
                    continue;
                }
                let inside = std::iter::successors(Some(hole), |&key| self.nodes[&key].parent)
                    .any(|at| at == key);
                if !inside {
                    return Err(format!("row {key} has a hole at {hole}, outside the row"));
                }
            }
        }
        if row_bytes != self.row_bytes {
            return Err(format!(
                "rows repeat {row_bytes} bytes but {} are counted",
                self.row_bytes
            ));
        }

        for (mount, (key, event)) in &self.document_keys {
            if *mount > self.mounts {
                return Err(format!("document key mount {mount} is in the future"));
            }
            let Some(node) = self.nodes.get(key) else {
                return Err(format!(
                    "document key registration targets removed node {key}"
                ));
            };
            if node.document.get(event) != Some(mount) {
                return Err(format!("{key} does not list its registration for {event}"));
            }
            let Some(listener) = node.listeners.get(event) else {
                return Err(format!(
                    "document key registration ({key}, {event}) has no matching listener"
                ));
            };
            if listener.kind != KEY_LISTENER_KIND || (listener.policies & DOCUMENT_KEY_POLICY) == 0
            {
                return Err(format!(
                    "document key registration ({key}, {event}) is not a document key listener"
                ));
            }
        }
        let listed: usize = self.nodes.values().map(|node| node.document.len()).sum();
        if listed != self.document_keys.len() {
            return Err(format!(
                "nodes list {listed} document keys but {} are registered",
                self.document_keys.len()
            ));
        }

        let recorded = self
            .changes
            .changed
            .iter()
            .chain(&self.changes.structure)
            .chain(&self.changes.moved);
        if let Some(key) = recorded
            .into_iter()
            .find(|key| !self.nodes.contains_key(key))
        {
            return Err(format!("changes name removed node {key}"));
        }
        if self.structure_revision > self.revision {
            return Err("the structure revision is ahead of the tree".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader::put_str;

    fn ints(out: &mut Vec<u8>, words: &[u32]) {
        for word in words {
            out.extend_from_slice(&word.to_le_bytes());
        }
    }

    fn name(out: &mut Vec<u8>, text: &str) {
        out.push(0);
        put_str(out, "");
        put_str(out, text);
    }

    fn apply(tree: &mut Tree, bytes: &[u8]) {
        let mut reader = Reader::new(bytes);
        while !reader.done() {
            let opcode = reader.u8().unwrap();
            assert!(tree.command(opcode, &mut reader).unwrap());
        }
    }

    #[test]
    fn keeps_input_properties_and_policies_on_elements_and_template_holes() {
        let mut bytes = vec![8];
        ints(&mut bytes, &[1, 0, 0]);
        name(&mut bytes, "ui-asset-image");
        bytes.push(0);
        bytes.push(21);
        ints(&mut bytes, &[1]);
        bytes.push(3);
        put_str(&mut bytes, "source");
        bytes.push(11);
        ints(&mut bytes, &[1, 4]);
        put_str(&mut bytes, "pointerdown");
        bytes.push(3);
        ints(&mut bytes, &[4]);

        let mut template = vec![1];
        name(&mut template, "ui-asset-image");
        template.extend_from_slice(&[0, 0, 0, 2]);
        template.extend_from_slice(&[6, 0, 3]); // Top-level pointer zone property.
        template.extend_from_slice(&[3, 0, 8]); // Top-level pointer listener.
        put_str(&mut template, "pointermove");
        template.push(3);
        ints(&mut template, &[8]); // Latest move.
        bytes.push(7);
        ints(&mut bytes, &[9, template.len() as u32]);
        bytes.extend(template);
        bytes.push(1);
        ints(&mut bytes, &[2, 0, 0, 9]);
        put_str(&mut bytes, "clone");

        let mut tree = Tree::new();
        apply(&mut tree, &bytes);
        let element = tree.get(1).unwrap();
        let clone = tree.get(2).unwrap();
        assert!(tree.node(element).listens("pointerdown"));
        assert_eq!(tree.node(element).attr("pointer-zone"), Some("source"));
        assert_eq!(
            tree.mounted_event(element, "pointerdown")
                .unwrap()
                .1
                .policies,
            4
        );
        assert!(tree.node(clone).listens("pointermove"));
        assert_eq!(tree.node(clone).attr("pointer-zone"), Some("clone"));
        assert_eq!(
            tree.mounted_event(clone, "pointermove").unwrap().1.policies,
            8
        );
    }

    #[test]
    fn cloned_rows_keep_identity_and_route_their_handlers() {
        let mut template = vec![1];
        name(&mut template, "ui-button");
        template.extend_from_slice(&[0, 1]);
        name(&mut template, "enabled");
        put_str(&mut template, "true");
        template.extend_from_slice(&[1, 2]);
        put_str(&mut template, "");
        template.extend_from_slice(&[3, 1, 1, 0, 0, 3, 0, 2]);
        put_str(&mut template, "click");
        template.push(10);
        ints(&mut template, &[0]);
        template.extend_from_slice(&[5, 0]); // Reference to the row root.

        let mut bytes = vec![7];
        ints(&mut bytes, &[100, template.len() as u32]);
        bytes.extend(template);
        for (id, caption) in [(20, "first"), (21, "second")] {
            bytes.push(1);
            ints(&mut bytes, &[id, 0, 0, 100]);
            put_str(&mut bytes, caption);
            ints(&mut bytes, &[id + 100]);
        }
        bytes.push(4);
        ints(&mut bytes, &[21, 20]);
        let mut tree = Tree::new();
        apply(&mut tree, &bytes);

        let first = tree.get(20).unwrap();
        let second = tree.get(21).unwrap();
        assert_eq!(tree.node(ROOT).children, [second, first]);
        assert!(matches!(&tree.node(first).kind, Kind::Element(tag) if tag == "ui-button"));
        assert_eq!(tree.caption(second), "second");
        assert_eq!(tree.node(second).attr("enabled"), Some("true"));
        assert_eq!(tree.reference(121), Some(second));
        assert_eq!(
            tree.event(second, "click"),
            Some((
                21,
                Listener {
                    handler: 2,
                    kind: 10,
                    policies: 0
                }
            ))
        );

        let mut update = vec![2];
        ints(&mut update, &[21]);
        update.push(0);
        put_str(&mut update, "updated");
        update.push(5);
        ints(&mut update, &[20]);
        apply(&mut tree, &update);
        assert_eq!(tree.caption(second), "updated");
        assert_eq!(tree.node(ROOT).children, [second]);
        assert!(!tree.contains(first));
    }

    #[test]
    fn child_lists_link_reuse_slots_and_index_from_either_end() {
        let mut children = Children::default();
        let a = children.link(10, None);
        let c = children.link(30, None);
        let b = children.link(20, Some(c));
        children.link(5, Some(a));
        assert_eq!(children, [5, 10, 20, 30]);
        assert_eq!(children.as_slice(), [5, 10, 20, 30]);
        children.check().unwrap();
        children.unlink(b);
        assert_eq!(children.next_after(a), Some(30));
        assert!(!children.holds(b, 20));
        // The freed slot is reused, and the flat copy follows the change.
        assert_eq!(children.link(25, None), b);
        assert_eq!(children.as_slice(), [5, 10, 30, 25]);
        assert_eq!(
            children.iter().rev().copied().collect::<Vec<_>>(),
            [25, 30, 10, 5]
        );
        assert_eq!(
            (0..5).map(|i| children.get(i).copied()).collect::<Vec<_>>(),
            [Some(5), Some(10), Some(30), Some(25), None]
        );
        assert_eq!((children.first(), children.last()), (Some(&5), Some(&25)));
        children.check().unwrap();
        for at in [a, c, b] {
            children.unlink(at);
        }
        assert_eq!(children, [5]);
        children.check().unwrap();
    }

    #[test]
    fn removed_revision_ignores_inserts_and_tracks_removed_keys() {
        use crate::build::Commands;
        let mut tree = Tree::new();
        Commands::new()
            .element(1, 0, 0, "ui-vstack")
            .element(2, 1, 0, "ui-text")
            .element(3, 1, 0, "ui-text")
            .apply(&mut tree)
            .unwrap();
        let k2 = tree.key(2).unwrap();
        let rev0 = tree.removed_revision();
        assert_eq!(rev0, 0);
        assert!(tree.take_changes().removed.is_empty());

        // Reordering does not advance removed_revision.
        Commands::new().move_before(3, 2).apply(&mut tree).unwrap();
        assert_eq!(tree.removed_revision(), rev0);
        assert!(tree.take_changes().removed.is_empty());

        // Removing node 2 advances removed_revision and records k2.
        Commands::new().remove(2).apply(&mut tree).unwrap();
        assert!(tree.removed_revision() > rev0);
        assert_eq!(tree.take_changes().removed, vec![k2]);
    }

    #[test]
    fn tracks_document_key_listeners_in_mount_order_and_releases_on_opcode_23_or_removal() {
        use crate::build::Commands;
        let mut tree = Tree::new();
        assert!(!tree.has_document_keys());

        Commands::new()
            .element(1, 0, 0, "prim-box")
            .element(2, 1, 0, "prim-box")
            .element(3, 1, 0, "prim-box")
            .element(4, 1, 0, "prim-box")
            // Node 1: document keydown (handler 10, DOCUMENT = 16)
            .prop(1, 4, "pa----P1:k")
            .listen_with(1, 10, "keydown", KEY_LISTENER_KIND, DOCUMENT_KEY_POLICY)
            // Node 2: non-document element keydown (policies = 0) — must not enter document_keys.
            .prop(2, 4, "pa-----5:Enter")
            .listen_with(2, 20, "keydown", KEY_LISTENER_KIND, 0)
            // Node 3: document keydown with STOP + DOCUMENT (18) and document keyup (16).
            .prop(3, 4, "pa-----6:Escape")
            .listen_with(3, 30, "keydown", KEY_LISTENER_KIND, DOCUMENT_KEY_POLICY | 2)
            .prop(3, 5, "ka-----2:F5")
            .listen_with(3, 31, "keyup", KEY_LISTENER_KIND, DOCUMENT_KEY_POLICY)
            // Node 4: document keydown mounted last (handler 40).
            .prop(4, 4, "pa----P1:s")
            .listen_with(4, 40, "keydown", KEY_LISTENER_KIND, DOCUMENT_KEY_POLICY)
            .apply(&mut tree)
            .unwrap();
        tree.check_invariants().unwrap();
        assert!(tree.has_document_keys());

        // Most-recently-mounted order: 4 -> 3 -> 1 (node 2 is element-level only).
        let down: Vec<(u32, u32)> = tree
            .document_key_listeners("keydown")
            .map(|(_, node, l)| (node, l.handler))
            .collect();
        assert_eq!(down, vec![(4, 40), (3, 30), (1, 10)]);
        let up: Vec<(u32, u32)> = tree
            .document_key_listeners("keyup")
            .map(|(_, node, l)| (node, l.handler))
            .collect();
        assert_eq!(up, vec![(3, 31)]);

        // Opcode 23 releases node 3's document registrations (both keydown & keyup).
        let mut release = vec![23];
        ints(&mut release, &[3]);
        apply(&mut tree, &release);
        tree.check_invariants().unwrap();
        let down: Vec<(u32, u32)> = tree
            .document_key_listeners("keydown")
            .map(|(_, node, l)| (node, l.handler))
            .collect();
        assert_eq!(down, vec![(4, 40), (1, 10)]);
        assert_eq!(tree.document_key_listeners("keyup").count(), 0);

        // It names a node before that is removed, never one that is gone.
        let refused = tree.command(23, &mut Reader::new(&[231, 3, 0, 0]));
        assert_eq!(refused, Err("unknown node 999".into()));

        // Replacing a document listener with a non-document one drops its registration.
        Commands::new()
            .listen_with(4, 41, "keydown", KEY_LISTENER_KIND, 0)
            .apply(&mut tree)
            .unwrap();
        tree.check_invariants().unwrap();
        let down: Vec<(u32, u32)> = tree
            .document_key_listeners("keydown")
            .map(|(_, node, l)| (node, l.handler))
            .collect();
        assert_eq!(down, vec![(1, 10)]);

        // Removing node 1 via opcode 5 cleans up its registration even without opcode 23.
        Commands::new().remove(1).apply(&mut tree).unwrap();
        tree.check_invariants().unwrap();
        assert!(!tree.has_document_keys());
    }

    /// A small command that repeats a large template can't fill the memory.
    #[test]
    fn rows_end_at_the_limits_of_the_tree() {
        use crate::build::Commands;
        let mut tree = Tree::new();
        assert!(tree.admit(ROOT, MAX_NODES - 1, 0).is_ok());
        assert!(tree.admit(ROOT, MAX_NODES, 0).is_err());

        let template = [2, 1, 0, 0, 0, b'x', 0];
        let row = |id| {
            let mut commands = Commands::new();
            commands.instantiate(id, 0, 0, 1, &[]);
            commands
        };
        let mut define = Commands::new();
        define.template(1, &template).apply(&mut tree).unwrap();
        row(1).apply(&mut tree).unwrap();
        assert_eq!(tree.row_bytes, template.len());
        tree.row_bytes = MAX_ROW_BYTES - template.len();
        row(2).apply(&mut tree).unwrap();
        assert!(row(3).apply(&mut tree).is_err());
        assert!(tree.key(3).is_none());
        // A row that goes makes room for another.
        Commands::new().remove(2).apply(&mut tree).unwrap();
        row(3).apply(&mut tree).unwrap();
    }
}
