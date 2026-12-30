//! Style attributes to GPUI styles. `Style.roc` writes the words.

use gpui::{
    AlignItems, BoxShadow, DefiniteLength, Div, FlexDirection, FontWeight, Hsla,
    InteractiveElement, JustifyContent, Length, Overflow, Pixels, Rgba, SharedString, Stateful,
    StatefulInteractiveElement, StyleRefinement, Styled, TextOverflow, WhiteSpace, point, px,
    relative, rgb,
};
use roc_gui_wire::Result;
use roc_gui_wire::tree::Node;

/// What a node inherits from the window rather than from its attributes.
#[derive(Clone, Copy)]
pub struct Surround {
    pub dark: bool,
}

fn hex(word: &str) -> Option<u32> {
    let digits = word.strip_prefix('#')?;
    (digits.len() == 6).then(|| u32::from_str_radix(digits, 16).ok())?
}

/// `#rrggbb`, or `#rrggbb/#rrggbb` for light and dark.
fn color(word: &str, dark: bool) -> Option<Rgba> {
    let word = match word.split_once('/') {
        Some((light, night)) => {
            hex(light)?;
            hex(night)?;
            if dark { night } else { light }
        }
        None => word,
    };
    hex(word).map(rgb)
}

fn number(word: &str) -> Option<f32> {
    word.parse::<u32>().ok().map(|value| value as f32)
}

fn length(word: &str) -> Option<Length> {
    match word {
        "fill" => Some(relative(1.).into()),
        _ => number(word).map(|value| px(value).into()),
    }
}

fn definite(pixels: f32) -> DefiniteLength {
    px(pixels).into()
}

/// Refuse a value that no style word means.
pub fn check(node: &Node) -> Result<()> {
    for (name, word) in &node.attrs {
        let known = match name.as_str() {
            "gap" | "padding" | "padding-top" | "padding-right" | "padding-bottom"
            | "padding-left" | "border-width" | "border-top" | "border-right" | "border-bottom"
            | "border-left" | "radius" | "font-size" | "font-weight" | "shadow" | "shadow-y"
            | "shadow-alpha" | "open-width" | "open-height" => number(word).is_some(),
            "width" | "height" | "min-width" | "min-height" | "max-width" | "max-height" => {
                length(word).is_some()
            }
            "bg" | "hover-bg" | "active-bg" | "disabled-bg" | "fg" | "disabled-fg"
            | "focus-color" | "border-color" | "shadow-color" => color(word, false).is_some(),
            "grow" | "enabled" => matches!(word.as_str(), "true" | "false"),
            "overflow-x" | "overflow-y" => matches!(word.as_str(), "clip" | "scroll"),
            "align" => matches!(
                word.as_str(),
                "start" | "center" | "end" | "baseline" | "stretch"
            ),
            "justify" => matches!(
                word.as_str(),
                "start" | "center" | "end" | "between" | "around"
            ),
            "font-face" => word == "monospace",
            "text-overflow" => matches!(word.as_str(), "nowrap" | "ellipsis"),
            _ => true,
        };
        if !known {
            return Err(format!("{name} can't be {word:?}"));
        }
    }
    Ok(())
}

pub fn monospace() -> SharedString {
    if cfg!(target_os = "macos") {
        "Menlo".into()
    } else if cfg!(target_os = "windows") {
        "Consolas".into()
    } else if cfg!(target_family = "wasm") {
        // The browser offers no installed fonts, so the page brings this one.
        "Lilex".into()
    } else {
        "monospace".into()
    }
}

