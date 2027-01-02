//! The elements that `TeaUi` and `SignalsUi` build, and what each may carry.
//! An unknown name is an error: a misspelling must not become a control that
//! silently ignores its application.

use crate::{canvas, look};
use gpui::Role;
use roc_gui_wire::Result;
use roc_gui_wire::tree::{Key, Kind, Node, Tree};

/// Attributes that every styled element takes, as `Style.names` lists them.
pub const STYLE: &[&str] = &[
    "gap",
    "padding",
    "padding-top",
    "padding-right",
    "padding-bottom",
    "padding-left",
    "width",
    "height",
    "min-width",
    "min-height",
    "max-width",
    "max-height",
    "grow",
    "bg",
    "hover-bg",
    "active-bg",
    "disabled-bg",
    "fg",
    "disabled-fg",
    "focus-color",
    "border-color",
    "border-width",
    "border-top",
    "border-right",
    "border-bottom",
    "border-left",
    "radius",
    "font-size",
    "font-weight",
    "font-face",
    "text-overflow",
    "shadow",
    "shadow-y",
    "shadow-color",
    "shadow-alpha",
    "overflow-x",
    "overflow-y",
    "align",
    "justify",
    "wrap",
    "text-align",
    "plain",
];

/// What an attribute's value can be.
#[derive(Clone, Copy)]
pub enum Word {
    /// Any text.
    Text,
    /// A whole number.
    Count,
    /// A number with a fraction.
    Number,
    One(&'static [&'static str]),
    Color,
    /// How a canvas draws a shape.
    Draw,
}

const FLAG: Word = Word::One(&["true", "false"]);
const ON: Word = Word::One(&["true"]);
const OFF: Word = Word::One(&["false"]);

/// What an element may hold.
#[derive(Clone, Copy)]
pub enum Inside {
    Anything,
    Nothing,
    /// Text, and elements with these tags.
    Text(&'static [&'static str]),
    /// Elements with these tags.
    Only(&'static [&'static str]),
    /// This many elements or more, of any kind.
    AtLeast(usize),
    Exactly(usize),
}

/// One element of the vocabulary.
pub struct Element {
    pub tag: &'static str,
    pub attrs: &'static [(&'static str, Word)],
    pub styled: bool,
    pub events: &'static [&'static str],
    pub inside: Inside,
    /// What the element is to assistive technology and to a locator.
    pub role: Option<Role>,
    /// The role's name in a specification.
    pub role_name: &'static str,
    /// Whether the text inside is the element's name when it has no label.
    pub named_by_text: bool,
    /// Whether the keyboard can reach it.
    pub focusable: bool,
}

const PLAIN: Element = Element {
    tag: "",
    attrs: &[],
    styled: true,
    events: &[],
    inside: Inside::Anything,
    role: Some(Role::Group),
    role_name: "group",
    named_by_text: false,
    focusable: false,
};

const BOX: Element = Element {
    attrs: &[("label", Word::Text), ("tooltip", Word::Text)],
    events: &["pointer", "inside", "size"],
    ..PLAIN
};

const EDITOR: Element = Element {
    attrs: &[
        ("value", Word::Text),
        ("label", Word::Text),
        ("placeholder", Word::Text),
        ("enabled", OFF),
        ("read-only", ON),
        ("tooltip", Word::Text),
    ],
    inside: Inside::Nothing,
    focusable: true,
    ..PLAIN
};

const TOGGLE: Element = Element {
    attrs: &[
        ("checked", FLAG),
        ("label", Word::Text),
        ("enabled", OFF),
        ("tooltip", Word::Text),
    ],
    events: &["change"],
    inside: Inside::Text(&[]),
    named_by_text: true,
    focusable: true,
    ..PLAIN
};

