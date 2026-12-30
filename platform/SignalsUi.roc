import Color
import Input
import Signals exposing [Elem, HandlerOf, Signal]
import Style
import engine.EngineHost

## The user interface vocabulary for `Signals` programs. `TeaUi` has the same
## builders and produces the same elements, with values in place of signals.
##
## A control takes its subject first and its props second. A container takes
## its props first and its children last.
SignalsUi := [].{

	Style : Style.Style

	Color : Color.Color

	## A style that follows state, in place of the fixed `style`. Only the
	## properties that change are sent.
	Restyle(ctx) : [Fixed, Follows(Signal(ctx, Style.Style))]

	WindowProps(ctx) := {
		title : Signal(ctx, Str),
		width : U32 ?? 960,
		height : U32 ?? 640,
		style : Style.Style ?? {},
		restyle : Restyle(ctx) ?? Fixed,
	}

	## The application's window. The root of a view is a window.
	window : WindowProps(ctx), List(Elem(ctx)) -> Elem(ctx)
	window = |props, kids|
		Signals.element(
			"gui-window",
			[
				Signals.attr_s("title", props.title),
				Signals.attr("open-width", props.width.to_str()),
				Signals.attr("open-height", props.height.to_str()),
				styled(props.style, props.restyle),
			],
			kids,
		)

	BoxProps(ctx) := {
		## What assistive technology and specifications call this region.
		label : Signal(ctx, Str) ?? Signals.const(""),
		style : Style.Style ?? {},
		restyle : Restyle(ctx) ?? Fixed,
	}

	## Children laid out from top to bottom.
	column : BoxProps(ctx), List(Elem(ctx)) -> Elem(ctx)
	column = |props, kids| Signals.element("gui-column", named(props.label, [styled(props.style, props.restyle)]), kids)

	## Children laid out along the reading direction.
	row : BoxProps(ctx), List(Elem(ctx)) -> Elem(ctx)
	row = |props, kids| Signals.element("gui-row", named(props.label, [styled(props.style, props.restyle)]), kids)

	TextProps(ctx) := {
		style : Style.Style ?? {},
		restyle : Restyle(ctx) ?? Fixed,
	}

	## Text that a person reads.
	text : Signal(ctx, Str), TextProps(ctx) -> Elem(ctx)
	text = |content, props| Signals.element("gui-text", [styled(props.style, props.restyle)], [Signals.text_s(content)])

	ButtonProps(ctx) := {
		on_press : HandlerOf(ctx, Signals.Click),
		enabled : Signal(ctx, Bool) ?? Signals.const(Bool.True),

		## The accessible name, when the caption alone does not say enough.
		label : Signal(ctx, Str) ?? Signals.const(""),
		style : Style.Style ?? {},
		restyle : Restyle(ctx) ?? Fixed,
	}

	## Runs `on_press` when a person activates it by pointer or keyboard.
	button : Signal(ctx, Str), ButtonProps(ctx) -> Elem(ctx)
	button = |caption, props|
		Signals.element(
			"gui-button",
			named(props.label, enabled(props.enabled, [Signals.on_click(props.on_press), styled(props.style, props.restyle)])),
			[Signals.text_s(caption)],
		)

	## Run a handler for a key chord anywhere in the window.
	shortcut : List(Input.Chord), HandlerOf(ctx, Signals.Key) -> Elem(ctx)
		where [ctx.outside_rows : () -> Signals.OutsideRows(ctx)]
	shortcut = |chords, on_key| {
		keymap = Signals.const(Signals.Keymap.prevent(chords.map(Input.Chord.to_signals)))
		Signals.element("gui-shortcut", [Signals.on_document_key({ keymap: keymap }, on_key)], [])
	}
}

styled : Style.Style, SignalsUi.Restyle(ctx) -> Signals.Attr(ctx)
styled = |style, restyle| match restyle {
	Fixed => EngineHost.attrs_s(Signals.const(style), style_names, Style.values)
	Follows(signal) => EngineHost.attrs_s(signal, style_names, Style.values)
}

style_names : List(Signals.AttrName)
style_names = Style.names.map(|name| Signals.AttrName.from_str(name) ?? crash "internal: a style name is not an attribute name")

named : Signal(ctx, Str), List(Signals.Attr(ctx)) -> List(Signals.Attr(ctx))
named = |label, attrs| match EngineHost.constant_value(label) {
	Ok("") => attrs
	_ => attrs.append(Signals.attr_s("label", label))
}

enabled : Signal(ctx, Bool), List(Signals.Attr(ctx)) -> List(Signals.Attr(ctx))
enabled = |on, attrs| match EngineHost.constant_value(on) {
	Ok(True) => attrs
	_ => attrs.append(EngineHost.attrs_s(on, ["enabled"], |now| [if (now) Absent else Present("false")]))
}
