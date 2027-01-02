//! Random commands against a tree that is too simple to be wrong, and
//! damaged commands against nothing but the promise to refuse them.
//!
//! Every run uses the same seeds. `ROC_GUI_WIRE_SOAK=<seconds>` goes on with
//! further seeds for that long.

mod support;

use roc_gui_wire::batch;
use roc_gui_wire::boot::Declarations;
use roc_gui_wire::build::{Commands, HoleSpec, HoleValue, TemplateNode, TemplateSpec};
use roc_gui_wire::keymap;
use roc_gui_wire::tree::{Canonical, CanonicalNode, Key, Listener, ROOT, Tree};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};
use support::{Counting, Random, allocated};

#[global_allocator]
static ALLOCATOR: Counting = Counting;

const TAGS: &[&str] = &["gui-row", "gui-column", "gui-text"];
const ATTRS: &[&str] = &["label", "gap", "title"];
const WORDS: &[&str] = &["", "a", "b", "é", "a longer word"];
/// Listeners that the protocol allows: event, kind and policies.
const LISTENERS: &[(&str, u8, u32)] = &[
    ("click", 10, 0),
    ("click", 10, 3),
    ("input", 1, 64),
    ("change", 5, 0),
    ("drop", 2, 0),
    ("size", 7, 8),
    ("seen", 8, 40),
    ("scroll", 6, 8),
    ("pointerdown", 3, 4),
    ("paste", 9, 1),
    ("press", 0, 0),
    ("keydown", 4, 16),
    ("keydown", 4, 0),
    ("keyup", 4, 18),
];
/// Property values that mean something: number, attribute and value.
const PROPS: &[(u8, &str, &str)] = &[
    (1, "value", "typed"),
    (1, "value", ""),
    (2, "checked", "true"),
    (2, "checked", "false"),
    (3, "pointer-zone", "zone"),
    (4, "keymap-down", "pa-----1:aa*"),
    (5, "keymap-up", ""),
];

/// The tree as plain records, found by searching.
#[derive(Default)]
struct Model {
    nodes: BTreeMap<usize, Record>,
    made: usize,
    templates: BTreeMap<u32, TemplateSpec>,
}

#[derive(Clone)]
struct Record {
    node: CanonicalNode,
    parent: usize,
    children: Vec<usize>,
    refs: Vec<u32>,
    row: Option<(TemplateSpec, Vec<usize>)>,
}

impl Model {
    fn new() -> Self {
        let mut model = Self::default();
        model.add("element:", "", 0, 0);
        model.nodes.get_mut(&0).unwrap().node.id = Some(0);
        model
    }

    /// Add a node as child number `at` of `parent`.
    fn add(&mut self, kind: &str, text: &str, parent: usize, at: usize) -> usize {
        let key = self.made;
        self.made += 1;
        let node = CanonicalNode {
            id: None,
            kind: kind.into(),
            text: text.into(),
            attrs: BTreeMap::new(),
            listeners: BTreeMap::new(),
            children: Vec::new(),
        };
        let record = Record {
            node,
            parent,
            children: Vec::new(),
            refs: Vec::new(),
            row: None,
        };
        self.nodes.insert(key, record);
        if key != 0 {
            self.at(parent).children.insert(at, key);
        }
        key
    }

    fn at(&mut self, key: usize) -> &mut Record {
        self.nodes.get_mut(&key).unwrap()
    }

    fn place(&self, key: usize) -> usize {
        let siblings = &self.nodes[&self.nodes[&key].parent].children;
        siblings.iter().position(|&other| other == key).unwrap()
    }

    fn remove(&mut self, key: usize) {
        let place = self.place(key);
        let parent = self.nodes[&key].parent;
        self.at(parent).children.remove(place);
        self.drop_below(key);
    }

    fn drop_below(&mut self, key: usize) {
        for child in self.nodes.remove(&key).unwrap().children {
            self.drop_below(child);
        }
    }

    /// The nodes that have an id, and fit.
    fn named(&self, fits: impl Fn(&Record) -> bool) -> Vec<(u32, usize)> {
        let all = self.nodes.iter();
        all.filter(|(_, record)| fits(record))
            .filter_map(|(&key, record)| Some((record.node.id?, key)))
            .collect()
    }

