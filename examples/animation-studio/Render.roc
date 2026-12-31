import pf.Color
import pf.Image
import pf.Input
import pf.Shape
import pf.Style
import pf.Tea
import pf.TeaUi as Ui
import Studio

import "icons/shape-rectangle.svg" as rectangle_icon : List(U8)
import "icons/shape-ellipse.svg" as ellipse_icon : List(U8)

## How the studio looks. Amber marks what is on the timeline, and coral the
## frame that is shown.
Render := [].{
	view : Studio.State -> Tea.View(Studio.Msg)
	view = |state|
		Ui.window(
			{ title: "Animation Studio", width: 1280, height: 720, style: { gap: 12, padding: 16, bg: Color.adaptive(0xe9eef0, 0x172126), fg: ink, font_size: 14 } },
			[
				toolbar(state),
				Ui.row(
					{ label: "Workspace", style: { gap: 12, grow: Bool.True, min_height: Px(0) } },
					[
						layers_panel(state),
						Ui.canvas(
							state.document.layers.map(|layer| figure(layer, state.selected == Layer(layer.id))),
							{ label: "Stage", on_pointer: Handled(|press| Stage(press)), style: { grow: Bool.True, bg: 0xf7f3e8, border_color: Color.adaptive(0xb9c8cc, 0x48666b), border_width: 1, radius: 6 } },
						),
						inspector(state),
					],
				),
				timeline(state),
				Ui.row({ label: "Status bar", style: { ..panel, padding: 10 } }, [Ui.text(state.status, { style: { fg: quiet, font_size: 13 } })]),
				Ui.shortcut([Input.primary("z")], Undo),
				Ui.shortcut([Input.primary("z").with_shift(), Input.primary("y")], Redo),
			],
		)
}

ink : Color.Color
ink = Color.adaptive(0x1d2c33, 0xf4f1de)

quiet : Color.Color
quiet = Color.adaptive(0x55686f, 0x9fb4bd)

edge : Color.Color
edge = Color.adaptive(0xc9d5d9, 0x2c4149)

amber : Color.Color
amber = Color.adaptive(0x9a6700, 0xf2cc8f)

coral : Color.Color
coral = Color.adaptive(0xc8553d, 0xe07a5f)

sunken : Color.Color
sunken = Color.adaptive(0xf8fafb, 0x111c21)

panel : Style.Style
panel = { padding: 12, gap: 10, bg: sunken, border_color: edge, border_width: 1, radius: 6 }

heading : Style.Style
heading = { font_size: 12, font_weight: 600, fg: quiet }

control : Style.Style
control = {
	padding: 10,
	padding_top: Px(7),
	padding_bottom: Px(7),
	bg: Color.adaptive(0xffffff, 0x24404a),
	hover_bg: Color.adaptive(0xe4edf0, 0x2f5462),
	active_bg: Color.adaptive(0xd2e0e4, 0x1b3039),
	disabled_bg: Color.adaptive(0xeef2f3, 0x1a272d),
	disabled_fg: Color.adaptive(0x9aa9ae, 0x5d747d),
	border_color: edge,
}

toolbar : Studio.State -> Tea.View(Studio.Msg)
toolbar = |state|
	Ui.row(
		{ label: "Toolbar", style: { gap: 10, align: Center } },
		[
			Ui.text("Animation Studio", { style: { width: Px(220), font_size: 20, font_weight: 600, fg: amber } }),
			Ui.button("Add rectangle", { on_press: Add(Rectangle), style: control }),
			Ui.button("Add ellipse", { on_press: Add(Ellipse), style: control }),
			Ui.divider({}),
			Ui.button("Undo", { on_press: Undo, enabled: !state.undo.is_empty(), style: control }),
			Ui.button("Redo", { on_press: Redo, enabled: !state.redo.is_empty(), style: control }),
		],
	)

layers_panel : Studio.State -> Tea.View(Studio.Msg)
layers_panel = |{ document, selected, .. }| {
	reveal = match document.layers.find_first_index(|layer| selected == Layer(layer.id)) {
		Ok(at) => Row(at)
		Err(_) => Nowhere
	}
	Ui.column(
		{ label: "Layers", style: { ..panel, width: Px(230) } },
		[
			Ui.text("Layers (${document.layers.len().to_str()})", { style: heading }),
			Ui.list(
				{ label: "Layer list", row_height: 38, reveal: reveal, style: { grow: Bool.True, gap: 0 } },
				document.layers.map(|layer| layer_row(layer, selected == Layer(layer.id))),
			),
		],
	)
}

layer_row : Studio.Layer, Bool -> Tea.View(Studio.Msg)
layer_row = |layer, on| {
	icon = match layer.kind {
		Rectangle => rectangle_picture
		Ellipse => ellipse_picture
	}
	ground = if (on) Color.adaptive(0xd3e4ea, 0x2b4a57) else sunken
	Ui.content_button(
		{
			key: Key(layer.id.to_str()),
			label: "Select ${layer.name}",
			on_press: Select(layer.id),
			style: {
				height: Px(38),
				padding: 8,
				gap: 10,
				justify: Start,
				align: Center,
				bg: ground,
				border_color: ground,
				hover_bg: Color.adaptive(0xe1ebee, 0x35596a),
				fg: ink,
			},
		},
		[
			Ui.image(icon, { label: "${Studio.kind_name(layer.kind)} layer", style: { width: Px(16), height: Px(16) } }),
			Ui.text(layer.name, { style: { grow: Bool.True, text_overflow: Ellipsis } }),
		],
	)
}