pub const ELEMENTS: &[Element] = &[
    Element {
        tag: "gui-window",
        attrs: &[
            ("title", Word::Text),
            ("open-width", Word::Count),
            ("open-height", Word::Count),
            ("appearance", Word::One(&["light", "dark"])),
        ],
        role: Some(Role::Window),
        role_name: "window",
        ..PLAIN
    },
    Element {
        tag: "gui-column",
        ..BOX
    },
    Element {
        tag: "gui-row",
        ..BOX
    },
    Element {
        tag: "gui-stack",
        ..BOX
    },
    Element {
        tag: "gui-scroll",
        attrs: &[
            ("label", Word::Text),
            ("axis", Word::One(&["across", "both"])),
        ],
        role: Some(Role::ScrollView),
        role_name: "scroll",
        focusable: true,
        ..PLAIN
    },
    Element {
        tag: "gui-split",
        attrs: &[
            ("label", Word::Text),
            ("size", Word::Count),
            ("min", Word::Count),
            ("max", Word::Count),
            ("step", Word::Count),
            ("axis", Word::One(&["down"])),
            ("pane", Word::One(&["second"])),
            ("collapsible", ON),
            ("collapsed", ON),
        ],
        events: &["resize"],
        inside: Inside::Exactly(2),
        role: Some(Role::Splitter),
        role_name: "split",
        focusable: true,
        ..PLAIN
    },
    Element {
        tag: "gui-divider",
        inside: Inside::Nothing,
        role: None,
        role_name: "divider",
        ..PLAIN
    },
    Element {
        tag: "gui-spacer",
        styled: false,
        inside: Inside::Nothing,
        role: None,
        role_name: "spacer",
        ..PLAIN
    },
    Element {
        tag: "gui-list",
        attrs: &[
            ("label", Word::Text),
            ("start", Word::Count),
            ("count", Word::Count),
            ("row-height", Word::Count),
            ("reveal", Word::Count),
        ],
        events: &["window"],
        role: Some(Role::List),
        role_name: "list",
        focusable: true,
        ..PLAIN
    },
    Element {
        tag: "gui-popover",
        attrs: &[
            ("label", Word::Text),
            ("show", Word::One(&["open", "hover"])),
            ("placement", Word::One(&["above", "before", "after"])),
        ],
        events: &["close"],
        inside: Inside::AtLeast(1),
        role_name: "popover",
        ..PLAIN
    },
    Element {
        tag: "gui-dialog",
        attrs: &[("label", Word::Text)],
        events: &["close"],
        role: Some(Role::Dialog),
        role_name: "dialog",
        ..PLAIN
    },
    Element {
        tag: "gui-text",
        attrs: &[("tooltip", Word::Text)],
        inside: Inside::Text(&["gui-span"]),
        role: Some(Role::Label),
        role_name: "text",
        named_by_text: true,
        ..PLAIN
    },
    Element {
        tag: "gui-span",
        attrs: &[
            ("fg", Word::Color),
            ("bg", Word::Color),
            ("font-weight", Word::Count),
            ("font-face", Word::One(&["monospace"])),
            ("italic", ON),
            ("underline", ON),
            ("strike", ON),
        ],
        styled: false,
        inside: Inside::Text(&[]),
        role: None,
        role_name: "span",
        named_by_text: true,
        ..PLAIN
    },
    Element {
        tag: "gui-button",
        attrs: &[
            ("label", Word::Text),
            ("tooltip", Word::Text),
            ("enabled", OFF),
            ("pressed", FLAG),
        ],
        events: &["click"],
        role: Some(Role::Button),
        role_name: "button",
        named_by_text: true,
        focusable: true,
        ..PLAIN
    },
    Element {
        tag: "gui-text-field",
        events: &["input", "submit"],
        role: Some(Role::TextInput),
        role_name: "textbox",
        ..EDITOR
    },
    Element {
        tag: "gui-text-area",
        events: &["input"],
        role: Some(Role::MultilineTextInput),
        role_name: "textbox",
        ..EDITOR
    },
    Element {
        tag: "gui-checkbox",
        role: Some(Role::CheckBox),
        role_name: "checkbox",
        ..TOGGLE
    },
    Element {
        tag: "gui-switch",
        role: Some(Role::Switch),
        role_name: "switch",
        ..TOGGLE
    },
    Element {
        tag: "gui-slider",
        attrs: &[
            ("value", Word::Number),
            ("min", Word::Number),
            ("max", Word::Number),
            ("step", Word::Number),
            ("label", Word::Text),
            ("enabled", OFF),
            ("tooltip", Word::Text),
        ],
        events: &["change"],
        inside: Inside::Nothing,
        role: Some(Role::Slider),
        role_name: "slider",
        focusable: true,
        ..PLAIN
    },
    Element {
        tag: "gui-select",
        attrs: &[
            ("value", Word::Text),
            ("label", Word::Text),
            ("placeholder", Word::Text),
            ("enabled", OFF),
            ("tooltip", Word::Text),
        ],
        events: &["change"],
        inside: Inside::Only(&["gui-option"]),
        role: Some(Role::ComboBox),
        role_name: "select",
        focusable: true,
        ..PLAIN
    },
    Element {
        tag: "gui-option",
        attrs: &[("value", Word::Text)],
        styled: false,
        inside: Inside::Text(&[]),
        role: Some(Role::ListBoxOption),
        role_name: "option",
        named_by_text: true,
        ..PLAIN
    },
    Element {
        tag: "gui-tabs",
        attrs: &[("value", Word::Text), ("label", Word::Text)],
        events: &["change", "close"],
        inside: Inside::Only(&["gui-tab"]),
        role: Some(Role::TabList),
        role_name: "tabs",
        focusable: true,
        ..PLAIN
    },
    Element {
        tag: "gui-tab",
        attrs: &[("value", Word::Text), ("closable", ON)],
        styled: false,
        inside: Inside::Text(&[]),
        role: Some(Role::Tab),
        role_name: "tab",
        named_by_text: true,
        ..PLAIN
    },
    Element {
        tag: "gui-menu",
        attrs: &[
            ("caption", Word::Text),
            ("label", Word::Text),
            ("enabled", OFF),
            ("tooltip", Word::Text),
        ],
        inside: Inside::Only(&["gui-menu-item", "gui-divider"]),
        role: Some(Role::Button),
        role_name: "menu",
        focusable: true,
        ..PLAIN
    },
    Element {
        tag: "gui-menu-item",
        attrs: &[("enabled", OFF)],
        styled: false,
        events: &["click"],
        inside: Inside::Text(&[]),
        role: Some(Role::MenuItem),
        role_name: "menuitem",
        named_by_text: true,
        ..PLAIN
    },
    Element {
        tag: "gui-image",
        attrs: &[
            ("source", Word::Text),
            ("label", Word::Text),
            ("fit", Word::One(&["cover", "fill", "none"])),
            ("grayscale", ON),
            ("tooltip", Word::Text),
        ],
        inside: Inside::Nothing,
        role: Some(Role::Image),
        role_name: "image",
        ..PLAIN
    },
    Element {
        tag: "gui-canvas",
        attrs: &[("label", Word::Text)],
        events: &["pointer", "hover", "wheel", "size"],
        inside: Inside::Only(&["gui-shape"]),
        role: Some(Role::Canvas),
        role_name: "canvas",
        ..PLAIN
    },
    Element {
        tag: "gui-shape",
        attrs: &[
            ("draw", Word::Draw),
            ("key", Word::Text),
            ("label", Word::Text),
            ("text", Word::Text),
            ("fill", Word::Color),
            ("stroke", Word::Color),
            ("stroke-width", Word::Count),
        ],
        styled: false,
        inside: Inside::Nothing,
        role: Some(Role::GraphicsObject),
        role_name: "shape",
        ..PLAIN
    },
    Element {
        tag: "gui-drop-zone",
        attrs: &[
            ("label", Word::Text),
            ("filters", Word::Text),
            ("folders", ON),
        ],
        events: &["drop"],
        role: Some(Role::Group),
        role_name: "group",
        ..PLAIN
    },
    Element {
        tag: "gui-paste-files",
        attrs: &[("filters", Word::Text), ("folders", ON)],
        styled: false,
        events: &["paste"],
        inside: Inside::Nothing,
        role: None,
        role_name: "paste-files",
        ..PLAIN
    },
    Element {
        tag: "gui-shortcut",
        attrs: &[("keymap-down", Word::Text)],
        styled: false,
        events: &["keydown"],
        inside: Inside::Nothing,
        role: None,
        role_name: "shortcut",
        ..PLAIN
    },
];