    fn taken(&self) -> BTreeSet<u32> {
        let all = self.nodes.values();
        all.flat_map(|record| {
            record
                .node
                .id
                .into_iter()
                .chain(record.refs.iter().copied())
        })
        .collect()
    }

    fn canonical(&self) -> Canonical {
        fn walk(model: &Model, key: usize) -> CanonicalNode {
            let record = &model.nodes[&key];
            let mut node = record.node.clone();
            node.children = record.children.iter().map(|&at| walk(model, at)).collect();
            node
        }
        let mut refs = BTreeMap::new();
        for (&key, record) in &self.nodes {
            for &id in &record.refs {
                let mut path = Vec::new();
                let mut at = key;
                while at != 0 {
                    path.insert(0, self.place(at));
                    at = self.nodes[&at].parent;
                }
                refs.insert(id, path);
            }
        }
        Canonical {
            root: walk(self, 0),
            refs,
        }
    }
}

fn is_element(record: &Record) -> bool {
    record.node.kind.starts_with("element:")
}

fn free_id(random: &mut Random, taken: &mut BTreeSet<u32>) -> u32 {
    loop {
        // Few ids, so that each is used again and again.
        let id = 1 + random.below(taken.len() * 2 + 8) as u32;
        if taken.insert(id) {
            return id;
        }
    }
}

fn template(random: &mut Random) -> TemplateSpec {
    fn node(random: &mut Random, depth: usize) -> TemplateNode {
        match random.below(if depth == 0 { 8 } else { 5 }) {
            0 => TemplateNode::Text((*random.pick(WORDS)).into()),
            1 => TemplateNode::Comment((*random.pick(WORDS)).into()),
            _ => TemplateNode::Element {
                tag: (*random.pick(TAGS)).into(),
                attrs: (0..random.below(3))
                    .map(|_| ((*random.pick(ATTRS)).into(), (*random.pick(WORDS)).into()))
                    .collect(),
                children: match depth {
                    3 => Vec::new(),
                    _ => (0..random.below(4))
                        .map(|_| node(random, depth + 1))
                        .collect(),
                },
            },
        }
    }
    fn places(node: &TemplateNode, path: &[u8], out: &mut Vec<(Vec<u8>, u8)>) {
        let kind = match node {
            TemplateNode::Element { children, .. } => {
                for (at, child) in children.iter().enumerate() {
                    places(child, &[path, &[at as u8]].concat(), out);
                }
                0
            }
            TemplateNode::Text(_) => 1,
            TemplateNode::Comment(_) => 2,
        };
        out.push((path.to_vec(), kind));
    }
    let root = node(random, 0);
    let mut all = Vec::new();
    places(&root, &[], &mut all);
    let mut holes = Vec::new();
    let mut bound = BTreeSet::new();
    for _ in 0..random.below(7) {
        let (path, kind) = random.pick(&all).clone();
        let hole = match (kind, random.below(4)) {
            (0, 0) => HoleSpec::Attr((*random.pick(ATTRS)).into()),
            (0, 1) => HoleSpec::Ref,
            (0, 2) => HoleSpec::Prop(random.pick(PROPS).0),
            (0, _) => {
                let &(name, kind, policies) = random.pick(LISTENERS);
                HoleSpec::Event {
                    handler: random.below(256) as u8,
                    name: name.into(),
                    kind,
                    policies,
                }
            }
            // One node takes one id, and the root has the row's.
            (1, 0 | 1) if !path.is_empty() && bound.insert(path.clone()) => HoleSpec::Id,
            (1, _) => HoleSpec::Text,
            _ => continue,
        };
        holes.push((hole, path));
    }
    TemplateSpec { root, holes }
}

fn prop(random: &mut Random, id: u8) -> (&'static str, &'static str) {
    let of: Vec<_> = PROPS.iter().filter(|prop| prop.0 == id).collect();
    let (_, name, value) = random.pick(&of);
    (name, value)
}

fn word(random: &mut Random) -> String {
    (*random.pick(WORDS)).into()
}

