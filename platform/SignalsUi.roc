import Color
import FileInternal
import GivenInternal
import Image
import Input
import InputWords
import Layout
import Shape
import Signals exposing [Elem, HandlerOf, Signal]
import Style
import Words
import engine.Engine as Upstream
import engine.EngineHost

## The user interface vocabulary for `Signals` programs. `TeaUi` has the same
## builders and produces the same elements, with values in place of signals.
##
## A control takes its subject first and its props second. A container takes
## its props first and its children last.
##
## Some props are common to many builders:
##
## - `label` is what assistive technology and specifications call an element,
##   when the text it shows does not say enough.
## - `tooltip` appears while the pointer rests on the element.
## - `ref` is the name that `Effect.Focus`, `ScrollIntoView` and `ScrollTo` use.
## - `restyle` is a style that follows state, in place of the fixed `style`.
##   Only the properties that change are sent.
##
## A control shows the value that the program gives it. When a person changes
## it, the program hears the new value and decides whether to take it.
SignalsUi := [].{

	Style : Style.Style

	Color : Color.Color

	## A style that follows state.
	Restyle(ctx) : [Fixed, Follows(Signal(ctx, Style.Style))]

	## What an event does, for events that a program may leave alone.
	On(ctx, a) : [Ignored, Handled(HandlerOf(ctx, a))]

	WindowProps(ctx) := {
		title : Signal(ctx, Str),
		width : U32 ?? 960,
		height : U32 ?? 640,

		## `System` draws in light or dark as the person's system does. The
		## others are for an application that lets them choose.
		appearance : Signal(ctx, [System, Light, Dark]) ?? Signals.const(System),
		style : Style.Style ?? {},
		restyle : Restyle(ctx) ?? Fixed,
	}

	## The application's window. The root of a view is a window.
	window : WindowProps(ctx), List(Elem(ctx)) -> Elem(ctx)
	window = |props, kids|
		Upstream.element(
			"gui-window",
			[
				Upstream.attr_s("title", props.title),
				Upstream.attr("open-width", props.width.to_str()),
				Upstream.attr("open-height", props.height.to_str()),
				word_s("appearance", props.appearance, Words.appearance),
				styled(props.style, props.restyle),
			],
			kids,
		)

	BoxProps(ctx) := {
		## What assistive technology and specifications call this region.
		label : Signal(ctx, Str) ?? Signals.const(""),
		tooltip : Signal(ctx, Str) ?? Signals.const(""),

		## Hears presses inside the box. A press on a control belongs to the
		## control and is not heard here.
		on_pointer : On(ctx, Input.Press) ?? Ignored,

		## Hears whether the pointer is inside the box.
		on_hover : On(ctx, Bool) ?? Ignored,

		## Hears the box's size when it is first laid out and when it changes.
		on_size : On(ctx, Layout.Size) ?? Ignored,
		style : Style.Style ?? {},
		restyle : Restyle(ctx) ?? Fixed,
		ref : Signal(ctx, Str) ?? Signals.const(""),
	}

	## Children laid out from top to bottom.
	column : BoxProps(ctx), List(Elem(ctx)) -> Elem(ctx)
	column = |props, kids| box("gui-column", props, kids)

	## Children laid out along the reading direction.
	row : BoxProps(ctx), List(Elem(ctx)) -> Elem(ctx)
	row = |props, kids| box("gui-row", props, kids)

	## Children laid over each other. The first child gives the stack its size.
	## Each later child is placed over it by the stack's `align` and `justify`.
	stack : BoxProps(ctx), List(Elem(ctx)) -> Elem(ctx)
	stack = |props, kids| box("gui-stack", props, kids)

	ScrollProps(ctx) := {
		axis : [Across, Down, Both] ?? Down,
		label : Signal(ctx, Str) ?? Signals.const(""),
		style : Style.Style ?? {},
		restyle : Restyle(ctx) ?? Fixed,
		ref : Signal(ctx, Str) ?? Signals.const(""),
	}

	## A window onto children that can be larger than it is. It scrolls by
	## wheel, by dragging its scrollbar, and by the arrow, page, Home and End
	## keys.
	scroll : ScrollProps(ctx), List(Elem(ctx)) -> Elem(ctx)
	scroll = |props, kids|
		make("gui-scroll", props, [word_s("label", props.label, Words.some), fixed("axis", Words.axis(props.axis, Down))], kids)

	SplitProps(ctx) := {
		label : Signal(ctx, Str),

		## The size of `pane` along the split.
		size : Signal(ctx, U32),
		min : U32 ?? 0,
		max : U32 ?? 100_000,

		## How far an arrow key moves the divider.
		step : U32 ?? 16,
		axis : [Across, Down] ?? Across,
		pane : [First, Second] ?? First,

		## Whether `pane` folds away when it is dragged well below `min`.
		collapsible : Bool ?? Bool.False,
		collapsed : Signal(ctx, Bool) ?? Signals.const(Bool.False),
		on_resize : HandlerOf(ctx, Input.Resize),
		style : Style.Style ?? {},
		restyle : Restyle(ctx) ?? Fixed,
	}

	## Two panes with a divider that a person can move, by pointer or with the
	## arrow keys. `pane` has the size it is given and the other takes the rest.
	split : SplitProps(ctx), Elem(ctx), Elem(ctx) -> Elem(ctx)
	split = |props, first, second| {
		facts = { size: props.size, collapsed: props.collapsed }.Signal.map(|{ size, collapsed }| { size, min: props.min, max: props.max, step: props.step, axis: props.axis, pane: props.pane, collapsible: props.collapsible, collapsed })
		Upstream.element(
			"gui-split",
			[
				EngineHost.attrs_s(facts, attr_names(Words.split_names), Words.split),
				word_s("label", props.label, Words.some),
				text_event("resize", props.on_resize, InputWords.read_resize),
				styled(props.style, props.restyle),
			],
			[first, second],
		)
	}

	DividerProps(ctx) := {
		style : Style.Style ?? {},
		restyle : Restyle(ctx) ?? Fixed,
	}

	## A thin line across its container.
	divider : DividerProps(ctx) -> Elem(ctx)
	divider = |props| Upstream.element("gui-divider", [styled(props.style, props.restyle)], [])

	## Takes the space that is left, and so pushes its neighbors apart.
	spacer : () -> Elem(ctx)
	spacer = || Upstream.element("gui-spacer", [], [])

	ListProps(ctx) := {
		label : Signal(ctx, Str),

		## `Whole` when the children are all the rows. Otherwise the children are
		## the rows from `start`, out of `count`.
		page : Signal(ctx, [Whole, Page({ start : U64, count : U64 })]) ?? Signals.const(Whole),

		## Hears which rows the list needs, when it needs others than it has.
		on_window : On(ctx, Input.Window) ?? Ignored,

		## A guess at the height of a row that has not been drawn yet.
		row_height : U32 ?? 28,

		## Scrolls to this row when it changes.
		reveal : Signal(ctx, [Nowhere, Row(U64)]) ?? Signals.const(Nowhere),
		style : Style.Style ?? {},
		restyle : Restyle(ctx) ?? Fixed,
		ref : Signal(ctx, Str) ?? Signals.const(""),
	}

	## A list that draws only the rows in sight and a few around them, so it can
	## be very long. Rows may differ in height. Make the rows with
	## `Signals.each`: the row at the top of the list stays where it is when rows
	## above it come or go.
	list : ListProps(ctx), List(Elem(ctx)) -> Elem(ctx)
	list = |props, rows|
		make(
			"gui-list",
			props,
			[
				EngineHost.attrs_s(props.page, attr_names(["start", "count"]), Words.page),
				word_s("label", props.label, Words.some),
				fixed("row-height", Words.number(props.row_height)),
				word_s("reveal", props.reveal, Words.reveal),
			].concat(read_event("window", props.on_window, InputWords.read_window)),
			rows,
		)

	PopoverProps(ctx) := {
		label : Signal(ctx, Str) ?? Signals.const(""),

		## `OnHover` shows the panel while the pointer or keyboard focus is on
		## the anchor.
		open : Signal(ctx, [Closed, Open, OnHover]) ?? Signals.const(Closed),
		placement : [Below, Above, Before, After] ?? Below,

		## Hears Escape and a press outside an `Open` panel.
		on_close : On(ctx, Str) ?? Ignored,

		## The style of the panel.
		style : Style.Style ?? {},
		restyle : Restyle(ctx) ?? Fixed,
	}

	## A panel beside `anchor` that floats above the rest of the window.
	popover : PopoverProps(ctx), Elem(ctx), List(Elem(ctx)) -> Elem(ctx)
	popover = |props, anchor, kids|
		Upstream.element(
			"gui-popover",
			[
				word_s("label", props.label, Words.some),
				word_s("show", props.open, Words.show),
				fixed("placement", Words.placement(props.placement)),
				styled(props.style, props.restyle),
			].concat(tap_event("close", props.on_close)),
			[anchor].concat(kids),
		)

	DialogProps(ctx) := {
		label : Signal(ctx, Str),

		## Hears Escape and a press outside the dialog.
		on_close : On(ctx, Str) ?? Ignored,
		style : Style.Style ?? {},
		restyle : Restyle(ctx) ?? Fixed,
	}

	## A panel in the middle of the window that has to be dealt with first. It
	## is open while it is part of the view. Keyboard focus stays inside it, and
	## returns to where it was afterwards.
	dialog : DialogProps(ctx), List(Elem(ctx)) -> Elem(ctx)
	dialog = |props, kids|
		Upstream.element("gui-dialog", [word_s("label", props.label, Words.some), styled(props.style, props.restyle)].concat(tap_event("close", props.on_close)), kids)

	TextProps(ctx) := {
		tooltip : Signal(ctx, Str) ?? Signals.const(""),
		style : Style.Style ?? {},
		restyle : Restyle(ctx) ?? Fixed,
		ref : Signal(ctx, Str) ?? Signals.const(""),
	}

	## Text that a person reads.
	text : Signal(ctx, Str), TextProps(ctx) -> Elem(ctx)
	text = |content, props| make("gui-text", props, [word_s("tooltip", props.tooltip, Words.some)], [Upstream.text_s(content)])

	## One text whose pieces look different. It wraps as one text does.
	rich_text : Signal(ctx, List(Style.Span)), TextProps(ctx) -> Elem(ctx)
	rich_text = |spans, props|
		make(
			"gui-text",
			props,
			[word_s("tooltip", props.tooltip, Words.some)],
			[
				Signals.each(
					spans.map(Signals.Rows.by_position),
					|span| Upstream.element("gui-span", [EngineHost.attrs_s(span.item(), attr_names(Style.Span.names), Style.Span.values)], [Upstream.text_s(span.field(|s| s.text))]),
				),
			],
		)

	ButtonProps(ctx) := {
		on_press : HandlerOf(ctx, Input.Click),
		enabled : Signal(ctx, Bool) ?? Signals.const(Bool.True),

		## `On` or `Off` makes the button a toggle.
		pressed : Signal(ctx, [Plain, On, Off]) ?? Signals.const(Plain),

		## The accessible name, when the caption alone does not say enough.
		label : Signal(ctx, Str) ?? Signals.const(""),
		tooltip : Signal(ctx, Str) ?? Signals.const(""),
		style : Style.Style ?? {},
		restyle : Restyle(ctx) ?? Fixed,
		ref : Signal(ctx, Str) ?? Signals.const(""),
	}

	## Runs `on_press` when a person activates it by pointer or keyboard.
	button : Signal(ctx, Str), ButtonProps(ctx) -> Elem(ctx)
	button = |caption, props| content_button(props, [Upstream.text_s(caption)])

	## A button around any content.
	content_button : ButtonProps(ctx), List(Elem(ctx)) -> Elem(ctx)
	content_button = |props, kids|
		make(
			"gui-button",
			props,
			[
				word_s("label", props.label, Words.some),
				word_s("tooltip", props.tooltip, Words.some),
				word_s("enabled", props.enabled, Words.enabled),
				word_s("pressed", props.pressed, Words.pressed),
				Upstream.on_click(props.on_press),
			],
			kids,
		)

	TextFieldProps(ctx) := {
		label : Signal(ctx, Str),
		on_input : HandlerOf(ctx, Str),

		## Hears Enter.
		on_submit : On(ctx, Str) ?? Ignored,
		placeholder : Signal(ctx, Str) ?? Signals.const(""),
		enabled : Signal(ctx, Bool) ?? Signals.const(Bool.True),

		## A person can select and copy the text but not change it.
		read_only : Signal(ctx, Bool) ?? Signals.const(Bool.False),
		tooltip : Signal(ctx, Str) ?? Signals.const(""),
		style : Style.Style ?? {},
		restyle : Restyle(ctx) ?? Fixed,
		ref : Signal(ctx, Str) ?? Signals.const(""),
	}

	## One line of text that a person edits.
	text_field : Signal(ctx, Str), TextFieldProps(ctx) -> Elem(ctx)
	text_field = |value, props| make("gui-text-field", props, editor(value, props).concat(tap_event("submit", props.on_submit)), [])

	TextAreaProps(ctx) := {
		label : Signal(ctx, Str),
		on_input : HandlerOf(ctx, Str),
		placeholder : Signal(ctx, Str) ?? Signals.const(""),
		enabled : Signal(ctx, Bool) ?? Signals.const(Bool.True),

		## A person can select and copy the text but not change it.
		read_only : Signal(ctx, Bool) ?? Signals.const(Bool.False),
		tooltip : Signal(ctx, Str) ?? Signals.const(""),
		style : Style.Style ?? {},
		restyle : Restyle(ctx) ?? Fixed,
		ref : Signal(ctx, Str) ?? Signals.const(""),
	}

	## Lines of text that a person edits. Long lines wrap, and the text scrolls
	## when the style gives the area a height. Otherwise it grows with the text.
	text_area : Signal(ctx, Str), TextAreaProps(ctx) -> Elem(ctx)
	text_area = |value, props| make("gui-text-area", props, editor(value, props), [])

	ToggleProps(ctx) := {
		checked : Signal(ctx, Bool),
		on_change : HandlerOf(ctx, Bool),
		enabled : Signal(ctx, Bool) ?? Signals.const(Bool.True),

		## The accessible name, when the caption alone does not say enough.
		label : Signal(ctx, Str) ?? Signals.const(""),
		tooltip : Signal(ctx, Str) ?? Signals.const(""),
		style : Style.Style ?? {},
		restyle : Restyle(ctx) ?? Fixed,
		ref : Signal(ctx, Str) ?? Signals.const(""),
	}

	## A box that is ticked or not, with its caption.
	checkbox : Signal(ctx, Str), ToggleProps(ctx) -> Elem(ctx)
	checkbox = |caption, props| toggle("gui-checkbox", caption, props)

	## A setting that is on or off, with its caption.
	switch : Signal(ctx, Str), ToggleProps(ctx) -> Elem(ctx)
	switch = |caption, props| toggle("gui-switch", caption, props)

	SliderProps(ctx) := {
		label : Signal(ctx, Str),
		on_change : HandlerOf(ctx, F64),
		min : F64 ?? 0,
		max : F64 ?? 100,
		step : F64 ?? 1,
		enabled : Signal(ctx, Bool) ?? Signals.const(Bool.True),
		tooltip : Signal(ctx, Str) ?? Signals.const(""),
		style : Style.Style ?? {},
		restyle : Restyle(ctx) ?? Fixed,
		ref : Signal(ctx, Str) ?? Signals.const(""),
	}

	## A number that a person picks by dragging a knob along a track.
	slider : Signal(ctx, F64), SliderProps(ctx) -> Elem(ctx)
	slider = |value, props|
		make(
			"gui-slider",
			props,
			[
				Upstream.attr_s("value", value.map(|n| n.to_str())),
				Upstream.attr("min", props.min.to_str()),
				Upstream.attr("max", props.max.to_str()),
				Upstream.attr("step", props.step.to_str()),
				word_s("label", props.label, Words.some),
				word_s("enabled", props.enabled, Words.enabled),
				word_s("tooltip", props.tooltip, Words.some),
				text_event("change", props.on_change, InputWords.read_number),
			],
			[],
		)

	SelectProps(ctx) := {
		label : Signal(ctx, Str),
		options : Signal(ctx, List(Input.Choice)),
		on_change : HandlerOf(ctx, Str),

		## Shown when no option has the value.
		placeholder : Signal(ctx, Str) ?? Signals.const(""),
		enabled : Signal(ctx, Bool) ?? Signals.const(Bool.True),
		tooltip : Signal(ctx, Str) ?? Signals.const(""),
		style : Style.Style ?? {},
		restyle : Restyle(ctx) ?? Fixed,
		ref : Signal(ctx, Str) ?? Signals.const(""),
	}

	## One of several options, picked from a list that opens. Each option's
	## `value` is different.
	select : Signal(ctx, Str), SelectProps(ctx) -> Elem(ctx)
	select = |value, props|
		make(
			"gui-select",
			props,
			[
				Upstream.attr_s("value", value),
				word_s("label", props.label, Words.some),
				word_s("placeholder", props.placeholder, Words.some),
				word_s("enabled", props.enabled, Words.enabled),
				word_s("tooltip", props.tooltip, Words.some),
				Upstream.on("change", props.on_change),
			],
			[
				Signals.each(
					props.options.map(|options| Signals.Rows.distinct(options, |option| option.value)),
					|option| Upstream.element("gui-option", [Upstream.attr_s("value", option.key())], [Upstream.text_s(option.field(|o| o.label))]),
				),
			],
		)

	TabsProps(ctx) := {
		label : Signal(ctx, Str),
		tabs : Signal(ctx, List(Input.Tab)),
		on_change : HandlerOf(ctx, Str),

		## Hears the close button of a closable tab, and Delete on it.
		on_close : On(ctx, Str) ?? Ignored,
		style : Style.Style ?? {},
		restyle : Restyle(ctx) ?? Fixed,
		ref : Signal(ctx, Str) ?? Signals.const(""),
	}

	## A row of tabs, one of which is chosen. The program shows what belongs to
	## the chosen tab. Each tab's `value` is different.
	tabs : Signal(ctx, Str), TabsProps(ctx) -> Elem(ctx)
	tabs = |value, props|
		make(
			"gui-tabs",
			props,
			[
				Upstream.attr_s("value", value),
				word_s("label", props.label, Words.some),
				Upstream.on("change", props.on_change),
			].concat(tap_event("close", props.on_close)),
			[
				Signals.each(
					props.tabs.map(|all| Signals.Rows.distinct(all, |tab| tab.value)),
					|tab| Upstream.element("gui-tab", [Upstream.attr_s("value", tab.key()), word_s("closable", tab.field(|t| t.closable), Words.on)], [Upstream.text_s(tab.field(|t| t.label))]),
				),
			],
		)

	MenuProps(ctx) := {
		enabled : Signal(ctx, Bool) ?? Signals.const(Bool.True),

		## The accessible name, when the caption alone does not say enough.
		label : Signal(ctx, Str) ?? Signals.const(""),
		tooltip : Signal(ctx, Str) ?? Signals.const(""),
		style : Style.Style ?? {},
		restyle : Restyle(ctx) ?? Fixed,
		ref : Signal(ctx, Str) ?? Signals.const(""),
	}

	## A button that opens a list of actions. Its children are `menu_item` and
	## `divider`.
	menu : Signal(ctx, Str), MenuProps(ctx), List(Elem(ctx)) -> Elem(ctx)
	menu = |caption, props, items|
		make(
			"gui-menu",
			props,
			[
				Upstream.attr_s("caption", caption),
				word_s("label", props.label, Words.some),
				word_s("enabled", props.enabled, Words.enabled),
				word_s("tooltip", props.tooltip, Words.some),
			],
			items,
		)

	MenuItemProps(ctx) := {
		on_press : HandlerOf(ctx, Input.Click),
		enabled : Signal(ctx, Bool) ?? Signals.const(Bool.True),
	}

	## One action of a `menu`.
	menu_item : Signal(ctx, Str), MenuItemProps(ctx) -> Elem(ctx)
	menu_item = |caption, props|
		Upstream.element("gui-menu-item", [word_s("enabled", props.enabled, Words.enabled), Upstream.on_click(props.on_press)], [Upstream.text_s(caption)])

	ImageProps(ctx) := {
		## What the picture shows. Leave it empty for decoration.
		label : Signal(ctx, Str),
		fit : [Contain, Cover, Fill, None] ?? Contain,
		grayscale : Signal(ctx, Bool) ?? Signals.const(Bool.False),
		tooltip : Signal(ctx, Str) ?? Signals.const(""),
		style : Style.Style ?? {},
		restyle : Restyle(ctx) ?? Fixed,
		ref : Signal(ctx, Str) ?? Signals.const(""),
	}

	## A picture. Without a size in its style it is as large as its pixels.
	image : Signal(ctx, Image.Image), ImageProps(ctx) -> Elem(ctx)
	image = |picture, props|
		make(
			"gui-image",
			props,
			[
				Upstream.attr_s("source", picture.map(Image.word)),
				word_s("label", props.label, Words.some),
				fixed("fit", Words.fit(props.fit)),
				word_s("grayscale", props.grayscale, Words.on),
				word_s("tooltip", props.tooltip, Words.some),
			],
			[],
		)

	CanvasProps(ctx) := {
		label : Signal(ctx, Str),

		## Hears presses. The shape under the first `Down` is the `target` until
		## the press ends.
		on_pointer : On(ctx, Input.Press) ?? Ignored,
		on_hover : On(ctx, Input.Hover) ?? Ignored,

		## Hears the wheel, which then does not scroll what is around the canvas.
		on_wheel : On(ctx, Input.Wheel) ?? Ignored,
		on_size : On(ctx, Layout.Size) ?? Ignored,
		style : Style.Style ?? {},
		restyle : Restyle(ctx) ?? Fixed,
		ref : Signal(ctx, Str) ?? Signals.const(""),
	}

	## A surface that a program draws on. Give it a size in its style. What lies
	## outside it is not shown. Each shape's `key` is different.
	canvas : Signal(ctx, List(Shape.Shape)), CanvasProps(ctx) -> Elem(ctx)
	canvas = |shapes, props| {
		heard = [
			[word_s("label", props.label, Words.some)],
			read_event("pointer", props.on_pointer, InputWords.read_press),
			read_event("hover", props.on_hover, InputWords.read_hover),
			read_event("wheel", props.on_wheel, InputWords.read_wheel),
			size_event(props.on_size),
		].join()
		make(
			"gui-canvas",
			props,
			heard,
			[
				Signals.each(
					shapes.map(|all| Signals.Rows.distinct(all, Shape.key)),
					|shape| Upstream.element("gui-shape", [EngineHost.attrs_s(shape.item(), attr_names(Shape.names), Shape.values)], []),
				),
			],
		)
	}

	DropZoneProps(ctx) := {
		label : Signal(ctx, Str) ?? Signals.const(""),
		on_drop : HandlerOf(ctx, GivenInternal.Received),

		## Whether folders come too, with everything that is inside.
		folders : [Refuse, Take] ?? Refuse,

		## Which files come, by the endings of their names. None is any file.
		filters : List(FileInternal.FileFilter) ?? [],
		style : Style.Style ?? {},
		restyle : Restyle(ctx) ?? Fixed,
		ref : Signal(ctx, Str) ?? Signals.const(""),
	}

	## A box that takes the files that a person drops on it from another
	## program. It has a dashed line around it, and lights up while files are held
	## over it. Its children are laid out from top to bottom.
	##
	## `on_drop` hears once for each drop. What no filter takes, folders where
	## they are refused and what can't be read are counted in `refused`. The
	## application gets the files as it does from `Files.pick_files`, without their
	## paths. A drop needs a pointer, so offer a button for it too. It needs
	## `Grants.files`, and an application without it stops when it shows this.
	drop_zone : DropZoneProps(ctx), List(Elem(ctx)) -> Elem(ctx)
	drop_zone = |props, kids|
		make("gui-drop-zone", props, [word_s("label", props.label, Words.some), fixed("filters", Words.some(FileInternal.filter_words(props.filters))), fixed("folders", Words.on(props.folders == Take)), GivenInternal.on_files(Drop, props.on_drop)], kids)

	PasteFilesProps(ctx) := {
		on_files : HandlerOf(ctx, GivenInternal.Received),

		## Whether folders come too, with everything that is inside.
		folders : [Refuse, Take] ?? Refuse,

		## Which files come, by the endings of their names. None is any file.
		filters : List(FileInternal.FileFilter) ?? [],
	}

	## Take the files that a person copied elsewhere and pastes in the window
	## with the primary shortcut key and V. It draws nothing, and like a shortcut
	## it is heard whatever has the focus. Only files come here: a text goes to the
	## field that has the focus. The last one in the window counts. What is
	## refused, and the grant that it needs, are as for `drop_zone`.
	paste_files : PasteFilesProps(ctx) -> Elem(ctx)
	paste_files = |props|
		Upstream.element("gui-paste-files", [fixed("filters", Words.some(FileInternal.filter_words(props.filters))), fixed("folders", Words.on(props.folders == Take)), GivenInternal.on_files(Paste, props.on_files)], [])

	## Run a handler for a key chord anywhere in the window.
	shortcut : List(Input.Chord), HandlerOf(ctx, Upstream.Key) -> Elem(ctx)
		where [ctx.outside_rows : () -> Upstream.OutsideRows(ctx)]
	shortcut = |chords, on_key| {
		keymap = Signals.const(Upstream.Keymap.prevent(chords.map(Input.Chord.to_signals)))
		Upstream.element("gui-shortcut", [Upstream.on_document_key({ keymap: keymap }, on_key)], [])
	}
}

