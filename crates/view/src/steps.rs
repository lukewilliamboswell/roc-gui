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

/// The version of the steps and of the answers to them. An application has a
/// host of one release and may be driven by the `gui` tool of another. Raise
/// it here and in `cli/Spec.roc` when a line of either changes or is added.
pub const PROTOCOL: &str = "1";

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
    /// The environment variables that the application is given.
    pub env: Vec<(String, String)>,
    /// What the run may reach outside of itself: `tcp`, `cmd`, `http`.
    pub live: Vec<String>,
    pub servers: Vec<Server>,
    /// The size of the window, in place of what the application asks for.
    pub window: Option<(f32, f32)>,
    pub steps: Vec<Line>,
}

/// A program that answers in place of the server at `host` and `port`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
    pub host: String,
    pub port: u16,
    pub file: String,
    pub args: Vec<String>,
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
    /// Wait until every worker job has ended and the page has its answer.
    AwaitJobs,
    /// Type text into whatever has the focus.
    Type(String),
    /// Turn the wheel over the middle of an element: pixels across and down.
    Scroll(Locator, i32, i32),
    /// Take hold of an element and let it go this far across and down.
    Drag(Locator, i32, i32),
    /// Hold files of this run over the middle of an element and let them go.
    DropFiles(Locator, Vec<String>),
    /// Copy files of this run elsewhere, and press the keys that paste.
    PasteFiles(Vec<String>),
    /// Be dark, or light.
    Appearance(bool),
    /// Do something with the world outside of the application.
    World(World),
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
    /// Print something of the world outside.
    Seen(Seen),
}

