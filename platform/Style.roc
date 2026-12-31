import Color

## A control dimension: intrinsic size, available space, or fixed pixels.
Length : [Auto, Fill, Px(U32)]

## How content outside a control's bounds is presented on one axis. Content
## that scrolls belongs in a `scroll`.
Overflow : [Visible, Clip]

## One side's inset. `Same` takes the element's `padding` scalar.
Inset : [Same, Px(U32)]

## The typeface family a string is set in. `Default` is the host's own
## proportional face; `Monospace` is the platform's fixed-pitch face, which is
## what columnar output and changing digits need.
FontFace : [Default, Monospace]

## How a string behaves when it is wider than the space it was given. `Wrap`
## reflows onto further lines, `NoWrap` keeps one line and lets overflow decide
## what happens to the rest, and `Ellipsis` keeps one line and ends it with a
## marker so a shortened value never looks complete.
TextOverflow : [Wrap, NoWrap, Ellipsis]

## Where a container places its children across its layout axis. `Default` keeps
## the element's own native alignment.
Align : [Default, Start, Center, End, Baseline, Stretch]

## How a container distributes its children along its layout axis. `Default`
## keeps the element's own native distribution.
Justify : [Default, Start, Center, End, Between, Around]

## Which edge the lines of a text start from or end at.
TextAlign : [Start, Center, End]

## A piece of `rich_text` with a look of its own. What it leaves unsaid is the
## look of the text around it.
Span := {
	text : Str,
	fg : Color.Color ?? Default,
	bg : Color.Color ?? Default,

	## 100 to 900, or 0 for the weight around it.
	weight : U32 ?? 0,
	monospace : Bool ?? Bool.False,
	italic : Bool ?? Bool.False,
	underline : Bool ?? Bool.False,
	strike : Bool ?? Bool.False,
}.{
	is_eq : _

	names : List(Str)
	names = ["fg", "bg", "font-weight", "font-face", "italic", "underline", "strike"]

	values : Span -> List([Absent, Present(Str)])
	values = |s| [
		Color.word(s.fg),
		Color.word(s.bg),
		number(s.weight, 0),
		if (s.monospace) Present("monospace") else Absent,
		if (s.italic) Present("true") else Absent,
		if (s.underline) Present("true") else Absent,
		if (s.strike) Present("true") else Absent,
	]
}