make : Str, { ref : Signal(ctx, Str), style : Style.Style, restyle : SignalsUi.Restyle(ctx), .. }, List(Upstream.Attr(ctx)), List(Elem(ctx)) -> Elem(ctx)
make = |tag, props, attrs, kids| {
	named = match EngineHost.constant_value(props.ref) {
		Ok("") => attrs
		_ => attrs.append(Upstream.ref_s(props.ref))
	}
	name = Upstream.Tag.from_str(tag) ?? crash "internal: ${tag} is not an element name"
	Upstream.element(name, named.append(styled(props.style, props.restyle)), kids)
}

styled : Style.Style, SignalsUi.Restyle(ctx) -> Upstream.Attr(ctx)
styled = |style, restyle| match restyle {
	Fixed => EngineHost.attrs_s(Signals.const(style), attr_names(Style.names), Style.values)
	Follows(signal) => EngineHost.attrs_s(signal, attr_names(Style.names), Style.values)
}

attr_names : List(Str) -> List(Upstream.AttrName)
attr_names = |names| names.map(|name| Upstream.AttrName.from_str(name) ?? crash "internal: ${name} is not an attribute name")

## One attribute that follows a signal. One whose signal never changes and has
## no word costs nothing.
word_s : Str, Signal(ctx, a), (a -> Words.Word) -> Upstream.Attr(ctx)
word_s = |name, signal, word| EngineHost.attrs_s(signal, attr_names([name]), |value| [word(value)])