/// Copy `spec` into the model below `parent`, and fill its holes.
fn copy(
    model: &mut Model,
    random: &mut Random,
    spec: &TemplateSpec,
    (id, parent, at): (u32, usize, usize),
    taken: &mut BTreeSet<u32>,
) -> Vec<HoleValue> {
    fn build(model: &mut Model, node: &TemplateNode, parent: usize, at: usize) -> usize {
        match node {
            TemplateNode::Text(text) => model.add("text", text, parent, at),
            TemplateNode::Comment(text) => model.add("comment", text, parent, at),
            TemplateNode::Element {
                tag,
                attrs,
                children,
            } => {
                let key = model.add(&format!("element:{tag}"), "", parent, at);
                model.at(key).node.attrs = attrs.iter().cloned().collect();
                for (at, child) in children.iter().enumerate() {
                    build(model, child, key, at);
                }
                key
            }
        }
    }
    let row = build(model, &spec.root, parent, at);
    model.at(row).node.id = Some(id);
    let mut values = Vec::new();
    let mut targets = Vec::new();
    for (hole, path) in &spec.holes {
        let key = path
            .iter()
            .fold(row, |key, &at| model.nodes[&key].children[at as usize]);
        targets.push(key);
        values.push(match hole {
            HoleSpec::Text => {
                let text = word(random);
                model.at(key).node.text = text.clone();
                HoleValue::Text(text)
            }
            HoleSpec::Attr(name) => {
                let value = random.chance(70).then(|| word(random));
                set(model, key, name, value.as_deref());
                HoleValue::Attr(value)
            }
            HoleSpec::Prop(id) => {
                let (name, value) = prop(random, *id);
                set(model, key, name, Some(value));
                HoleValue::Prop(value.into())
            }
            HoleSpec::Id => {
                let id = free_id(random, taken);
                model.at(key).node.id = Some(id);
                HoleValue::Id(id)
            }
            HoleSpec::Ref => {
                let id = free_id(random, taken);
                model.at(key).refs.push(id);
                HoleValue::Ref(id)
            }
            HoleSpec::Event {
                handler,
                name,
                kind,
                policies,
            } => {
                let listener = Listener {
                    handler: (*handler).into(),
                    kind: *kind,
                    policies: *policies,
                };
                let listeners = &mut model.at(key).node.listeners;
                listeners.insert(name.clone(), listener);
                HoleValue::Event
            }
        });
    }
    model.at(row).row = Some((spec.clone(), targets));
    values
}

fn set(model: &mut Model, key: usize, name: &str, value: Option<&str>) {
    let attrs = &mut model.at(key).node.attrs;
    match value {
        Some(value) => attrs.insert(name.into(), value.into()),
        None => attrs.remove(name),
    };
}