## Common visual properties. A zero value for `font_size` or `font_weight`
## selects the native default, and a non-zero `font_weight` is 100 through
## 900; `hover_bg` and `active_bg` apply during pointer interaction. A
## non-zero `shadow` is the blur radius of a soft drop shadow, offset down
## the surface by `shadow_y` and painted in `shadow_color` at
## `shadow_alpha` percent; `shadow: 0` paints none. `wrap` lets a row or a
## column continue on a further line when its children don't fit on one.
##
## `plain` takes away what a control or a panel is drawn with by itself:
## padding, border, corners, background, shadow, and the colors under a pointer
## and of a pressed toggle. Only what the style says is left, and the text has
## the color around it. The ring of the keyboard's focus stays.
##
## An element that is `Px` along its container's layout axis keeps that size.
## One that is `Fill` or grows takes the space that is left, and may become
## smaller than its content. `focus_color` is the ring around a control that
## has keyboard focus.
Style := {
	gap : U32 ?? 8,
	padding : U32 ?? 0,
	padding_top : Inset ?? Same,
	padding_right : Inset ?? Same,
	padding_bottom : Inset ?? Same,
	padding_left : Inset ?? Same,
	width : Length ?? Auto,
	height : Length ?? Auto,
	min_width : Length ?? Auto,
	min_height : Length ?? Auto,
	max_width : Length ?? Auto,
	max_height : Length ?? Auto,
	grow : Bool ?? False,
	bg : Color.Color ?? Default,
	hover_bg : Color.Color ?? Default,
	active_bg : Color.Color ?? Default,
	disabled_bg : Color.Color ?? Default,
	disabled_fg : Color.Color ?? Default,
	focus_color : Color.Color ?? Default,
	fg : Color.Color ?? Default,
	border_color : Color.Color ?? Default,
	border_width : U32 ?? 0,
	border_top : Inset ?? Same,
	border_right : Inset ?? Same,
	border_bottom : Inset ?? Same,
	border_left : Inset ?? Same,
	radius : U32 ?? 0,
	font_size : U32 ?? 0,
	font_weight : U32 ?? 0,
	shadow : U32 ?? 0,
	shadow_y : U32 ?? 0,
	shadow_color : Color.Color ?? Default,
	shadow_alpha : U32 ?? 100,
	font_face : FontFace ?? Default,
	text_overflow : TextOverflow ?? Wrap,
	overflow_x : Overflow ?? Visible,
	overflow_y : Overflow ?? Visible,
	align : Align ?? Default,
	justify : Justify ?? Default,
	wrap : Bool ?? False,
	text_align : TextAlign ?? Start,
	plain : Bool ?? False,
}.{
	is_eq : _

	TextAlign : TextAlign
	Span : Span
	Align : Align
	Color : Color.Color
	FontFace : FontFace
	Inset : Inset
	Justify : Justify
	Length : Length
	TextOverflow : TextOverflow
	Overflow : Overflow

	## Construct a fixed per-side inset.
	inset : U32 -> Inset
	inset = |value| Px(value)

	## Construct a fixed pixel length.
	px : U32 -> Length
	px = |value| Px(value)

	## The attribute names of a style, in the order of `values`.
	names : List(Str)
	names = [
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
	]

	## One word for each name. A property at its default is absent, so the
	## host's default and `Style`'s are the same by construction.
	values : Style -> List([Absent, Present(Str)])
	values = |s| [
		number(s.gap, 8),
		number(s.padding, 0),
		side(s.padding_top),
		side(s.padding_right),
		side(s.padding_bottom),
		side(s.padding_left),
		length(s.width),
		length(s.height),
		length(s.min_width),
		length(s.min_height),
		length(s.max_width),
		length(s.max_height),
		if (s.grow) Present("true") else Absent,
		Color.word(s.bg),
		Color.word(s.hover_bg),
		Color.word(s.active_bg),
		Color.word(s.disabled_bg),
		Color.word(s.fg),
		Color.word(s.disabled_fg),
		Color.word(s.focus_color),
		Color.word(s.border_color),
		number(s.border_width, 0),
		side(s.border_top),
		side(s.border_right),
		side(s.border_bottom),
		side(s.border_left),
		number(s.radius, 0),
		number(s.font_size, 0),
		number(s.font_weight, 0),
		match s.font_face {
			Default => Absent
			Monospace => Present("monospace")
		},
		match s.text_overflow {
			Wrap => Absent
			NoWrap => Present("nowrap")
			Ellipsis => Present("ellipsis")
		},
		number(s.shadow, 0),
		number(s.shadow_y, 0),
		Color.word(s.shadow_color),
		number(s.shadow_alpha, 100),
		overflow(s.overflow_x),
		overflow(s.overflow_y),
		match s.align {
			Default => Absent
			Start => Present("start")
			Center => Present("center")
			End => Present("end")
			Baseline => Present("baseline")
			Stretch => Present("stretch")
		},
		match s.justify {
			Default => Absent
			Start => Present("start")
			Center => Present("center")
			End => Present("end")
			Between => Present("between")
			Around => Present("around")
		},
		if (s.wrap) Present("true") else Absent,
		match s.text_align {
			Start => Absent
			Center => Present("center")
			End => Present("end")
		},
		if (s.plain) Present("true") else Absent,
	]
}

number : U32, U32 -> [Absent, Present(Str)]
number = |value, usual| if (value == usual) Absent else Present(value.to_str())

side : Inset -> [Absent, Present(Str)]
side = |inset| match inset {
	Same => Absent
	Px(value) => Present(value.to_str())
}

length : Length -> [Absent, Present(Str)]
length = |value| match value {
	Auto => Absent
	Fill => Present("fill")
	Px(pixels) => Present(pixels.to_str())
}

overflow : Overflow -> [Absent, Present(Str)]
overflow = |value| match value {
	Visible => Absent
	Clip => Present("clip")
}

expect Style.values({}).len() == Style.names.len()
expect Style.values({}).all(|word| word == Absent)
expect Style.values({ gap: 0, width: Fill, bg: 0x102030 }).keep_if(|word| word != Absent) == [Present("0"), Present("fill"), Present("#102030")]