fixed : Str, Words.Word -> Upstream.Attr(ctx)
fixed = |name, word| EngineHost.attrs_s(Signals.const({}), attr_names([name]), |_| [word])

text_event : Str, HandlerOf(ctx, a), (Str -> a) -> Upstream.Attr(ctx)
text_event = |event, handler, read| Upstream.on(event_name(event), handler.from_payload_by(Signals.const({}), |_, word| read(word)))

read_event : Str, SignalsUi.On(ctx, a), (Str -> a) -> List(Upstream.Attr(ctx))
read_event = |event, on, read| match on {
	Ignored => []
	Handled(handler) => [text_event(event, handler, read)]
}

tap_event : Str, SignalsUi.On(ctx, Str) -> List(Upstream.Attr(ctx))
tap_event = |event, on| match on {
	Ignored => []
	Handled(handler) => [Upstream.on(event_name(event), handler)]
}

size_event : SignalsUi.On(ctx, Layout.Size) -> List(Upstream.Attr(ctx))
size_event = |on| match on {
	Ignored => []
	Handled(handler) => [Upstream.on_size(handler)]
}

event_name : Str -> Upstream.EventType
event_name = |name| Upstream.EventType.from_str(name) ?? crash "internal: ${name} is not an event name"

box : Str, SignalsUi.BoxProps(ctx), List(Elem(ctx)) -> Elem(ctx)
box = |tag, props, kids|
	make(
		tag,
		props,
		[
			[word_s("label", props.label, Words.some), word_s("tooltip", props.tooltip, Words.some)],
			read_event("pointer", props.on_pointer, InputWords.read_press),
			read_event("inside", props.on_hover, InputWords.read_flag),
			size_event(props.on_size),
		].join(),
		kids,
	)

