import Color
import FileInternal
import GivenInternal
import Image
import Input
import InputWords
import Layout
import Shape
import Style
import TeaRuntime
import Words

## The user interface vocabulary for `Tea` programs. `SignalsUi` has the same
## builders and produces the same elements, with signals in place of values.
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
## - `key` keeps a child's node, and what the host holds for it, when the list
##   around it changes.
##
## A control shows the value that the program gives it. When a person changes
## it, the program hears the new value and decides whether to take it.
TeaUi := [].{

	View(msg) : TeaRuntime.VNode(msg)

	Style : Style.Style

	Color : Color.Color

	## A name for one child among its siblings.
	NodeKey : [NoKey, Key(Str)]

	## What an event does, for events that a program may leave alone.
	On(a, msg) : [Ignored, Handled(a -> msg)]

	WindowProps := {
		title : Str,
		width : U32 ?? 960,
		height : U32 ?? 640,

		## `System` draws in light or dark as the person's system does. The
		## others are for an application that lets them choose.
		appearance : [System, Light, Dark] ?? System,
		style : Style.Style ?? {},
	}

	## The application's window. The root of a view is a window.
	window : WindowProps, List(View(msg)) -> View(msg)
	window = |props, kids|
		make("gui-window", { key: NoKey, ref: "" }, styled(props.style, words(["title", "open-width", "open-height", "appearance"], [Present(props.title), Words.number(props.width), Words.number(props.height), Words.appearance(props.appearance)])), [], kids)

	BoxProps(msg) := {
		## What assistive technology and specifications call this region.
		label : Str ?? "",
		tooltip : Str ?? "",

		## Hears presses inside the box. A press on a control belongs to the
		## control and is not heard here.
		on_pointer : On(Input.Press, msg) ?? Ignored,

		## Hears whether the pointer is inside the box.
		on_hover : On(Bool, msg) ?? Ignored,

		## Hears the box's size when it is first laid out and when it changes.
		on_size : On(Layout.Size, msg) ?? Ignored,
		style : Style.Style ?? {},
		ref : Str ?? "",
		key : NodeKey ?? NoKey,
	}

	## Children laid out from top to bottom.
	column : BoxProps(msg), List(View(msg)) -> View(msg)
	column = |props, kids| box("gui-column", props, kids)

	## Children laid out along the reading direction.
	row : BoxProps(msg), List(View(msg)) -> View(msg)
	row = |props, kids| box("gui-row", props, kids)

	## Children laid over each other. The first child gives the stack its size.
	## Each later child is placed over it by the stack's `align` and `justify`.
	stack : BoxProps(msg), List(View(msg)) -> View(msg)
	stack = |props, kids| box("gui-stack", props, kids)

	ScrollProps := {
		axis : [Across, Down, Both] ?? Down,
		label : Str ?? "",
		style : Style.Style ?? {},
		ref : Str ?? "",
		key : NodeKey ?? NoKey,
	}

	## A window onto children that can be larger than it is. It scrolls by
	## wheel, by dragging its scrollbar, and by the arrow, page, Home and End
	## keys.
	scroll : ScrollProps, List(View(msg)) -> View(msg)
	scroll = |props, kids|
		make("gui-scroll", props, styled(props.style, words(["label", "axis"], [Words.some(props.label), Words.axis(props.axis, Down)])), [], kids)

	SplitProps(msg) := {
		label : Str,

		## The size of `pane` along the split.
		size : U32,
		min : U32 ?? 0,
		max : U32 ?? 100_000,

		## How far an arrow key moves the divider.
		step : U32 ?? 16,
		axis : [Across, Down] ?? Across,
		pane : [First, Second] ?? First,

		## Whether `pane` folds away when it is dragged well below `min`.
		collapsible : Bool ?? Bool.False,
		collapsed : Bool ?? Bool.False,
		on_resize : Input.Resize -> msg,
		style : Style.Style ?? {},
		key : NodeKey ?? NoKey,
	}

	## Two panes with a divider that a person can move, by pointer or with the
	## arrow keys. `pane` has the size it is given and the other takes the rest.
	split : SplitProps(msg), View(msg), View(msg) -> View(msg)
	split = |props, first, second| {
		facts = Words.split({ size: props.size, min: props.min, max: props.max, step: props.step, axis: props.axis, pane: props.pane, collapsible: props.collapsible, collapsed: props.collapsed })
		resize = props.on_resize
		make("gui-split", { key: props.key, ref: "" }, styled(props.style, words(Words.split_names.append("label"), facts.append(Words.some(props.label)))), [text_event("resize", |word| resize(InputWords.read_resize(word)))], [first, second])
	}

	DividerProps := {
		style : Style.Style ?? {},
		key : NodeKey ?? NoKey,
	}

	## A thin line across its container.
	divider : DividerProps -> View(msg)
	divider = |props| make("gui-divider", { key: props.key, ref: "" }, styled(props.style, []), [], [])

	## Takes the space that is left, and so pushes its neighbors apart.
	spacer : () -> View(msg)
	spacer = || make("gui-spacer", { key: NoKey, ref: "" }, [], [], [])

	ListProps(msg) := {
		label : Str,

		## `Whole` when the children are all the rows. Otherwise the children are
		## the rows from `start`, out of `count`.
		page : [Whole, Page({ start : U64, count : U64 })] ?? Whole,

		## Hears which rows the list needs, when it needs others than it has.
		on_window : On(Input.Window, msg) ?? Ignored,

		## A guess at the height of a row that has not been drawn yet.
		row_height : U32 ?? 28,

		## Scrolls to this row when it changes.
		reveal : [Nowhere, Row(U64)] ?? Nowhere,
		style : Style.Style ?? {},
		ref : Str ?? "",
		key : NodeKey ?? NoKey,
	}

	## A list that draws only the rows in sight and a few around them, so it can
	## be very long. Rows may differ in height. Give each row a `key`: the row at
	## the top of the list stays where it is when rows above it come or go.
	list : ListProps(msg), List(View(msg)) -> View(msg)
	list = |props, rows| {
		facts = Words.page(props.page).concat([Words.some(props.label), Words.number(props.row_height), Words.reveal(props.reveal)])
		heard = match props.on_window {
			Ignored => []
			Handled(f) => [text_event("window", |word| f(InputWords.read_window(word)))]
		}
		make("gui-list", props, styled(props.style, words(["start", "count", "label", "row-height", "reveal"], facts)), heard, rows)
	}

	PopoverProps(msg) := {
		label : Str ?? "",

		## `OnHover` shows the panel while the pointer or keyboard focus is on
		## the anchor.
		open : [Closed, Open, OnHover] ?? Closed,
		placement : [Below, Above, Before, After] ?? Below,

		## Hears Escape and a press outside an `Open` panel.
		on_close : [Ignored, Handled(msg)] ?? Ignored,

		## The style of the panel.
		style : Style.Style ?? {},
		key : NodeKey ?? NoKey,
	}

	## A panel beside `anchor` that floats above the rest of the window.
	popover : PopoverProps(msg), View(msg), List(View(msg)) -> View(msg)
	popover = |props, anchor, kids|
		make("gui-popover", { key: props.key, ref: "" }, styled(props.style, words(["label", "show", "placement"], [Words.some(props.label), Words.show(props.open), Words.placement(props.placement)])), tap_event("close", props.on_close), [anchor].concat(kids))

	DialogProps(msg) := {
		label : Str,

		## Hears Escape and a press outside the dialog.
		on_close : [Ignored, Handled(msg)] ?? Ignored,
		style : Style.Style ?? {},
		key : NodeKey ?? NoKey,
	}

	## A panel in the middle of the window that has to be dealt with first. It
	## is open while it is part of the view. Keyboard focus stays inside it, and
	## returns to where it was afterwards.
	dialog : DialogProps(msg), List(View(msg)) -> View(msg)
	dialog = |props, kids|
		make("gui-dialog", { key: props.key, ref: "" }, styled(props.style, words(["label"], [Words.some(props.label)])), tap_event("close", props.on_close), kids)

	TextProps := {
		tooltip : Str ?? "",
		style : Style.Style ?? {},
		ref : Str ?? "",
		key : NodeKey ?? NoKey,
	}

	## Text that a person reads.
	text : Str, TextProps -> View(msg)
	text = |content, props|
		make("gui-text", props, styled(props.style, words(["tooltip"], [Words.some(props.tooltip)])), [], [TeaRuntime.text(content)])

	## One text whose pieces look different. It wraps as one text does.
	rich_text : List(Style.Span), TextProps -> View(msg)
	rich_text = |spans, props|
		make("gui-text", props, styled(props.style, words(["tooltip"], [Words.some(props.tooltip)])), [], spans.map(|span|
			make("gui-span", { key: NoKey, ref: "" }, words(Style.Span.names, Style.Span.values(span)), [], [TeaRuntime.text(span.text)])))

	ButtonProps(msg) := {
		on_press : msg,
		enabled : Bool ?? Bool.True,

		## `On` or `Off` makes the button a toggle.
		pressed : [Plain, On, Off] ?? Plain,

		## The accessible name, when the caption alone does not say enough.
		label : Str ?? "",
		tooltip : Str ?? "",
		style : Style.Style ?? {},
		ref : Str ?? "",
		key : NodeKey ?? NoKey,
	}

	## Runs `on_press` when a person activates it by pointer or keyboard.
	button : Str, ButtonProps(msg) -> View(msg)
	button = |caption, props| content_button(props, [TeaRuntime.text(caption)])

	## A button around any content.
	content_button : ButtonProps(msg), List(View(msg)) -> View(msg)
	content_button = |props, kids|
		make("gui-button", props, styled(props.style, words(["label", "tooltip", "enabled", "pressed"], [Words.some(props.label), Words.some(props.tooltip), Words.enabled(props.enabled), Words.pressed(props.pressed)])), [{ event: "click", kind: 10, policies: 0, handler: Tap(props.on_press) }], kids)

	TextFieldProps(msg) := {
		label : Str,
		on_input : Str -> msg,

		## Hears Enter.
		on_submit : [Ignored, Handled(msg)] ?? Ignored,
		placeholder : Str ?? "",
		enabled : Bool ?? Bool.True,

		## A person can select and copy the text but not change it.
		read_only : Bool ?? Bool.False,
		tooltip : Str ?? "",
		style : Style.Style ?? {},
		ref : Str ?? "",
		key : NodeKey ?? NoKey,
	}

	## One line of text that a person edits.
	text_field : Str, TextFieldProps(msg) -> View(msg)
	text_field = |value, props|
		make("gui-text-field", props, styled(props.style, words(editor_names, [Present(value), Words.some(props.label), Words.some(props.placeholder), Words.enabled(props.enabled), Words.on(props.read_only), Words.some(props.tooltip)])), [text_event("input", props.on_input)].concat(tap_event("submit", props.on_submit)), [])

	TextAreaProps(msg) := {
		label : Str,
		on_input : Str -> msg,
		placeholder : Str ?? "",
		enabled : Bool ?? Bool.True,

		## A person can select and copy the text but not change it.
		read_only : Bool ?? Bool.False,
		tooltip : Str ?? "",
		style : Style.Style ?? {},
		ref : Str ?? "",
		key : NodeKey ?? NoKey,
	}

	## Lines of text that a person edits. Long lines wrap, and the text scrolls
	## when the style gives the area a height. Otherwise it grows with the text.
	text_area : Str, TextAreaProps(msg) -> View(msg)
	text_area = |value, props|
		make("gui-text-area", props, styled(props.style, words(editor_names, [Present(value), Words.some(props.label), Words.some(props.placeholder), Words.enabled(props.enabled), Words.on(props.read_only), Words.some(props.tooltip)])), [text_event("input", props.on_input)], [])

	ToggleProps(msg) := {
		checked : Bool,
		on_change : Bool -> msg,
		enabled : Bool ?? Bool.True,

		## The accessible name, when the caption alone does not say enough.
		label : Str ?? "",
		tooltip : Str ?? "",
		style : Style.Style ?? {},
		ref : Str ?? "",
		key : NodeKey ?? NoKey,
	}

	## A box that is ticked or not, with its caption.
	checkbox : Str, ToggleProps(msg) -> View(msg)
	checkbox = |caption, props| toggle("gui-checkbox", caption, props)

	## A setting that is on or off, with its caption.
	switch : Str, ToggleProps(msg) -> View(msg)
	switch = |caption, props| toggle("gui-switch", caption, props)

	SliderProps(msg) := {
		label : Str,
		on_change : F64 -> msg,
		min : F64 ?? 0,
		max : F64 ?? 100,
		step : F64 ?? 1,
		enabled : Bool ?? Bool.True,
		tooltip : Str ?? "",
		style : Style.Style ?? {},
		ref : Str ?? "",
		key : NodeKey ?? NoKey,
	}

	## A number that a person picks by dragging a knob along a track.
	slider : F64, SliderProps(msg) -> View(msg)
	slider = |value, props| {
		change = props.on_change
		make("gui-slider", props, styled(props.style, words(["value", "min", "max", "step", "label", "enabled", "tooltip"], [Present(value.to_str()), Present(props.min.to_str()), Present(props.max.to_str()), Present(props.step.to_str()), Words.some(props.label), Words.enabled(props.enabled), Words.some(props.tooltip)])), [text_event("change", |word| change(InputWords.read_number(word)))], [])
	}

	SelectProps(msg) := {
		label : Str,
		options : List(Input.Choice),
		on_change : Str -> msg,

		## Shown when no option has the value.
		placeholder : Str ?? "",
		enabled : Bool ?? Bool.True,
		tooltip : Str ?? "",
		style : Style.Style ?? {},
		ref : Str ?? "",
		key : NodeKey ?? NoKey,
	}

	## One of several options, picked from a list that opens. Each option's
	## `value` is different.
	select : Str, SelectProps(msg) -> View(msg)
	select = |value, props|
		make("gui-select", props, styled(props.style, words(["value", "label", "placeholder", "enabled", "tooltip"], [Present(value), Words.some(props.label), Words.some(props.placeholder), Words.enabled(props.enabled), Words.some(props.tooltip)])), [text_event("change", props.on_change)], props.options.map(|option|
			make("gui-option", { key: Key(option.value), ref: "" }, [attr("value", option.value)], [], [TeaRuntime.text(option.label)])))

	TabsProps(msg) := {
		label : Str,
		tabs : List(Input.Tab),
		on_change : Str -> msg,

		## Hears the close button of a closable tab, and Delete on it.
		on_close : On(Str, msg) ?? Ignored,
		style : Style.Style ?? {},
		ref : Str ?? "",
		key : NodeKey ?? NoKey,
	}

	## A row of tabs, one of which is chosen. The program shows what belongs to
	## the chosen tab. Each tab's `value` is different.
	tabs : Str, TabsProps(msg) -> View(msg)
	tabs = |value, props| {
		closing = match props.on_close {
			Ignored => []
			Handled(f) => [text_event("close", f)]
		}
		make("gui-tabs", props, styled(props.style, words(["value", "label"], [Present(value), Words.some(props.label)])), [text_event("change", props.on_change)].concat(closing), props.tabs.map(|tab|
			make("gui-tab", { key: Key(tab.value), ref: "" }, words(["value", "closable"], [Present(tab.value), Words.on(tab.closable)]), [], [TeaRuntime.text(tab.label)])))
	}

	MenuProps := {
		enabled : Bool ?? Bool.True,

		## The accessible name, when the caption alone does not say enough.
		label : Str ?? "",
		tooltip : Str ?? "",
		style : Style.Style ?? {},
		ref : Str ?? "",
		key : NodeKey ?? NoKey,
	}

	## A button that opens a list of actions. Its children are `menu_item` and
	## `divider`.
	menu : Str, MenuProps, List(View(msg)) -> View(msg)
	menu = |caption, props, items|
		make("gui-menu", props, styled(props.style, words(["caption", "label", "enabled", "tooltip"], [Present(caption), Words.some(props.label), Words.enabled(props.enabled), Words.some(props.tooltip)])), [], items)

	MenuItemProps(msg) := {
		on_press : msg,
		enabled : Bool ?? Bool.True,
		key : NodeKey ?? NoKey,
	}

	## One action of a `menu`.
	menu_item : Str, MenuItemProps(msg) -> View(msg)
	menu_item = |caption, props|
		make("gui-menu-item", { key: props.key, ref: "" }, words(["enabled"], [Words.enabled(props.enabled)]), [{ event: "click", kind: 10, policies: 0, handler: Tap(props.on_press) }], [TeaRuntime.text(caption)])

	ImageProps := {
		## What the picture shows. Leave it empty for decoration.
		label : Str,
		fit : [Contain, Cover, Fill, None] ?? Contain,
		grayscale : Bool ?? Bool.False,
		tooltip : Str ?? "",
		style : Style.Style ?? {},
		ref : Str ?? "",
		key : NodeKey ?? NoKey,
	}

	## A picture. Without a size in its style it is as large as its pixels.
	image : Image.Image, ImageProps -> View(msg)
	image = |picture, props|
		make("gui-image", props, styled(props.style, words(["source", "label", "fit", "grayscale", "tooltip"], [Present(picture.word()), Words.some(props.label), Words.fit(props.fit), Words.on(props.grayscale), Words.some(props.tooltip)])), [], [])

	CanvasProps(msg) := {
		label : Str,

		## Hears presses. The shape under the first `Down` is the `target` until
		## the press ends.
		on_pointer : On(Input.Press, msg) ?? Ignored,
		on_hover : On(Input.Hover, msg) ?? Ignored,

		## Hears the wheel, which then does not scroll what is around the canvas.
		on_wheel : On(Input.Wheel, msg) ?? Ignored,
		on_size : On(Layout.Size, msg) ?? Ignored,
		style : Style.Style ?? {},
		ref : Str ?? "",
		key : NodeKey ?? NoKey,
	}

	## A surface that a program draws on. Give it a size in its style. What lies
	## outside it is not shown. Each shape's `key` is different.
	canvas : List(Shape.Shape), CanvasProps(msg) -> View(msg)
	canvas = |shapes, props| {
		heard = [
			read_event("pointer", props.on_pointer, InputWords.read_press),
			read_event("hover", props.on_hover, InputWords.read_hover),
			read_event("wheel", props.on_wheel, InputWords.read_wheel),
			size_event(props.on_size),
		].join()
		make("gui-canvas", props, styled(props.style, words(["label"], [Words.some(props.label)])), heard, shapes.map(|shape|
			make("gui-shape", { key: Key(Shape.key(shape)), ref: "" }, words(Shape.names, Shape.values(shape)), [], [])))
	}

	DropZoneProps(msg) := {
		label : Str ?? "",
		on_drop : GivenInternal.Received -> msg,

		## Whether folders come too, with everything that is inside.
		folders : [Refuse, Take] ?? Refuse,

		## Which files come, by the endings of their names. None is any file.
		filters : List(FileInternal.FileFilter) ?? [],
		style : Style.Style ?? {},
		ref : Str ?? "",
		key : NodeKey ?? NoKey,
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
	drop_zone : DropZoneProps(msg), List(View(msg)) -> View(msg)
	drop_zone = |props, kids| {
		hear = props.on_drop
		make("gui-drop-zone", props, styled(props.style, words(["label", "filters", "folders"], [Words.some(props.label), Words.some(FileInternal.filter_words(props.filters)), Words.on(props.folders == Take)])), [files_event("drop", hear)], kids)
	}

	PasteFilesProps(msg) := {
		on_files : GivenInternal.Received -> msg,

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
	paste_files : PasteFilesProps(msg) -> View(msg)
	paste_files = |props| {
		hear = props.on_files
		make("gui-paste-files", { key: NoKey, ref: "" }, words(["filters", "folders"], [Words.some(FileInternal.filter_words(props.filters)), Words.on(props.folders == Take)]), [files_event("paste", hear)], [])
	}

	## Run a message for a key chord anywhere in the window.
	shortcut : List(Input.Chord), msg -> View(msg)
	shortcut = |chords, msg|
		TeaRuntime.elem({
			tag: "gui-shortcut",
			key: NoKey,
			attrs: [],
			props: [{ id: 4, value: Input.Chord.keymap_word(chords) }],
			listeners: [{ event: "keydown", kind: 4, policies: 16, handler: Tap(msg) }],
			focus_name: Unnamed,
			children: [],
		})
}

make : Str, { key : TeaUi.NodeKey, ref : Str, .. }, List(TeaRuntime.Attr), List(TeaRuntime.Listener(msg)), List(TeaRuntime.VNode(msg)) -> TeaRuntime.VNode(msg)
make = |tag, props, attrs, listeners, children|
	TeaRuntime.elem({ tag, key: props.key, attrs, props: [], listeners, focus_name: if (props.ref.is_empty()) Unnamed else Named(props.ref), children })

attr : Str, Str -> TeaRuntime.Attr
attr = |name, value| { name, value }

## The attributes among `names` that have a value, in order.
words : List(Str), List(Words.Word) -> List(TeaRuntime.Attr)
words = |names, values| add_words([], names, values)

add_words : List(TeaRuntime.Attr), List(Str), List(Words.Word) -> List(TeaRuntime.Attr)
add_words = |attrs, names, values| {
	var $out = attrs
	var $at = 0.U64
	for word in values {
		match word {
			Present(value) => {
				$out = $out.append(attr(names.get($at) ?? crash "internal: a word has no attribute name", value))
			}
			Absent => {}
		}
		$at = $at + 1
	}
	$out
}

## Most elements have the default style, which says nothing.
styled : Style.Style, List(TeaRuntime.Attr) -> List(TeaRuntime.Attr)
styled = |style, attrs| if (style == {}) attrs else add_words(attrs, Style.names, Style.values(style))

text_event : Str, (Str -> msg) -> TeaRuntime.Listener(msg)
text_event = |event, f| { event, kind: 1, policies: 0, handler: Text(f) }

tap_event : Str, [Ignored, Handled(msg)] -> List(TeaRuntime.Listener(msg))
tap_event = |event, on| match on {
	Ignored => []
	Handled(msg) => [{ event, kind: 0, policies: 0, handler: Tap(msg) }]
}

read_event : Str, TeaUi.On(a, msg), (Str -> a) -> List(TeaRuntime.Listener(msg))
read_event = |event, on, read| match on {
	Ignored => []
	Handled(f) => [text_event(event, |word| f(read(word)))]
}

files_event : Str, (GivenInternal.Received -> msg) -> TeaRuntime.Listener(msg)
files_event = |event, f| { event, kind: FileInternal.event_kind, policies: 0, handler: Files(f) }

size_event : TeaUi.On(Layout.Size, msg) -> List(TeaRuntime.Listener(msg))
size_event = |on| match on {
	Ignored => []
	Handled(f) => [{ event: "size", kind: 7, policies: 8, handler: Size(f) }]
}

editor_names : List(Str)
editor_names = ["value", "label", "placeholder", "enabled", "read-only", "tooltip"]

box : Str, TeaUi.BoxProps(msg), List(TeaRuntime.VNode(msg)) -> TeaRuntime.VNode(msg)
box = |tag, props, kids|
	make(tag, props, styled(props.style, words(["label", "tooltip"], [Words.some(props.label), Words.some(props.tooltip)])), [read_event("pointer", props.on_pointer, InputWords.read_press), read_event("inside", props.on_hover, InputWords.read_flag), size_event(props.on_size)].join(), kids)

toggle : Str, Str, TeaUi.ToggleProps(msg) -> TeaRuntime.VNode(msg)
toggle = |tag, caption, props| {
	change = props.on_change
	make(tag, props, styled(props.style, words(["checked", "label", "enabled", "tooltip"], [Words.flag(props.checked), Words.some(props.label), Words.enabled(props.enabled), Words.some(props.tooltip)])), [text_event("change", |word| change(InputWords.read_flag(word)))], [TeaRuntime.text(caption)])
}
