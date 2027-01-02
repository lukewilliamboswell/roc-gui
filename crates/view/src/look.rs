//! Style attributes to GPUI styles. `Style.roc` writes the words.

use gpui::{
    AlignItems, App, BoxShadow, DefiniteLength, Div, FlexDirection, FlexWrap, FontWeight, Hsla,
    InteractiveElement, JustifyContent, Length, Overflow, Pixels, Rgba, SharedString, Stateful,
    StyleRefinement, Styled, TextAlign, TextOverflow, WhiteSpace, point, px, relative, rgb, rgba,
};
use roc_gui_wire::Result;
use roc_gui_wire::tree::Node;

/// The host's own colors, for whatever the application leaves unsaid.
#[derive(Clone, Copy)]
pub struct Theme {
    pub dark: bool,
    pub paper: Rgba,
    pub ink: Rgba,
    /// Text that says less, such as a placeholder.
    pub faint: Rgba,
    /// A scrollbar's thumb, which lies over the content.
    pub thumb: Rgba,
    pub line: Rgba,
    /// The face of a control, and the face under a pointer and a press.
    pub face: Rgba,
    pub over: Rgba,
    pub down: Rgba,
    /// What is checked, chosen or focused.
    pub accent: Rgba,
    pub on_accent: Rgba,
    /// A panel that floats above the window.
    pub panel: Rgba,
}

impl Theme {
    pub fn new(dark: bool) -> Self {
        if dark {
            Self {
                dark,
                paper: rgb(0x1c1c1e),
                ink: rgb(0xf2f2f7),
                faint: rgb(0x98989f),
                thumb: rgba(0x98989f99),
                line: rgb(0x5c5c61),
                face: rgb(0x3a3a3c),
                over: rgb(0x48484a),
                down: rgb(0x2c2c2e),
                accent: rgb(0x3d9bff),
                on_accent: rgb(0x0b1620),
                panel: rgb(0x2c2c2e),
            }
        } else {
            Self {
                dark,
                paper: rgb(0xffffff),
                ink: rgb(0x1c1c1e),
                faint: rgb(0x6c6c72),
                thumb: rgba(0x6c6c7299),
                line: rgb(0xb4b4ba),
                face: rgb(0xffffff),
                over: rgb(0xf0f0f4),
                down: rgb(0xe2e2e8),
                accent: rgb(0x0a66d6),
                on_accent: rgb(0xffffff),
                panel: rgb(0xffffff),
            }
        }
    }
}

/// The families that text is set in.
#[derive(Clone)]
pub struct Fonts {
    pub text: SharedString,
    pub monospace: SharedString,
}

impl Fonts {
    /// GPUI falls back to a family's regular weight when it lacks the family
    /// it was asked for, and its own default is missing from most Linux
    /// systems. A family that is installed keeps every weight.
    pub fn new(cx: &App) -> Self {
        if cfg!(target_os = "macos") {
            return Self {
                text: ".SystemUIFont".into(),
                monospace: "Menlo".into(),
            };
        }
        if cfg!(target_os = "windows") {
            return Self {
                text: ".SystemUIFont".into(),
                monospace: "Consolas".into(),
            };
        }
        let installed = cx.text_system().all_font_names();
        let first = |wanted: &[&'static str], usual: &'static str| -> SharedString {
            wanted
                .iter()
                .find(|&&family| installed.iter().any(|name| name == family))
                .copied()
                .unwrap_or(usual)
                .into()
        };
        Self {
            text: first(
                &[
                    "IBM Plex Sans",
                    "Adwaita Sans",
                    "Inter",
                    "Cantarell",
                    "Ubuntu",
                    "Noto Sans",
                    "Open Sans",
                    "Roboto",
                    "DejaVu Sans",
                    "Liberation Sans",
                ],
                // A page brings its own fonts.
                if cfg!(target_family = "wasm") {
                    "IBM Plex Sans"
                } else {
                    ".SystemUIFont"
                },
            ),
            monospace: first(
                &[
                    "Lilex",
                    "Adwaita Mono",
                    "Ubuntu Mono",
                    "Noto Sans Mono",
                    "DejaVu Sans Mono",
                    "Liberation Mono",
                    "IBM Plex Mono",
                ],
                if cfg!(target_family = "wasm") {
                    "Lilex"
                } else {
                    "monospace"
                },
            ),
        }
    }
}

/// What a node's place in the tree says about its size.
#[derive(Clone, Copy, PartialEq)]
pub struct Around {
    /// Whether the container's inner width and height are known before its
    /// content is.
    pub width: bool,
    pub height: bool,
    /// The container's layout axis.
    pub along: FlexDirection,
    /// Whether the container stretches a child across the layout axis.
    pub stretch: bool,
    /// Whether the child takes the whole container, whatever its style says.
    pub fills: bool,
    /// Whether the container is as long as its content, and scrolls it.
    pub loose: bool,
}

impl Around {
    /// The whole of a box whose size is known.
    pub const FILLED: Self = Self {
        width: true,
        height: true,
        along: FlexDirection::Column,
        stretch: true,
        fills: true,
        loose: false,
    };