/// Elements that belong to one kind of container.
const BELONGS: &[(&str, &str)] = &[
    ("gui-span", "gui-text"),
    ("gui-option", "gui-select"),
    ("gui-tab", "gui-tabs"),
    ("gui-menu-item", "gui-menu"),
    ("gui-shape", "gui-canvas"),
];

pub fn element(tag: &str) -> Option<&'static Element> {
    ELEMENTS.iter().find(|element| element.tag == tag)
}

pub fn tag(node: &Node) -> &str {
    match &node.kind {
        Kind::Element(tag) => tag,
        _ => "",
    }
}

fn fits(word: Word, value: &str) -> bool {
    match word {
        Word::Text => true,
        Word::Count => value.parse::<u64>().is_ok(),
        Word::Number => value.parse::<f64>().is_ok_and(f64::is_finite),
        Word::One(words) => words.contains(&value),
        Word::Color => look::color(value, false).is_some(),
        Word::Draw => canvas::Figure::parse(value).is_some(),
    }
}

/// Refuse a node whose own description the view could not draw faithfully.
pub fn check(tree: &Tree, key: Key) -> Result<()> {
    let node = tree.node(key);
    let Kind::Element(tag) = &node.kind else {
        return Ok(());
    };
    let known = element(tag).ok_or_else(|| format!("unknown element {tag:?}"))?;
    for (name, value) in &node.attrs {
        if let Some((_, word)) = known.attrs.iter().find(|(attr, _)| attr == name) {
            if !fits(*word, value) {
                return Err(format!("{tag}: {name} can't be {value:?}"));
            }
        } else if known.styled && STYLE.contains(&name.as_str()) {
            look::check(name, value).map_err(|error| format!("{tag}: {error}"))?;
        } else {
            return Err(format!("{tag} has no attribute {name:?}"));
        }
    }
    for name in node.events() {
        if !known.events.contains(&name) {
            return Err(format!("{tag} has no event {name:?}"));
        }
    }
    let number = |name| node.attr(name).and_then(|word| word.parse::<f64>().ok());
    if let (Some(min), Some(max)) = (number("min"), number("max"))
        && min > max
    {
        return Err(format!("{tag}: min {min} is above max {max}"));
    }
    if tag == "gui-slider" && number("step").is_none_or(|step| step <= 0.) {
        return Err("gui-slider: step must be above 0".into());
    }
    if let Some((_, home)) = BELONGS.iter().find(|(child, _)| child == tag)
        && tree
            .parent(key)
            .is_some_and(|parent| self::tag(tree.node(parent)) != *home)
    {
        return Err(format!("{tag} belongs in {home}"));
    }
    Ok(())
}