rectangle_picture : Image.Image
rectangle_picture = Image.from_bytes(rectangle_icon)

ellipse_picture : Image.Image
ellipse_picture = Image.from_bytes(ellipse_icon)

inspector : Studio.State -> Tea.View(Studio.Msg)
inspector = |state| {
	keys = state.document.keys
	about = match Studio.selected_layer(state) {
		Err(_) => [
			Ui.text("No layer selected", { style: { font_size: 17 } }),
			Ui.text("Select a layer, or press a shape on the stage.", { style: { fg: quiet, font_size: 13 } }),
		]
		Ok(layer) => [
			Ui.text(layer.name, { style: { font_size: 17 } }),
			fact("Kind", Studio.kind_name(layer.kind)),
			fact("Position", "${layer.x.to_str()}, ${layer.y.to_str()}"),
			fact("Size", "${layer.width.to_str()} × ${layer.height.to_str()}"),
			fact("Keyframes", keys.count_if(|key| key.layer == layer.id).to_str()),
		]
	}
	Ui.column(
		{ label: "Inspector", style: { ..panel, width: Px(230) } },
		[Ui.text("Inspector", { style: heading })]
			.concat(about)
			.concat([Ui.text("Keyframes in document: ${keys.len().to_str()}", { style: { fg: quiet, font_size: 12 } })]),
	)
}

fact : Str, Str -> Tea.View(Studio.Msg)
fact = |name, value|
	Ui.row(
		{ style: { gap: 8, font_size: 13 } },
		[
			Ui.text(name, { style: { width: Px(76), fg: quiet } }),
			# Digits of one width don't shift while a drag changes them.
			Ui.text(value, { style: { font_face: Monospace } }),
		],
	)

timeline : Studio.State -> Tea.View(Studio.Msg)
timeline = |state| {
	step = { ..control, width: Px(96) }
	Ui.column(
		{ label: "Timeline", style: panel },
		[
			Ui.row(
				{ style: { align: Center } },
				[
					Ui.button("−10", { label: "Back ten frames", on_press: Back, style: step }),
					if (state.playing) Ui.button("Pause", { on_press: Pause, style: step }) else Ui.button("Play", { on_press: Play, style: step }),
					Ui.button("+10", { label: "Forward ten frames", on_press: Forward, style: step }),
					Ui.button("Add keyframe", { on_press: AddKey, style: control }),
					Ui.spacer(),
					Ui.text(Studio.frame_words(state.frame), { style: { font_size: 15, font_face: Monospace, fg: amber } }),
				],
			),
			Ui.canvas(track(state), { label: "Timeline track", on_pointer: Handled(|press| Track(press)), style: { width: Px(1160), height: Px(92) } }),
		],
	)
}

## Ticks with their numbers, a mark for each keyframe, and the frame shown.
track : Studio.State -> List(Shape.Shape)
track = |{ frame, document, .. }| {
	here = Studio.place_of(frame)
	line = |key, at, to, stroke, stroke_width| Shape.line({ key, x1: at, y1: 44, x2: at, y2: to, stroke, stroke_width })
	bar = |key, width, fill| Shape.rect({ key, x: Studio.track_left, y: 20, width, height: 18, radius: 9, fill })
	ticks = [0, 10, 20, 30, 40, 50, 60, 70, 80, 90, 100, 110, 120].map(
		|at| {
			x = Studio.place_of(at)
			number = Shape.text({ key: "number ${at.to_str()}", x: (x - 15).max(0).min(1130), y: 74, width: 30, text: at.to_str(), align: if (at == 0) Start else if (at == 120) End else Center, fill: quiet })
			if (at % 20 == 0) [line("tick ${at.to_str()}", x, 58, quiet, 1), number] else [line("tick ${at.to_str()}", x, 52, edge, 1)]
		},
	).join()
	marks = document.keys.map(|key|
		Shape.rect({ key: "key ${key.layer.to_str()} ${key.frame.to_str()}", label: "Keyframe ${key.frame.to_str()}", x: Studio.place_of(key.frame) - 5, y: 60, width: 11, height: 11, radius: 2, fill: amber }))
	[
		bar("track", Studio.track_width.to_u32_wrap(), Color.adaptive(0xdde6e9, 0x1d2c33)),
		bar("elapsed", (here - Studio.track_left).to_u32_wrap(), Color.adaptive(0xa9c3cc, 0x35596a)),
	]
		.concat(ticks)
		.concat(marks)
		.concat([
			Shape.rect({ key: "head", x: here - 6, y: 2, width: 13, height: 10, radius: 2, fill: coral }),
			Shape.line({ key: "line", label: "Playhead", x1: here, y1: 2, x2: here, y2: 72, stroke: coral, stroke_width: 2 }),
		])
}

figure : Studio.Layer, Bool -> Shape.Shape
figure = |{ id, name, kind, x, y, width, height, color }, on| {
	key = id.to_str()
	stroke : Color.Color
	stroke = if (on) 0x1d3557 else Default
	stroke_width = if (on) 3 else 1
	match kind {
		Rectangle => Shape.rect({ key, label: name, x, y, width, height, radius: 8, fill: Rgb(color), stroke, stroke_width })
		Ellipse => Shape.ellipse({ key, label: name, x, y, width, height, fill: Rgb(color), stroke, stroke_width })
	}
}
