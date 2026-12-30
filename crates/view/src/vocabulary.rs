//! The elements that `TeaUi` and `SignalsUi` build, and what each may carry.
//! An unknown name is an error: a misspelling must not become a control that
//! silently ignores its application.

use gpui::Role;
use roc_gui_wire::Result;
use roc_gui_wire::tree::{Kind, Node};

/// Attributes that every element takes, as `Style.names` lists them.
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
];

/// One element of the vocabulary.
pub struct Element {
    pub tag: &'static str,
    pub attrs: &'static [&'static str],
    pub events: &'static [&'static str],
    /// What the element is to assistive technology and to a locator.
    pub role: Option<Role>,
    /// The role's name in a specification.
    pub role_name: &'static str,
    /// Whether the text inside is the element's name when it has no label.
    pub named_by_text: bool,
    /// Whether the keyboard can reach it.
    pub focusable: bool,
}

pub const ELEMENTS: &[Element] = &[
    Element {
        tag: "gui-window",
        attrs: &["title", "open-width", "open-height"],
        events: &[],
        role: Some(Role::Window),
        role_name: "window",
        named_by_text: false,
        focusable: false,
    },
    Element {
        tag: "gui-column",
        attrs: &["label"],
        events: &[],
        role: Some(Role::Group),
        role_name: "group",
        named_by_text: false,
        focusable: false,
    },
    Element {
        tag: "gui-row",
        attrs: &["label"],
        events: &[],
        role: Some(Role::Group),
        role_name: "group",
        named_by_text: false,
        focusable: false,
    },
    Element {
        tag: "gui-text",
        attrs: &[],
        events: &[],
        role: Some(Role::Label),
        role_name: "text",
        named_by_text: true,
        focusable: false,
    },
    Element {
        tag: "gui-button",
        attrs: &["label", "enabled"],
        events: &["click"],
        role: Some(Role::Button),
        role_name: "button",
        named_by_text: true,
        focusable: true,
    },
    Element {
        tag: "gui-shortcut",
        attrs: &["keymap-down"],
        events: &["keydown"],
        role: None,
        role_name: "shortcut",
        named_by_text: false,
        focusable: false,
    },
];

pub fn element(tag: &str) -> Option<&'static Element> {
    ELEMENTS.iter().find(|element| element.tag == tag)
}

/// Refuse a node that the view could not draw faithfully.
pub fn check(node: &Node) -> Result<()> {
    let Kind::Element(tag) = &node.kind else {
        return Ok(());
    };
    let known = element(tag).ok_or_else(|| format!("unknown element {tag:?}"))?;
    for name in node.attrs.keys() {
        if !known.attrs.contains(&name.as_str()) && !STYLE.contains(&name.as_str()) {
            return Err(format!("{tag} has no attribute {name:?}"));
        }
    }
    for name in node.events() {
        if !known.events.contains(&name) {
            return Err(format!("{tag} has no event {name:?}"));
        }
    }
    crate::look::check(node).map_err(|error| format!("{tag}: {error}"))
}