/// What a step does in the place of the person's desktop, their disk, the
/// clock and the servers. Paths are inside a folder of this run.
#[derive(Clone, Debug, PartialEq)]
pub enum World {
    /// Move the clock on by milliseconds.
    AdvanceTime(u64),
    /// The path, the text and how many, with `#` for the number of each.
    WriteFile(String, String, u64),
    /// The same, with a file of this machine for the text.
    CopyFile(String, String, u64),
    RemoveFile(String),
    /// Choose in the dialog that is open.
    ChooseFiles(Vec<String>),
    ChooseFolder(String),
    ChoosePlace(String),
    /// Close the dialog that is open without a choice.
    CancelDialog(Dialog),
    /// Close the window as its button does.
    CloseWindow,
    /// Answer the question whether to leave.
    Leave(bool),
    /// What a URL answers from now on.
    Reply {
        url: String,
        reply: Reply,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Dialog {
    /// For files or a folder.
    Open,
    Save,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    Whole {
        status: u16,
        headers: Vec<(String, String)>,
        body: String,
    },
    /// Everything that the server sends before it closes the connection.
    Raw(String),
    Fails(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Seen {
    /// The text in a file of this run.
    File(String),
    Clipboard,
    /// What was given to another program last: a URL, or a file by its name.
    Opened,
    /// The last request that a server of the steps got, with the headers of
    /// these names.
    Request(Vec<String>),
    /// Whether the application has ended.
    Ended,
}

impl Step {
    /// The step's name in a recording and in an answer.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Click(_) => "click",
            Self::Hover(_) => "hover",
            Self::Press(_) => "press",
            Self::Await(_) => "await",
            Self::AwaitJobs => "await-jobs",
            Self::Type(_) => "type",
            Self::Scroll(..) => "scroll",
            Self::Drag(..) => "drag",
            Self::DropFiles(..) => "drop-files",
            Self::PasteFiles(_) => "paste-files",
            Self::Appearance(_) => "appearance",
            Self::Repeat(_, step) => step.name(),
            Self::Find(_) => "find",
            Self::Tree(_) => "tree",
            Self::Work(_) => "work",
            Self::Capture(_) => "capture",
            Self::World(world) => match world {
                World::AdvanceTime(_) => "advance-time",
                World::WriteFile(..) => "write-file",
                World::CopyFile(..) => "copy-file",
                World::RemoveFile(_) => "remove-file",
                World::ChooseFiles(_) => "files",
                World::ChooseFolder(_) => "folder",
                World::ChoosePlace(_) => "save-file-at",
                World::CancelDialog(Dialog::Open) => "cancel-files",
                World::CancelDialog(Dialog::Save) => "cancel-save-file",
                World::CloseWindow => "close-window",
                World::Leave(true) => "leave",
                World::Leave(false) => "stay",
                World::Reply { reply, .. } => match reply {
                    Reply::Whole { .. } => "stub-http",
                    Reply::Raw(_) => "stub-raw",
                    Reply::Fails(_) => "fail-http",
                },
            },
            Self::Seen(seen) => match seen {
                Seen::File(_) => "read-file",
                Seen::Clipboard => "clipboard",
                Seen::Opened => "opened",
                Seen::Request(_) => "request",
                Seen::Ended => "ended",
            },
        }
    }

    /// Whether the step acts on the application, rather than looks at it.
    pub fn acts(&self) -> bool {
        !matches!(
            self,
            Self::Await(_)
                | Self::AwaitJobs
                | Self::Find(_)
                | Self::Tree(_)
                | Self::Work(_)
                | Self::Capture(_)
                | Self::Seen(_)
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
            // The tool says it first, so nothing that it means otherwise is read.
            ["protocol", spoken] => {
                if spoken != PROTOCOL {
                    return Err(format!(
                        "this gui tool speaks version {spoken} of the steps, and the application's platform speaks {PROTOCOL}; use the gui tool of the platform's own release"
                    ));
                }
            }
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
            ["live-effects", effect @ ("tcp" | "cmd" | "http")] => self.live.push(effect.into()),
            ["server", address, file, ref args @ ..] => {
                let (host, port) = address
                    .rsplit_once(':')
                    .and_then(|(host, port)| Some((host, port.parse().ok()?)))
                    .filter(|(host, port)| !host.is_empty() && *port != 0)
                    .ok_or("a server's address is HOST:PORT")?;
                self.servers.push(Server {
                    host: host.into(),
                    port,
                    file: file.into(),
                    args: args.iter().map(|&arg| arg.into()).collect(),
                });
            }
            ["window", width, height] => {
                let side = |text: &str| match text.parse::<u16>() {
                    Ok(side @ 100..=10_000) => Ok(f32::from(side)),
                    _ => Err(format!(
                        "a window is 100 to 10000 wide and high, not {text}"
                    )),
                };
                self.window = Some((side(width)?, side(height)?));
            }
            ["storage", key, value] => self.storage.push((key.into(), value.into())),
            ["env", name, value] => self.env.push((name.into(), value.into())),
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
        ["await-jobs"] => Ok(Step::AwaitJobs),
        ["press", keys] => Keystroke::parse_with_os(keys, OS)
            .ok()
            .filter(|keystroke| !keystroke.key.is_empty())
            // A keyboard sends the character along with the key.
            .map(|keystroke| Step::Press(keystroke.with_simulated_ime()))
            .ok_or_else(|| format!("{keys:?} is not a keystroke")),
        ["type", text] if !text.is_empty() => Ok(Step::Type(text.into())),
        ["scroll", across, down, ref at @ ..] if !at.is_empty() => {
            Ok(Step::Scroll(locator(at)?, pixels(across)?, pixels(down)?))
        }
        ["drag", across, down, ref at @ ..] if !at.is_empty() => {
            Ok(Step::Drag(locator(at)?, pixels(across)?, pixels(down)?))
        }
        ["drop-files", count, ref rest @ ..] => {
            let count = count
                .parse()
                .ok()
                .filter(|&count| (1..rest.len()).contains(&count));
            let count = count.ok_or("no place says where the files are dropped")?;
            let (paths, at) = rest.split_at(count);
            let paths = paths.iter().map(|path| inside(path));
            Ok(Step::DropFiles(
                locator(at)?,
                paths.collect::<Result<_, _>>()?,
            ))
        }
        ["paste-files", ref paths @ ..] if !paths.is_empty() => {
            let paths = paths.iter().map(|path| inside(path));
            Ok(Step::PasteFiles(paths.collect::<Result<_, _>>()?))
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
        ["read-file", path] => Ok(Step::Seen(Seen::File(inside(path)?))),
        ["clipboard"] => Ok(Step::Seen(Seen::Clipboard)),
        ["opened"] => Ok(Step::Seen(Seen::Opened)),
        ["request", ref names @ ..] => Ok(Step::Seen(Seen::Request(
            names.iter().map(|&name| name.into()).collect(),
        ))),
        ["ended"] => Ok(Step::Seen(Seen::Ended)),
        _ => match world(fields)? {
            Some(world) => Ok(Step::World(world)),
            None => Err(format!("{:?} is not a step", fields.join(" "))),
        },
    }
}

/// A path that stays inside of the run's folder.
fn inside(path: &str) -> Result<String, String> {
    let is_name = |name: &str| !matches!(name, "" | "." | "..");
    if path.split('/').all(is_name) && !path.contains(['\\', ':', '\0']) {
        Ok(path.into())
    } else {
        Err(format!("{path:?} is not a path in the folder of the run"))
    }
}

fn world(fields: &[&str]) -> Result<Option<World>, String> {
    let reply = |url: &str, reply| World::Reply {
        url: url.into(),
        reply,
    };
    Ok(Some(match *fields {
        ["advance-time", ms] => World::AdvanceTime(count(ms)?),
        ["write-file", path, text, times] => {
            World::WriteFile(inside(path)?, text.into(), count(times)?)
        }
        ["copy-file", from, path, times] => {
            World::CopyFile(from.into(), inside(path)?, count(times)?)
        }
        ["remove-file", path] => World::RemoveFile(inside(path)?),
        ["files", ref paths @ ..] if !paths.is_empty() => {
            let paths = paths.iter().map(|path| inside(path));
            World::ChooseFiles(paths.collect::<Result<_, _>>()?)
        }
        ["folder", path] => World::ChooseFolder(inside(path)?),
        ["save-file-at", path] => World::ChoosePlace(inside(path)?),
        ["cancel-files"] => World::CancelDialog(Dialog::Open),
        ["cancel-save-file"] => World::CancelDialog(Dialog::Save),
        ["close-window"] => World::CloseWindow,
        ["leave"] => World::Leave(true),
        ["stay"] => World::Leave(false),
        ["stub-http", url, status, body, ref headers @ ..] if headers.len().is_multiple_of(2) => {
            let headers = headers.chunks(2);
            let whole = Reply::Whole {
                status: status
                    .parse()
                    .ok()
                    .filter(|status| (200..=999).contains(status))
                    .ok_or_else(|| format!("{status:?} is not the status of an answer"))?,
                headers: headers
                    .map(|pair| (pair[0].into(), pair[1].into()))
                    .collect(),
                body: body.into(),
            };
            reply(url, whole)
        }
        ["stub-raw", url, text] => reply(url, Reply::Raw(text.into())),
        ["fail-http", url, kind] => reply(url, Reply::Fails(kind.into())),
        _ => return Ok(None),
    }))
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
    fn another_protocol_is_refused_before_its_steps() {
        assert!(parse(&format!("protocol\t{PROTOCOL}\ntree")).is_ok());
        let refused = parse("protocol\t0\nno such step").unwrap_err();
        assert_eq!(refused.line, 1);
        assert!(refused.reason.contains("platform's own release"));
    }

    #[test]
    fn steps_reach_the_world_outside() {
        let script = parse("env\tNAME\tx\nlive-effects\thttp\nfiles\ta/b\tc\nclipboard").unwrap();
        assert_eq!(script.env, [("NAME".into(), "x".into())]);
        assert_eq!(script.live, ["http"]);
        let served = parse("server\ta.test:80\t/x/s.py\tslow\nclipboard").unwrap();
        let server = Server {
            host: "a.test".into(),
            port: 80,
            file: "/x/s.py".into(),
            args: vec!["slow".into()],
        };
        assert_eq!(served.servers, [server]);
        for bad in ["a.test", ":80", "a.test:0", "a.test:x"] {
            assert!(parse(&format!("server\t{bad}\ts.py")).is_err(), "{bad}");
        }
        assert!(script.steps[0].step.acts() && !script.steps[1].step.acts());
        let step = |line: &str| parse(line).map(|script| script.steps[0].step.clone());
        let reply = Reply::Whole {
            status: 200,
            headers: vec![("A".into(), "b".into())],
            body: "text".into(),
        };
        let url = "http://a.test/".to_owned();
        assert_eq!(
            step("stub-http\thttp://a.test/\t200\ttext\tA\tb"),
            Ok(Step::World(World::Reply { url, reply }))
        );
        let paths = vec!["a b".to_owned(), "c".to_owned()];
        assert_eq!(
            step("drop-files\t2\ta b\tc\tgroup\tZone"),
            Ok(Step::DropFiles(
                Locator::named("group", "Zone"),
                paths.clone()
            ))
        );
        assert_eq!(step("paste-files\ta b\tc"), Ok(Step::PasteFiles(paths)));
        for bad in [
            "drop-files\t0\tgroup\tZone",
            "drop-files\t9\ta\tgroup\tZone",
            "drop-files\t1\t../a\tgroup\tZone",
            "drop-files\t1\ta",
            "paste-files",
            "paste-files\t/etc",
            "files",
            "files\t../a",
            "folder\t/etc",
            "write-file\ta//b\tx\t1",
            "write-file\ta\tx",
            "copy-file\t/a\t../b\t1",
            "read-file\t.",
            "save-file-at\ta\\\\b",
            "stub-http\thttp://a.test/\t100\t",
            "stub-http\thttp://a.test/\t200\t\tA",
            "advance-time\t-1",
        ] {
            assert!(step(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_window_has_a_size_that_a_screen_could_have() {
        let script = parse("window\t640\t400\nended").unwrap();
        assert_eq!(script.window, Some((640., 400.)));
        for bad in ["window\t640", "window\t64\t400", "window\t640\t-1"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn waiting_for_jobs_is_no_action() {
        let step = parse("await-jobs").unwrap().steps[0].step.clone();
        assert_eq!((step.name(), step.acts()), ("await-jobs", false));
        assert!(parse("repeat\t2\tawait-jobs").is_err());
        assert!(parse("await-jobs\tbutton\tSave").is_err());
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
        for (keys, typed) in [("a", Some("a")), ("shift-a", Some("A")), ("ctrl-a", None)] {
            let Ok(Step::Press(pressed)) = step(&["press", keys]) else {
                panic!("{keys} is a keystroke");
            };
            assert_eq!(pressed.key_char.as_deref(), typed);
        }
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
