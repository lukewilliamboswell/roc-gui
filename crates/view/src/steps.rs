//! The steps that drive an application. The `gui` tool parses and judges
//! specifications, and sends the host one step to a line.
//!
//! Fields are separated by tabs, and `\\`, `\t` and `\n` stand for a
//! backslash, a tab and a line break. A line may start with the place in the
//! specification that it came from, as `12:5`. A locator is pairs of a role
//! and a name, the outermost first. A role takes `*` for any name, and `#2`
//! for the second of several.

use crate::semantics::{self, Closed};
use crate::vocabulary;
use gpui::{Keystroke, OperatingSystem};
use roc_gui_wire::tree::{Key, Kind, ROOT, Tree};

/// What `secondary-` means in a keystroke.
const OS: OperatingSystem = if cfg!(target_os = "macos") {
    OperatingSystem::Mac
} else if cfg!(target_os = "windows") {
    OperatingSystem::Windows
} else {
    OperatingSystem::Linux
};

/// Everything that the steps say.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Script {
    pub spec: Option<Spec>,
    /// What the application finds in local storage when it starts.
    pub storage: Vec<(String, String)>,
    /// What worker jobs may reach outside of the application: `tcp`, `cmd`.
    pub live: Vec<String>,
    pub steps: Vec<Line>,
}

/// The specification that the steps came from, for a recording.
#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub name: String,
    pub digest: String,
    /// The size that it runs at, when it runs at several.
    pub size: Option<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// Counted from 1. Answers name it.
    pub number: usize,
    /// The line and column in the specification.
    pub place: Option<(u64, u64)>,
    pub step: Step,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Click the middle of an element.
    Click(Locator),
    /// Move the pointer to the middle of an element.
    Hover(Locator),
    /// Press and release a key, as GPUI writes keystrokes: `ctrl-s`.
    Press(Keystroke),
    /// Wait until a locator finds something, as answers come in.
    Await(Locator),
    /// Type text into whatever has the focus.
    Type(String),
    /// Turn the wheel over the middle of an element: pixels across and down.
    Scroll(Locator, i32, i32),
    /// Take hold of an element and let it go this far across and down.
    Drag(Locator, i32, i32),
    /// Be dark, or light.
    Appearance(bool),
    /// Take an action this many times.
    Repeat(u64, Box<Self>),
    /// Print what a locator finds.
    Find(Locator),
    /// Print an element, or everything when the locator is empty.
    Tree(Locator),
    /// Print what the last action cost. A recording also keeps how that cost
    /// may grow.
    Work(Option<&'static str>),
    /// Write what is drawn to a PNG file.
    Capture(String),
}

impl Step {
    /// The step's name in a recording and in an answer.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Click(_) => "click",
            Self::Hover(_) => "hover",
            Self::Press(_) => "press",
            Self::Await(_) => "await",
            Self::Type(_) => "type",
            Self::Scroll(..) => "scroll",
            Self::Drag(..) => "drag",
            Self::Appearance(_) => "appearance",
            Self::Repeat(_, step) => step.name(),
            Self::Find(_) => "find",
            Self::Tree(_) => "tree",
            Self::Work(_) => "work",
            Self::Capture(_) => "capture",
        }
    }

    /// Whether the step acts on the application, rather than looks at it.
    pub fn acts(&self) -> bool {
        !matches!(
            self,
            Self::Await(_) | Self::Find(_) | Self::Tree(_) | Self::Work(_) | Self::Capture(_)
        )
    }
}

/// Which element is meant. Each part is looked for inside the one before.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Locator(Vec<Part>);

#[derive(Clone, Debug, PartialEq)]
struct Part {
    role: String,
    /// `None` matches any name.
    name: Option<String>,
    /// Which of the matches, from 1.
    nth: Option<usize>,
}

/// A line that can't be used, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unusable {
    pub line: usize,
    pub reason: String,
}

pub fn parse(text: &str) -> Result<Script, Unusable> {
    let mut script = Script::default();
    for (at, line) in text.lines().enumerate() {
        if line.is_empty() {
            continue;
        }
        let number = at + 1;
        script.line(number, line).map_err(|reason| Unusable {
            line: number,
            reason,
        })?;
    }
    Ok(script)
}