## What a text field and a text area share. The host shows an edit as it is
## made, and the program answers only when it wants another text.
editor : Signal(ctx, Str), { label : Signal(ctx, Str), on_input : HandlerOf(ctx, Str), placeholder : Signal(ctx, Str), enabled : Signal(ctx, Bool), read_only : Signal(ctx, Bool), tooltip : Signal(ctx, Str), .. } -> List(Upstream.Attr(ctx))
editor = |value, props| [
	Upstream.attr_edited({ name: "value", value, event: "input", shown: |sent| sent, on_edit: props.on_input }),
	word_s("label", props.label, Words.some),
	word_s("placeholder", props.placeholder, Words.some),
	word_s("enabled", props.enabled, Words.enabled),
	word_s("read-only", props.read_only, Words.on),
	word_s("tooltip", props.tooltip, Words.some),
]

toggle : Str, Signal(ctx, Str), SignalsUi.ToggleProps(ctx) -> Elem(ctx)
toggle = |tag, caption, props|
	make(
		tag,
		props,
		[
			word_s("checked", props.checked, Words.flag),
			word_s("label", props.label, Words.some),
			word_s("enabled", props.enabled, Words.enabled),
			word_s("tooltip", props.tooltip, Words.some),
			text_event("change", props.on_change, InputWords.read_flag),
		],
		[Upstream.text_s(caption)],
	)