/// Lay out and paint `node`'s style onto a container.
pub fn apply(
    element: Stateful<Div>,
    node: &Node,
    surround: Surround,
    direction: FlexDirection,
    enabled: bool,
) -> Stateful<Div> {
    let paint = |name: &str| node.attr(name).and_then(|word| color(word, surround.dark));
    let count = |name: &str| node.attr(name).and_then(number);
    let extent = |name: &str| node.attr(name).and_then(length);

    let gap = definite(count("gap").unwrap_or(8.));
    let mut element = element.flex();
    let style = element.style();
    style.flex_direction = Some(direction);
    style.gap.width = Some(gap);
    style.gap.height = Some(gap);
    if let Some(all) = count("padding") {
        let all = Some(definite(all));
        (
            style.padding.top,
            style.padding.right,
            style.padding.bottom,
            style.padding.left,
        ) = (all, all, all, all);
    }
    let sides = [
        (&mut style.padding.top, "padding-top"),
        (&mut style.padding.right, "padding-right"),
        (&mut style.padding.bottom, "padding-bottom"),
        (&mut style.padding.left, "padding-left"),
    ];
    for (side, name) in sides {
        if let Some(value) = count(name) {
            *side = Some(definite(value));
        }
    }
    let extents = [
        (&mut style.size.width, "width"),
        (&mut style.size.height, "height"),
        (&mut style.min_size.width, "min-width"),
        (&mut style.min_size.height, "min-height"),
        (&mut style.max_size.width, "max-width"),
        (&mut style.max_size.height, "max-height"),
    ];
    for (side, name) in extents {
        if let Some(value) = extent(name) {
            *side = Some(value);
        }
    }
    if node.attr("grow") == Some("true") {
        style.flex_grow = Some(1.);
        style.flex_shrink = Some(1.);
        style.flex_basis = Some(relative(0.).into());
    }
    if let Some(all) = count("border-width") {
        let all = Some(px(all).into());
        (
            style.border_widths.top,
            style.border_widths.right,
            style.border_widths.bottom,
            style.border_widths.left,
        ) = (all, all, all, all);
    }
    let borders = [
        (&mut style.border_widths.top, "border-top"),
        (&mut style.border_widths.right, "border-right"),
        (&mut style.border_widths.bottom, "border-bottom"),
        (&mut style.border_widths.left, "border-left"),
    ];
    for (side, name) in borders {
        if let Some(value) = count(name) {
            *side = Some(px(value).into());
        }
    }
    if let Some(value) = paint("border-color") {
        style.border_color = Some(value.into());
    }
    style.align_items = match node.attr("align") {
        Some("start") => Some(AlignItems::FlexStart),
        Some("center") => Some(AlignItems::Center),
        Some("end") => Some(AlignItems::FlexEnd),
        Some("baseline") => Some(AlignItems::Baseline),
        Some("stretch") => Some(AlignItems::Stretch),
        _ => style.align_items,
    };
    style.justify_content = match node.attr("justify") {
        Some("start") => Some(JustifyContent::FlexStart),
        Some("center") => Some(JustifyContent::Center),
        Some("end") => Some(JustifyContent::FlexEnd),
        Some("between") => Some(JustifyContent::SpaceBetween),
        Some("around") => Some(JustifyContent::SpaceAround),
        _ => style.justify_content,
    };
    let clip = |name: &str| {
        node.attr(name).map(|word| {
            if word == "scroll" {
                Overflow::Scroll
            } else {
                Overflow::Hidden
            }
        })
    };
    if let Some(value) = clip("overflow-x") {
        style.overflow.x = Some(value);
    }
    if let Some(value) = clip("overflow-y") {
        style.overflow.y = Some(value);
    }
    type_of(style, node, surround);

    if let Some(radius) = count("radius") {
        element = element.rounded(px(radius));
    }
    if let Some(value) = paint("bg") {
        element = element.bg(value);
    }
    if let Some(blur) = count("shadow") {
        let mut shade: Hsla = paint("shadow-color").unwrap_or(rgb(0)).into();
        shade.a = count("shadow-alpha").unwrap_or(100.) / 100.;
        element = element.shadow(vec![BoxShadow {
            color: shade,
            offset: point(px(0.), px(count("shadow-y").unwrap_or(0.))),
            blur_radius: px(blur),
            spread_radius: px(0.),
            inset: false,
        }]);
    }
    if enabled {
        if let Some(value) = paint("hover-bg") {
            element = element.hover(|style| style.bg(value));
        }
        if let Some(value) = paint("active-bg") {
            element = element.active(|style| style.bg(value));
        }
    } else {
        if let Some(value) = paint("disabled-bg") {
            element = element.bg(value);
        }
        if let Some(value) = paint("disabled-fg") {
            element = element.text_color(value);
        }
    }
    element
}

/// The type a node sets for itself and everything inside it.
fn type_of(style: &mut StyleRefinement, node: &Node, surround: Surround) {
    let text = &mut style.text;
    if let Some(value) = node.attr("fg").and_then(|word| color(word, surround.dark)) {
        text.color = Some(value.into());
    }
    if let Some(size) = node.attr("font-size").and_then(number) {
        let size: Pixels = px(size);
        text.font_size = Some(size.into());
    }
    if let Some(weight) = node.attr("font-weight").and_then(number) {
        text.font_weight = Some(FontWeight(weight));
    }
    if node.attr("font-face").is_some() {
        text.font_family = Some(monospace());
    }
    match node.attr("text-overflow") {
        Some("nowrap") => text.white_space = Some(WhiteSpace::Nowrap),
        Some("ellipsis") => {
            text.white_space = Some(WhiteSpace::Nowrap);
            text.text_overflow = Some(TextOverflow::Truncate("…".into()));
        }
        _ => {}
    }
}

/// The host's own button, under whatever the application's style says.
pub fn button(
    element: Stateful<Div>,
    surround: Surround,
    enabled: bool,
    node: &Node,
) -> Stateful<Div> {
    let (face, over, down, line, ink) = if surround.dark {
        (0x3a3a3c, 0x48484a, 0x2c2c2e, 0x545458, 0xf2f2f7)
    } else {
        (0xffffff, 0xf2f2f7, 0xe5e5ea, 0xc6c6c8, 0x1c1c1e)
    };
    let element = element
        .items_center()
        .justify_center()
        .px(px(12.))
        .py(px(6.))
        .rounded(px(6.))
        .border_1()
        .border_color(rgb(line))
        .bg(rgb(face))
        .text_color(rgb(ink));
    if enabled {
        // GPUI takes one hover and one active style, so the host's own yield.
        let mut element = element.cursor_pointer();
        if node.attr("hover-bg").is_none() && node.attr("bg").is_none() {
            element = element.hover(|style| style.bg(rgb(over)));
        }
        if node.attr("active-bg").is_none() && node.attr("bg").is_none() {
            element = element.active(|style| style.bg(rgb(down)));
        }
        element
    } else {
        element.opacity(0.5)
    }
}