impl Script {
    fn line(&mut self, number: usize, line: &str) -> Result<(), String> {
        let fields: Vec<String> = line.split('\t').map(unescape).collect();
        let fields: Vec<&str> = fields.iter().map(String::as_str).collect();
        match fields[..] {
            ["spec", name, digest, size] => {
                let size = match size {
                    "-" => None,
                    size => Some(count(size)?),
                };
                self.spec = Some(Spec {
                    name: name.into(),
                    digest: digest.into(),
                    size,
                });
            }
            ["live-effects", effect @ ("tcp" | "cmd")] => self.live.push(effect.into()),
            ["storage", key, value] => self.storage.push((key.into(), value.into())),
            [first, ref rest @ ..] => {
                let place = first
                    .split_once(':')
                    .and_then(|(line, column)| Some((line.parse().ok()?, column.parse().ok()?)));
                self.steps.push(Line {
                    number,
                    place,
                    step: step(if place.is_some() { rest } else { &fields })?,
                });
            }
            [] => {}
        }
        Ok(())
    }
}

fn unescape(field: &str) -> String {
    let mut out = String::with_capacity(field.len());
    let mut chars = field.chars();
    while let Some(char) = chars.next() {
        out.push(match char {
            '\\' => match chars.next() {
                Some('t') => '\t',
                Some('n') => '\n',
                Some(other) => other,
                None => '\\',
            },
            other => other,
        });
    }
    out
}

/// Escape a value so that it stays on one line of an answer.
pub fn escape(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('\t', "\\t")
        .replace('\n', "\\n")
}

fn count(text: &str) -> Result<u64, String> {
    text.parse().map_err(|_| format!("{text:?} is not a count"))
}

fn pixels(text: &str) -> Result<i32, String> {
    text.parse()
        .map_err(|_| format!("{text:?} is not a distance in pixels"))
}

fn step(fields: &[&str]) -> Result<Step, String> {
    match *fields {
        ["click", ref at @ ..] if !at.is_empty() => locator(at).map(Step::Click),
        ["hover", ref at @ ..] if !at.is_empty() => locator(at).map(Step::Hover),
        ["await", ref at @ ..] if !at.is_empty() => locator(at).map(Step::Await),
        ["press", keys] => Keystroke::parse_with_os(keys, OS)
            .ok()
            .filter(|keystroke| !keystroke.key.is_empty())
            .map(Step::Press)
            .ok_or_else(|| format!("{keys:?} is not a keystroke")),
        ["type", text] if !text.is_empty() => Ok(Step::Type(text.into())),
        ["scroll", across, down, ref at @ ..] if !at.is_empty() => {
            Ok(Step::Scroll(locator(at)?, pixels(across)?, pixels(down)?))
        }
        ["drag", across, down, ref at @ ..] if !at.is_empty() => {
            Ok(Step::Drag(locator(at)?, pixels(across)?, pixels(down)?))
        }
        ["appearance", "dark"] => Ok(Step::Appearance(true)),
        ["appearance", "light"] => Ok(Step::Appearance(false)),
        ["repeat", times, ref action @ ..] => {
            let action = step(action)?;
            if !action.acts() || matches!(action, Step::Repeat(..)) {
                return Err(format!("{} can't be repeated", action.name()));
            }
            Ok(Step::Repeat(count(times)?, Box::new(action)))
        }
        ["find", ref at @ ..] if !at.is_empty() => locator(at).map(Step::Find),
        ["tree", ref at @ ..] => locator(at).map(Step::Tree),
        ["work"] => Ok(Step::Work(None)),
        ["work", "constant"] => Ok(Step::Work(Some("constant"))),
        ["work", "linear"] => Ok(Step::Work(Some("linear"))),
        ["capture", path] => Ok(Step::Capture(path.into())),
        _ => Err(format!("{:?} is not a step", fields.join(" "))),
    }
}

fn locator(fields: &[&str]) -> Result<Locator, String> {
    if !fields.len().is_multiple_of(2) {
        return Err("a locator is pairs of a role and a name".into());
    }
    let part = |pair: &[&str]| {
        let (role, nth) = match pair[0].split_once('#') {
            Some((role, nth)) => (role, Some(count(nth)?.max(1) as usize)),
            None => (pair[0], None),
        };
        let (role, any) = match role.strip_suffix('*') {
            Some(role) => (role, true),
            None => (role, false),
        };
        if !vocabulary::ELEMENTS
            .iter()
            .any(|known| known.role_name == role)
        {
            let mut roles: Vec<&str> = vocabulary::ELEMENTS
                .iter()
                .map(|known| known.role_name)
                .collect();
            roles.sort_unstable();
            roles.dedup();
            return Err(format!(
                "no element has the role {role:?}; the roles are {}",
                roles.join(", ")
            ));
        }
        Ok(Part {
            role: role.into(),
            name: (!any).then(|| pair[1].into()),
            nth,
        })
    };
    fields
        .chunks(2)
        .map(part)
        .collect::<Result<_, _>>()
        .map(Locator)
}

/// What a locator finds, and what else has its role when that is not one
/// element.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub keys: Vec<Key>,
    /// The name that was looked for.
    pub wanted: String,
    /// The names of the elements with that role in the same place.
    pub candidates: Vec<String>,
}

