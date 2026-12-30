import Color
import Input
import Style
import TeaRuntime

## The user interface vocabulary for `Tea` programs. `SignalsUi` has the same
## builders and produces the same elements, with signals in place of values.
##
## A control takes its subject first and its props second. A container takes
## its props first and its children last.
TeaUi := [].{

	View(msg) : TeaRuntime.VNode(msg)

	Style : Style.Style

	Color : Color.Color

	## A name for one child among its siblings. A keyed child keeps its node,
	## and what the host holds for it, when the list around it changes.
	NodeKey : [NoKey, Key(Str)]

	WindowProps := {
		title : Str,
		width : U32 ?? 960,
		height : U32 ?? 640,
		style : Style.Style ?? {},
	}

	## The application's window. The root of a view is a window.
	window : WindowProps, List(View(msg)) -> View(msg)
	window = |props, kids|
		TeaRuntime.elem({
			tag: "gui-window",
			key: NoKey,
			attrs: styled(props.style, [attr("title", props.title), attr("open-width", props.width.to_str()), attr("open-height", props.height.to_str())]),
			props: [],
			listeners: [],
			focus_name: Unnamed,
			children: kids,
		})

	BoxProps := {
		## What assistive technology and specifications call this region.
		label : Str ?? "",
		style : Style.Style ?? {},
		key : NodeKey ?? NoKey,
	}

	## Children laid out from top to bottom.
	column : BoxProps, List(View(msg)) -> View(msg)
	column = |props, kids| container("gui-column", props, kids)

	## Children laid out along the reading direction.
	row : BoxProps, List(View(msg)) -> View(msg)
	row = |props, kids| container("gui-row", props, kids)

	TextProps := {
		style : Style.Style ?? {},
		key : NodeKey ?? NoKey,
	}

	## Text that a person reads.
	text : Str, TextProps -> View(msg)
	text = |content, props|
		TeaRuntime.elem({ tag: "gui-text", key: props.key, attrs: styled(props.style, []), props: [], listeners: [], focus_name: Unnamed, children: [TeaRuntime.text(content)] })

	ButtonProps(msg) := {
		on_press : msg,
		enabled : Bool ?? Bool.True,

		## The accessible name, when the caption alone does not say enough.
		label : Str ?? "",
		style : Style.Style ?? {},
		key : NodeKey ?? NoKey,
	}

	## Runs `on_press` when a person activates it by pointer or keyboard.
	button : Str, ButtonProps(msg) -> View(msg)
	button = |caption, props|
		TeaRuntime.elem({
			tag: "gui-button",
			key: props.key,
			attrs: styled(props.style, named(props.label, enabled(props.enabled, []))),
			props: [],
			listeners: [{ event: "click", kind: 10, policies: 0, handler: Tap(props.on_press) }],
			focus_name: Unnamed,
			children: [TeaRuntime.text(caption)],
		})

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

attr : Str, Str -> TeaRuntime.Attr
attr = |name, value| { name, value }

named : Str, List(TeaRuntime.Attr) -> List(TeaRuntime.Attr)
named = |label, attrs| if (label.is_empty()) attrs else attrs.append(attr("label", label))

enabled : Bool, List(TeaRuntime.Attr) -> List(TeaRuntime.Attr)
enabled = |on, attrs| if (on) attrs else attrs.append(attr("enabled", "false"))

styled : Style.Style, List(TeaRuntime.Attr) -> List(TeaRuntime.Attr)
styled = |style, attrs| {
	var $out = attrs
	var $at = 0.U64
	for word in Style.values(style) {
		match word {
			Present(value) => {
				$out = $out.append(attr(Style.names.get($at) ?? "", value))
			}
			Absent => {}
		}
		$at = $at + 1
	}
	$out
}

container : Str, TeaUi.BoxProps, List(TeaRuntime.VNode(msg)) -> TeaRuntime.VNode(msg)
container = |tag, props, kids|
	TeaRuntime.elem({ tag, key: props.key, attrs: styled(props.style, named(props.label, [])), props: [], listeners: [], focus_name: Unnamed, children: kids })