/// The children of `key` that are elements. The engine marks places with
/// empty text and comments.
pub fn elements(tree: &Tree, key: Key) -> impl Iterator<Item = Key> + '_ {
    let children = &tree.node(key).children;
    children
        .iter()
        .copied()
        .filter(|&child| matches!(tree.node(child).kind, Kind::Element(_)))
}

/// Refuse children that the element at `key` can't hold.
pub fn check_inside(tree: &Tree, key: Key) -> Result<()> {
    let tag = tag(tree.node(key));
    let Some(known) = element(tag) else {
        return Ok(());
    };
    let has_text = || {
        tree.node(key).children.iter().any(|&child| {
            !tree.node(child).text.is_empty() && self::tag(tree.node(child)).is_empty()
        })
    };
    let stranger = |tags: &[&str]| {
        elements(tree, key)
            .map(|child| self::tag(tree.node(child)))
            .find(|child| !tags.contains(child))
    };
    let refuse = |what: &str| Err(format!("{tag} can't hold {what}"));
    match known.inside {
        Inside::Anything => Ok(()),
        Inside::Nothing => match stranger(&[]) {
            Some(child) => refuse(child),
            None if has_text() => refuse("text"),
            None => Ok(()),
        },
        Inside::Text(tags) => stranger(tags).map_or(Ok(()), refuse),
        Inside::Only(tags) => match stranger(tags) {
            Some(child) => refuse(child),
            None if has_text() => refuse("text"),
            None => Ok(()),
        },
        Inside::AtLeast(least) => {
            let count = elements(tree, key).count();
            if count < least {
                return Err(format!("{tag} holds {count} elements, fewer than {least}"));
            }
            Ok(())
        }
        Inside::Exactly(wanted) => {
            let count = elements(tree, key).count();
            if count != wanted {
                return Err(format!("{tag} holds {count} elements, not {wanted}"));
            }
            Ok(())
        }
    }
}

/// Refuse a list whose page lies outside its rows.
pub fn check_page(tree: &Tree, key: Key) -> Result<()> {
    let node = tree.node(key);
    let number = |name| node.attr(name).and_then(|word| word.parse::<u64>().ok());
    let rows = elements(tree, key).count() as u64;
    match (number("start"), number("count")) {
        (Some(start), Some(count)) if start.saturating_add(rows) > count => Err(format!(
            "gui-list: {rows} rows from {start} are more than its count of {count}"
        )),
        _ => Ok(()),
    }
}