/// Most names to offer when nothing is found.
const CANDIDATES: usize = 50;

impl Locator {
    /// The element with this role and name.
    pub fn named(role: &str, name: &str) -> Self {
        Self(vec![Part {
            role: role.into(),
            name: Some(name.into()),
            nth: None,
        }])
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// `closed` says which children of a node are out of sight.
    pub fn find(&self, tree: &Tree, closed: &dyn Fn(Key) -> Closed) -> Found {
        let mut found = Found {
            keys: vec![ROOT],
            ..Found::default()
        };
        for part in &self.0 {
            let [scope] = found.keys[..] else {
                // The rest has no one element to be looked for in.
                return found;
            };
            let named: Vec<(Key, String)> = with_role(tree, scope, &part.role, closed)
                .into_iter()
                .map(|key| (key, semantics::name(tree, key)))
                .collect();
            let mut keys: Vec<Key> = named
                .iter()
                .filter(|(_, name)| part.name.as_ref().is_none_or(|wanted| wanted == name))
                .map(|(key, _)| *key)
                .collect();
            if let Some(nth) = part.nth {
                keys = keys.get(nth - 1).copied().into_iter().collect();
            }
            found = Found {
                candidates: if keys.is_empty() {
                    named
                        .into_iter()
                        .map(|(_, name)| name)
                        .take(CANDIDATES)
                        .collect()
                } else {
                    Vec::new()
                },
                keys,
                wanted: part.name.clone().unwrap_or_default(),
            };
        }
        found
    }
}

/// Every element with this role inside `scope`, in document order.
fn with_role(tree: &Tree, scope: Key, role: &str, closed: &dyn Fn(Key) -> Closed) -> Vec<Key> {
    let inside = |key| {
        let mut children = semantics::open_children(tree, key, closed(key));
        children.reverse();
        children
    };
    let mut found = Vec::new();
    let mut pending = inside(scope);
    while let Some(key) = pending.pop() {
        let node = tree.node(key);
        if semantics::element(node).is_some_and(|known| known.role_name == role) {
            found.push(key);
        }
        pending.extend(inside(key));
    }
    found
}

impl std::fmt::Display for Locator {
    /// As a specification writes it.
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for _ in 1..self.0.len() {
            write!(out, "(within ")?;
        }
        for (at, part) in self.0.iter().enumerate() {
            write!(out, "{}({}", if at == 0 { "" } else { " " }, part.role)?;
            if let Some(name) = &part.name {
                write!(out, " {}", quoted(name))?;
            }
            if let Some(nth) = part.nth {
                write!(out, " {nth}")?;
            }
            write!(out, "{}", if at == 0 { ")" } else { "))" })?;
        }
        Ok(())
    }
}

fn quoted(text: &str) -> String {
    format!(
        "\"{}\"",
        escape(text).replace('"', "\\\"").replace('\r', "\\r")
    )
}

/// The tree as a specification writes it: an element to a line, with its
/// attributes and what it listens for. It names no wire ids, so equal trees
/// from different command streams are written the same.
pub fn outline(tree: &Tree, from: &[Key]) -> String {
    let mut out = String::new();
    for &key in from {
        write_node(tree, key, 0, &mut out);
    }
    out
}

/// The elements at the top, which are what a person sees.
pub fn top(tree: &Tree) -> Vec<Key> {
    tree.node(ROOT).children.iter().copied().collect()
}

fn write_node(tree: &Tree, key: Key, depth: usize, out: &mut String) {
    let node = tree.node(key);
    let indent = |out: &mut String| {
        if !out.is_empty() {
            out.push('\n');
            out.push_str(&"  ".repeat(depth));
        }
    };
    match &node.kind {
        Kind::Element(tag) => {
            indent(out);
            out.push('(');
            out.push_str(tag.strip_prefix("gui-").unwrap_or(tag));
            for (name, value) in &node.attrs {
                out.push_str(&format!(" :{name} {}", word(value)));
            }
            for name in node.events() {
                out.push_str(&format!(" :on {name}"));
            }
            // Text alone stays beside its element.
            let text_only = node
                .children
                .iter()
                .all(|&child| !matches!(tree.node(child).kind, Kind::Element(_)));
            for &child in &node.children {
                match &tree.node(child).kind {
                    Kind::Text if text_only && !tree.node(child).text.is_empty() => {
                        out.push(' ');
                        out.push_str(&quoted(&tree.node(child).text));
                    }
                    _ => write_node(tree, child, depth + 1, out),
                }
            }
            out.push(')');
        }
        // The engine marks some places with empty text.
        Kind::Text if node.text.is_empty() => {}
        Kind::Text => {
            indent(out);
            out.push_str(&quoted(&node.text));
        }
        // Comments are the engine's own place markers.
        Kind::Comment => {}
    }
}