    /// A place that says nothing.
    pub const FREE: Self = Self {
        width: false,
        height: false,
        along: FlexDirection::Column,
        stretch: false,
        fills: false,
        loose: false,
    };

    /// Whether the width and the height of `node` follow from its place and
    /// its style alone.
    pub fn settles(&self, node: &Node) -> (bool, bool) {
        if self.fills {
            return (self.width, self.height);
        }
        let row = self.along == FlexDirection::Row;
        let side = |name: &str, known: bool, main: bool| match node.attr(name) {
            Some("fill") => known,
            Some(_) => true,
            None if main => known && !self.loose && node.attr("grow") == Some("true"),
            None => known && self.stretch,
        };
        (
            side("width", self.width, row),
            side("height", self.height, !row),
        )
    }

    /// What `node`, laid out here along `along`, is to its children.
    pub fn within(&self, node: &Node, along: FlexDirection) -> Self {
        let (width, height) = self.settles(node);
        Self {
            width,
            height,
            along,
            stretch: matches!(node.attr("align"), None | Some("stretch"))
                && node.attr("wrap").is_none(),
            fills: false,
            loose: false,
        }
    }
}

fn hex(word: &str) -> Option<u32> {
    let digits = word.strip_prefix('#')?;
    (digits.len() == 6).then(|| u32::from_str_radix(digits, 16).ok())?
}

/// `#rrggbb`, or `#rrggbb/#rrggbb` for light and dark.
pub fn color(word: &str, dark: bool) -> Option<Rgba> {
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

pub fn number(word: &str) -> Option<f32> {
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
pub fn check(name: &str, word: &str) -> Result<()> {
    let known = match name {
        "gap" | "padding" | "padding-top" | "padding-right" | "padding-bottom" | "padding-left"
        | "border-width" | "border-top" | "border-right" | "border-bottom" | "border-left"
        | "radius" | "font-size" | "font-weight" | "shadow" | "shadow-y" | "shadow-alpha" => {
            number(word).is_some()
        }
        "width" | "height" | "min-width" | "min-height" | "max-width" | "max-height" => {
            length(word).is_some()
        }
        "bg" | "hover-bg" | "active-bg" | "disabled-bg" | "fg" | "disabled-fg" | "focus-color"
        | "border-color" | "shadow-color" => color(word, false).is_some(),
        "grow" => matches!(word, "true" | "false"),
        "overflow-x" | "overflow-y" => word == "clip",
        "wrap" | "plain" => word == "true",
        "text-align" => matches!(word, "center" | "end"),
        "align" => matches!(word, "start" | "center" | "end" | "baseline" | "stretch"),
        "justify" => matches!(word, "start" | "center" | "end" | "between" | "around"),
        "font-face" => word == "monospace",
        "text-overflow" => matches!(word, "nowrap" | "ellipsis"),
        _ => false,
    };
    if known {
        Ok(())
    } else {
        Err(format!("{name} can't be {word:?}"))
    }
}

/// The size of `node` and its part in its container's layout.
pub fn outer(style: &mut StyleRefinement, node: &Node, around: Around) {
    if around.fills {
        if around.width {
            style.size.width = Some(relative(1.).into());
        }
        if around.height {
            style.size.height = Some(relative(1.).into());
        }
        style.min_size.width = Some(px(0.).into());
        style.min_size.height = Some(px(0.).into());
        return;
    }
    let extent = |name: &str| node.attr(name).and_then(length);
    let row = around.along == FlexDirection::Row;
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
    let grows = node.attr("grow") == Some("true");
    if grows {
        style.flex_grow = Some(1.);
        style.flex_shrink = Some(1.);
        style.flex_basis = Some(relative(0.).into());
    }
    let (main, least, name) = if row {
        ("width", &mut style.min_size.width, "min-width")
    } else {
        ("height", &mut style.min_size.height, "min-height")
    };
    match node.attr(main) {
        // What takes the space that is left must be able to take less than
        // its content.
        _ if grows => {
            if node.attr(name).is_none() {
                *least = Some(px(0.).into());
            }
        }
        Some("fill") => {
            if node.attr(name).is_none() {
                *least = Some(px(0.).into());
            }
        }
        Some(_) => style.flex_shrink = Some(0.),
        None => {}
    }
    if around.loose {
        style.flex_shrink = Some(0.);
    }
}

/// Where `node` puts its children.
pub fn place(style: &mut StyleRefinement, node: &Node) {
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
}

/// What a control is doing, as far as its paint is concerned.
#[derive(Clone, Copy, PartialEq)]
pub enum State {
    Idle,
    /// A pointer holds it down.
    Held,
    Disabled,
}

/// Paint `node` and lay out what is inside it.
pub fn inner(
    element: Stateful<Div>,
    node: &Node,
    theme: &Theme,
    fonts: &Fonts,
    direction: FlexDirection,
    state: State,
) -> Stateful<Div> {
    let paint = |name: &str| node.attr(name).and_then(|word| color(word, theme.dark));
    let count = |name: &str| node.attr(name).and_then(number);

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
    place(style, node);
    if node.attr("wrap").is_some() {
        style.flex_wrap = Some(FlexWrap::Wrap);
    }
    if node.attr("overflow-x").is_some() {
        style.overflow.x = Some(Overflow::Hidden);
    }
    if node.attr("overflow-y").is_some() {
        style.overflow.y = Some(Overflow::Hidden);
    }
    type_of(style, node, theme, fonts);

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
    match state {
        State::Idle => {
            if let Some(value) = paint("hover-bg") {
                element = element.hover(|style| style.bg(value));
            }
        }
        State::Held => {
            if let Some(value) = paint("active-bg") {
                element = element.bg(value);
            }
        }
        State::Disabled => {
            if let Some(value) = paint("disabled-bg") {
                element = element.bg(value);
            }
            if let Some(value) = paint("disabled-fg") {
                element = element.text_color(value);
            }
        }
    }
    element
}

/// The type a node sets for itself and everything inside it.
fn type_of(style: &mut StyleRefinement, node: &Node, theme: &Theme, fonts: &Fonts) {
    let text = &mut style.text;
    if let Some(value) = node.attr("fg").and_then(|word| color(word, theme.dark)) {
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
        text.font_family = Some(fonts.monospace.clone());
    }
    match node.attr("text-overflow") {
        Some("nowrap") => text.white_space = Some(WhiteSpace::Nowrap),
        Some("ellipsis") => {
            text.white_space = Some(WhiteSpace::Nowrap);
            text.text_overflow = Some(TextOverflow::Truncate("…".into()));
        }
        _ => {}
    }
    match node.attr("text-align") {
        Some("center") => text.text_align = Some(TextAlign::Center),
        Some("end") => text.text_align = Some(TextAlign::Right),
        _ => {}
    }
}

/// Whether the host draws nothing around the content of `node`.
pub fn is_plain(node: &Node) -> bool {
    node.attr("plain").is_some()
}

/// The host's own face of a control, under whatever its style says. One that
/// is `on` has another color, which hovering does not change.
pub fn face(
    element: Stateful<Div>,
    theme: &Theme,
    state: State,
    node: &Node,
    on: bool,
) -> Stateful<Div> {
    let over = theme.over;
    let element = element.items_center();
    if is_plain(node) {
        return if state == State::Disabled {
            element.opacity(0.5)
        } else {
            element
        };
    }
    let element = element
        .px(px(12.))
        .py(px(6.))
        .rounded(px(6.))
        .border_1()
        .border_color(theme.line)
        .bg(if state == State::Held {
            theme.down
        } else {
            theme.face
        })
        .text_color(theme.ink);
    match state {
        State::Disabled => element.opacity(0.5),
        // GPUI takes one hover style, so the host's own yields.
        State::Idle if !on && node.attr("hover-bg").is_none() && node.attr("bg").is_none() => {
            element.hover(move |style| style.bg(over))
        }
        _ => element,
    }
}