/// Write one random command that is valid, and do the same to the model.
fn step(model: &mut Model, random: &mut Random, out: &mut Commands) {
    let elements = model.named(is_element);
    let texts = model.named(|record| record.node.kind == "text");
    let others: Vec<_> = model.named(|_| true).into_iter().skip(1).collect();
    let mut taken = model.taken();
    // A new node goes last or before a sibling, whose parent then counts.
    let place = |random: &mut Random, model: &Model| {
        if random.chance(50) && !others.is_empty() {
            let &(before, key) = random.pick(&others);
            let parent = model.nodes[&key].parent;
            // The engine writes 0 when the parent does not count.
            (0, before, parent, model.place(key))
        } else {
            let &(id, key) = random.pick(&elements);
            (id, 0, key, model.nodes[&key].children.len())
        }
    };
    match random.below(20) {
        0..=2 => {
            let (parent, before, key, at) = place(random, model);
            let id = free_id(random, &mut taken);
            let tag = *random.pick(TAGS);
            out.element(id, parent, before, tag);
            let made = model.add(&format!("element:{tag}"), "", key, at);
            model.at(made).node.id = Some(id);
        }
        3 => {
            let (parent, before, key, at) = place(random, model);
            let id = free_id(random, &mut taken);
            let text = word(random);
            out.text(id, parent, before, &text);
            let made = model.add("text", &text, key, at);
            model.at(made).node.id = Some(id);
        }
        4 => {
            let (parent, before, key, at) = place(random, model);
            let id = free_id(random, &mut taken);
            out.comment(id, parent, before, "note");
            let made = model.add("comment", "note", key, at);
            model.at(made).node.id = Some(id);
        }
        5 | 6 => {
            let &(id, key) = random.pick(&elements);
            let name = *random.pick(ATTRS);
            let value = random.chance(70).then(|| word(random));
            out.attr(id, name, value.as_deref());
            set(model, key, name, value.as_deref());
        }
        7 => {
            let &(id, key) = random.pick(&elements);
            let number = random.pick(PROPS).0;
            let (name, value) = prop(random, number);
            out.prop(id, number, value);
            set(model, key, name, Some(value));
        }
        8 => {
            let &(id, key) = random.pick(&elements);
            let &(name, kind, policies) = random.pick(LISTENERS);
            let handler = random.next() as u32;
            out.listen_with(id, handler, name, kind, policies);
            let listener = Listener {
                handler,
                kind,
                policies,
            };
            model.at(key).node.listeners.insert(name.into(), listener);
        }
        9 => {
            let &(id, key) = random.pick(&elements);
            let name = random.pick(LISTENERS).0;
            out.unlisten(id, name);
            model.at(key).node.listeners.remove(name);
        }
        10 if !texts.is_empty() => {
            let &(id, key) = random.pick(&texts);
            let text = word(random);
            out.set_text(id, &text);
            model.at(key).node.text = text;
        }
        11 | 12 if !others.is_empty() => {
            let &(id, key) = random.pick(&others);
            let parent = model.nodes[&key].parent;
            let beside: Vec<_> = others
                .iter()
                .filter(|(_, other)| model.nodes[other].parent == parent)
                .collect();
            let old = model.place(key);
            if random.chance(30) {
                out.move_before(id, 0);
                let siblings = &mut model.at(parent).children;
                siblings.remove(old);
                siblings.push(key);
            } else {
                let &&(before, other) = random.pick(&beside);
                out.move_before(id, before);
                if other != key {
                    model.at(parent).children.remove(old);
                    let at = model.place(other);
                    model.at(parent).children.insert(at, key);
                }
            }
        }
        13 if !others.is_empty() => {
            let &(id, key) = random.pick(&others);
            out.remove(id);
            model.remove(key);
        }
        14 if random.chance(20) => {
            let &(id, key) = random.pick(&elements);
            out.clear(id);
            for child in std::mem::take(&mut model.at(key).children) {
                model.drop_below(child);
            }
        }
        15 => {
            let id = random.below(4) as u32;
            let spec = template(random);
            out.template(id, &spec.encode());
            model.templates.insert(id, spec);
        }
        16 | 17 if !model.templates.is_empty() => {
            let numbers: Vec<_> = model.templates.keys().copied().collect();
            let number = *random.pick(&numbers);
            let spec = model.templates[&number].clone();
            let (parent, before, key, at) = place(random, model);
            let id = free_id(random, &mut taken);
            let values = copy(model, random, &spec, (id, key, at), &mut taken);
            out.instantiate(id, parent, before, number, &values);
        }
        _ => {
            let rows = model.named(|record| record.row.is_some());
            if rows.is_empty() {
                return;
            }
            let &(id, row) = random.pick(&rows);
            let (spec, targets) = model.nodes[&row].row.clone().unwrap();
            if targets.is_empty() {
                return;
            }
            let at = random.below(targets.len());
            // A part's placeholder can be removed before its row.
            if !model.nodes.contains_key(&targets[at]) {
                return;
            }
            let (hole, number) = (&spec.holes[at].0, at as u8);
            match hole {
                HoleSpec::Text => {
                    let text = word(random);
                    out.hole_text(id, number, &text);
                    model.at(targets[at]).node.text = text;
                }
                HoleSpec::Attr(name) => {
                    let value = random.chance(70).then(|| word(random));
                    out.hole_attr(id, number, value.as_deref());
                    set(model, targets[at], name, value.as_deref());
                }
                HoleSpec::Prop(prop_id) => {
                    let (name, value) = prop(random, *prop_id);
                    out.hole_prop(id, number, value);
                    set(model, targets[at], name, Some(value));
                }
                _ => {}
            }
        }
    }
}

type Seen = BTreeMap<Key, (CanonicalNode, Vec<Key>)>;

/// Each node by its key, without what is below it.
fn shallow(tree: &Tree) -> Seen {
    let mut out = Seen::new();
    let mut pending = vec![(ROOT, tree.canonical().root)];
    while let Some((key, mut node)) = pending.pop() {
        let keys = tree.node(key).children.to_vec();
        pending.extend(keys.iter().copied().zip(std::mem::take(&mut node.children)));
        out.insert(key, (node, keys));
    }
    out
}