/// A plain value as it is, and any other in quotes.
fn word(value: &str) -> String {
    let plain = !value.is_empty()
        && value != "_"
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.#/%".contains(&byte));
    if plain {
        value.to_owned()
    } else {
        quoted(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use roc_gui_wire::batch;
    use roc_gui_wire::build::Commands;

    fn tree() -> Tree {
        let mut commands = Commands::new();
        commands
            .element(1, 0, 0, "gui-window")
            .attr(1, "title", Some("My \"app\""))
            .element(2, 1, 0, "gui-row")
            .attr(2, "label", Some("Top"))
            .attr(2, "gap", Some("12"))
            .element(3, 2, 0, "gui-button")
            .listen(3, 1, "click")
            .text(4, 3, 0, "Save\tas")
            .element(5, 1, 0, "gui-row")
            .attr(5, "label", Some("Bottom"))
            .element(6, 5, 0, "gui-button")
            .text(7, 6, 0, "Save\tas")
            .element(8, 5, 0, "gui-button")
            .text(9, 8, 0, "Quit");
        let mut bytes = vec![0];
        bytes.extend_from_slice(commands.bytes());
        let mut tree = Tree::new();
        batch::apply(&mut tree, &bytes).unwrap();
        tree
    }

    fn found(line: &str) -> Found {
        let Step::Find(at) = &parse(line).unwrap().steps[0].step else {
            panic!("{line:?} is not a find");
        };
        at.find(&tree(), &|_| Closed::No)
    }

    #[test]
    fn lines_parse_with_and_without_a_place() {
        let script = parse(
            "spec\tcounting\tab12\t-\nstorage\trows\t10\nclick\tbutton\tSave\n\n12:5\trepeat\t3\tpress\tctrl-s\ntree",
        )
        .unwrap();
        assert_eq!(script.spec.unwrap().size, None);
        assert_eq!(script.storage, [("rows".into(), "10".into())]);
        let lines: Vec<_> = script
            .steps
            .iter()
            .map(|line| (line.number, line.place, line.step.name()))
            .collect();
        assert_eq!(
            lines,
            [
                (3, None, "click"),
                (5, Some((12, 5)), "press"),
                (6, None, "tree")
            ]
        );
    }

    #[test]
    fn a_line_that_cannot_be_used_is_named() {
        let reason = |text| parse(text).unwrap_err();
        assert_eq!(reason("tree\nclick").line, 2);
        assert!(
            reason("click\tbuton\tSave")
                .reason
                .contains("the roles are button, canvas")
        );
        assert!(reason("click\tbutton").reason.contains("pairs"));
        assert!(reason("press\tctrl-").reason.contains("not a keystroke"));
        assert!(
            reason("repeat\t2\ttree")
                .reason
                .contains("can't be repeated")
        );
        assert!(
            reason("drag\tfar\t0\tbutton\tA")
                .reason
                .contains("not a distance")
        );
        assert!(reason("type\t").reason.contains("is not a step"));
        assert!(reason("work\tcubic").reason.contains("is not a step"));
    }

    #[test]
    fn a_locator_narrows_and_offers_names() {
        assert_eq!(found("find\tbutton\tSave\\tas").keys.len(), 2);
        assert_eq!(
            found("find\tgroup\tBottom\tbutton\tSave\\tas").keys.len(),
            1
        );
        assert_eq!(
            found("find\tbutton*#3\t").keys,
            found("find\tbutton\tQuit").keys
        );
        let missed = found("find\tgroup\tBottom\tbutton\tQiut");
        assert_eq!(missed.candidates, ["Save\tas", "Quit"]);
        // Two rows are no place to look in.
        assert_eq!(found("find\tgroup*\t\tbutton\tQuit").keys.len(), 2);
        assert_eq!(found("find\tbutton*#9\t").keys.len(), 0);
    }

    #[test]
    fn the_outline_reads_as_a_specification_writes_it() {
        let tree = tree();
        assert_eq!(
            outline(&tree, &top(&tree)),
            "(window :title \"My \\\"app\\\"\"
  (row :gap 12 :label Top
    (button :on click \"Save\\tas\"))
  (row :label Bottom
    (button \"Save\\tas\")
    (button \"Quit\")))"
        );
        let Step::Find(at) = &parse("find\tgroup\tTop\tbutton#1\tQuit").unwrap().steps[0].step
        else {
            panic!("not a find");
        };
        assert_eq!(
            at.to_string(),
            "(within (group \"Top\") (button \"Quit\" 1))"
        );
    }
}