/// The view redraws what `take_changes` names, so it must name all of it.
fn check_changes(tree: &mut Tree, before: &Seen, after: &Seen) {
    let changes = tree.take_changes();
    for (key, (node, keys)) in after {
        let old = before.get(key);
        if old.map(|old| &old.0) != Some(node) {
            assert!(changes.changed.contains(key), "{key} changed in silence");
        }
        if old.is_some_and(|old| old.1 != *keys) {
            assert!(changes.structure.contains(key), "{key} has other children");
        }
    }
    let mut named = changes.changed.iter().chain(&changes.structure);
    assert!(named.all(|key| after.contains_key(key)));
    let gone: BTreeSet<_> = changes.removed.iter().copied().collect();
    assert_eq!(gone.len(), changes.removed.len());
    assert!(gone.iter().all(|key| !after.contains_key(key)));
    let missing = before.keys().filter(|key| !after.contains_key(key));
    assert!(missing.into_iter().all(|key| gone.contains(key)));
}

/// Random batches, each of which must leave the tree as the model has it.
/// Answers the batches.
fn agree(seed: u64, batches: usize) -> Vec<Vec<u8>> {
    let mut random = Random::new(seed);
    let mut model = Model::new();
    let mut tree = Tree::new();
    let mut before = shallow(&tree);
    let mut out = Vec::new();
    for number in 0..batches {
        let mut commands = Commands::new();
        // Small batches are the common ones, and large ones reach further.
        let most = if random.chance(20) { 60 } else { 6 };
        for _ in 0..random.below(most) {
            step(&mut model, &mut random, &mut commands);
        }
        let bytes = [&[0], commands.bytes()].concat();
        batch::apply(&mut tree, &bytes)
            .unwrap_or_else(|error| panic!("seed {seed}, batch {number}: {error}"));
        tree.check_invariants()
            .unwrap_or_else(|error| panic!("seed {seed}, batch {number}: {error}"));
        assert_eq!(
            tree.canonical(),
            model.canonical(),
            "seed {seed}, batch {number}"
        );
        let after = shallow(&tree);
        check_changes(&mut tree, &before, &after);
        before = after;
        out.push(bytes);
    }
    out
}

fn damage(random: &mut Random, bytes: &mut Vec<u8>, other: &[u8]) {
    for _ in 0..1 + random.below(3) {
        if bytes.is_empty() {
            return;
        }
        let at = random.below(bytes.len());
        match random.below(6) {
            0 => bytes.truncate(at),
            1 => bytes[at] = random.next() as u8,
            2 => bytes[at] ^= 1 << random.below(8),
            3 => {
                // A count that claims far more than there is.
                let claim = *random.pick(&[u32::MAX, 0x7fff_ffff, 0x0001_0000, 255]);
                let end = bytes.len().min(at + 4);
                bytes[at..end].copy_from_slice(&claim.to_le_bytes()[..end - at]);
            }
            4 => {
                bytes.remove(at);
            }
            _ => {
                let from = random.below(other.len().max(1)).min(other.len());
                let some = &other[from..other.len().min(from + random.below(40))];
                bytes.splice(at..at, some.iter().copied());
            }
        }
    }
}

/// Damaged batches on a tree with rows in it. Answers how many were refused.
fn refuse(seed: u64, batches: &[Vec<u8>]) -> u64 {
    let mut random = Random::new(!seed);
    let mut tree = Tree::new();
    let mut refused = 0;
    for (number, batch) in batches.iter().enumerate() {
        let mut bytes = batch.clone();
        if random.chance(60) {
            let other = random.pick(batches).clone();
            damage(&mut random, &mut bytes, &other);
        }
        let work = || batch::apply(&mut tree, &bytes);
        let (result, _, allocated) = allocated(work);
        refused += u64::from(result.is_err());
        if let Err(error) = result {
            assert!(!error.is_empty() && error.len() < 4096 + 16 * bytes.len());
        }
        // Each row copies at most a template, which came as bytes too.
        let limit = 1 << 22;
        assert!(
            allocated < limit,
            "seed {seed}, batch {number}: {allocated}"
        );
        tree.check_invariants()
            .unwrap_or_else(|error| panic!("seed {seed}, damaged {number}: {error}"));
    }
    refused
}

/// Every place of a batch where a count can be, made to claim too much.
#[test]
fn a_count_beyond_the_bytes_allocates_nothing_for_it() {
    let batches = agree(7, 30);
    let whole = batches.iter().max_by_key(|batch| batch.len()).unwrap();
    for at in 1..whole.len().saturating_sub(4) {
        for claim in [u32::MAX, 0x7fff_ffff, 0x00ff_ffff] {
            let mut bytes = whole.clone();
            bytes[at..at + 4].copy_from_slice(&claim.to_le_bytes());
            let mut tree = Tree::new();
            let (_, _, used) = allocated(|| batch::apply(&mut tree, &bytes));
            assert!(used < (1 << 20) + 64 * whole.len() as u64, "{used} at {at}");
            tree.check_invariants().unwrap();
        }
    }
    // Handles, strings and names of a transition.
    let claims: [&[u8]; 4] = [
        &[0, 33, 1, 0, 255, 255, 255, 255, 0, 0, 0, 0, 0, 0, 0, 0],
        &[0, 37, 255, 255, 255, 255, b'x'],
        &[1, 24, 255, 255, 255, 255, 0, 0, 0, 0],
        &[0, 7, 0, 0, 0, 0, 255, 255, 255, 255],
    ];
    for bytes in claims {
        let mut tree = Tree::new();
        let (result, _, used) = allocated(|| batch::apply(&mut tree, bytes));
        assert!(result.is_err() && used < 4096);
    }
}

/// Sections and keymaps with random damage are refused or make sense.
fn other_decoders(seed: u64) {
    let mut random = Random::new(seed ^ 0x5eed);
    let sections: [(u8, &[u8]); 7] = [
        (2, &[1, 0, 0, 0, 1, 0, 0, 0, b'k']),
        (6, &[1, 0, 0, 0, 1, 0, 0, 0, b'm']),
        (10, &[7, 0]),
        (11, &[0; 4]),
        (12, &[1, 0, 0, 0, 1, 0, 0, 0, b'E']),
        (
            14,
            &[
                1, 0, 0, 0, 0, 0, 1, 0, 0, 0, b'd', 1, 0, 0, 0, 1, 0, 0, 0, b'/', 0, 0, 0, 0,
            ],
        ),
        (16, b"com.example.a"),
    ];
    let mut whole = Vec::new();
    for (tag, body) in sections {
        whole.push(tag);
        whole.extend((body.len() as u32).to_le_bytes());
        whole.extend(body);
    }
    Declarations::decode(&whole).unwrap();
    let mut bytes = whole.clone();
    damage(&mut random, &mut bytes, &whole);
    let (_, _, used) = allocated(|| Declarations::decode(&bytes));
    assert!(used < 1 << 16, "seed {seed}: {used}");

    let mut map = b"pa----P1:lkoC-S--6:Escapepa-----2:\xc3\xa9a*".to_vec();
    let copy = map.clone();
    damage(&mut random, &mut map, &copy);
    let text = String::from_utf8_lossy(&map);
    let (entries, _, used) = allocated(|| keymap::decode(&text));
    assert!(used < 1 << 14);
    if let Ok(entries) = entries {
        assert!(entries.len() <= text.len());
    }
}

fn run(seed: u64) -> (usize, u64) {
    let batches = agree(seed, 40);
    let refused = refuse(seed, &batches);
    other_decoders(seed);
    (batches.len(), refused)
}

#[test]
fn random_batches_agree_with_the_model_and_damaged_ones_are_refused() {
    let mut refused = 0;
    for seed in 0..150 {
        refused += run(seed).1;
    }
    // The damage must be such that it is found, and not all at once.
    assert!((1500..5900).contains(&refused), "{refused}");
}

#[test]
fn a_soak_goes_on_with_further_seeds() {
    let Ok(seconds) = std::env::var("ROC_GUI_WIRE_SOAK") else {
        return;
    };
    let length = Duration::from_secs(seconds.parse().expect("a number of seconds"));
    let first: u64 =
        std::env::var("ROC_GUI_WIRE_SEED").map_or(1_000_000, |seed| seed.parse().expect("a seed"));
    let started = Instant::now();
    let (mut seed, mut batches, mut refused) = (first, 0, 0);
    while started.elapsed() < length {
        let (some, few) = run(seed);
        batches += some;
        refused += few;
        seed += 1;
    }
    println!(
        "{} seeds from {first}: {batches} batches agree, and {refused} of as many damaged ones are refused",
        seed - first
    );
}
