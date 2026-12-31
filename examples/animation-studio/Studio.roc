import pf.Input

## The document of the studio and everything that changes it.
Studio := [].{

	Kind : [Ellipse, Rectangle]

	Layer : { id : U64, name : Str, kind : Kind, x : I32, y : I32, width : U32, height : U32, color : U32 }

	## Where a layer is at one frame. Keys are kept in the order of their
	## frames, with one for each layer and frame.
	Key : { layer : U64, frame : U32, x : I32, y : I32 }

	Document : { layers : List(Layer), keys : List(Key) }

	## `moved` is whether this drag has changed something. A press that only
	## selects leaves nothing to undo.
	Drag : [Idle, Holding({ id : U64, dx : I32, dy : I32, moved : Bool })]

	State : {
		document : Document,
		selected : [Nothing, Layer(U64)],
		drag : Drag,
		undo : List(Document),
		redo : List(Document),
		next : U64,
		frame : U32,
		playing : Bool,
		status : Str,
	}

	Msg : [
		Add(Kind),
		Select(U64),
		Stage(Input.Press),
		Track(Input.Press),
		Undo,
		Redo,
		AddKey,
		Back,
		Forward,
		Play,
		Pause,
		Tick(Try(I64, [Refused, Unavailable])),
	]

	last_frame : U32
	last_frame = 120

	## The track's place on its canvas.
	track_left : I32
	track_left = 8

	track_width : I32
	track_width = 1144

	kind_name : Kind -> Str
	kind_name = |kind| match kind {
		Rectangle => "Rectangle"
		Ellipse => "Ellipse"
	}

	frame_words : U32 -> Str
	frame_words = |frame| "Frame ${frame.to_str()} of ${last_frame.to_str()}"

	initial : State
	initial = {
		document: {
			layers: [
				{ id: 1, name: "Title card", kind: Rectangle, x: 80, y: 70, width: 240, height: 120, color: 0x4f7cac },
				{ id: 2, name: "Accent", kind: Ellipse, x: 380, y: 160, width: 140, height: 140, color: 0xe07a5f },
			],
			keys: [],
		},
		selected: Layer(1),
		drag: Idle,
		undo: [],
		redo: [],
		next: 3,
		frame: 0,
		playing: Bool.False,
		status: "Ready",
	}

	update : State, Msg -> State
	update = |state, msg| match msg {
		Add(kind) => add(state, kind)
		Select(id) => select(state, id)
		Stage(press) => stage(state, press)
		Track({ phase: Down, x, .. }) | Track({ phase: Move, x, .. }) => {
			frame = frame_at(x)
			show({ ..state, frame, status: "Moved to frame ${frame.to_str()}" })
		}
		Track(_) => state
		Undo =>
			match state.undo.last() {
				Err(_) => state
				Ok(before) => restore({ ..state, undo: state.undo.drop_last(1), redo: state.redo.append(state.document), status: "Undid the edit" }, before)
			}
		Redo =>
			match state.redo.last() {
				Err(_) => state
				Ok(after) => restore({ ..state, redo: state.redo.drop_last(1), undo: state.undo.append(state.document), status: "Redid the edit" }, after)
			}
		AddKey =>
			match selected_layer(state) {
				Err(_) => { ..state, status: "Select a layer before adding a keyframe" }
				Ok(layer) => { ..edit(state, with_key(state.document, layer.id, state.frame, layer.x, layer.y)), status: "Keyframe for ${layer.name} at frame ${state.frame.to_str()}" }
			}
		Back => go_to(state, if (state.frame < 10) 0 else state.frame - 10)
		Forward => go_to(state, (state.frame + 10).min(last_frame))
		Play => { ..state, playing: Bool.True, status: "Playing" }
		Pause => { ..state, playing: Bool.False, status: "Paused at frame ${state.frame.to_str()}" }
		Tick(Ok(_)) =>
		# One that was on its way when playback stopped moves nothing.
			if (state.playing) show({ ..state, frame: if (state.frame >= last_frame) 0 else state.frame + 1 }) else state
		Tick(Err(_)) => { ..state, playing: Bool.False, status: "There is no clock to play by" }
	}

	selected_layer : State -> Try(Layer, [NotFound])
	selected_layer = |state| match state.selected {
		Nothing => Err(NotFound)
		Layer(id) => layer_of(state.document, id)
	}

	layer_of : Document, U64 -> Try(Layer, [NotFound])
	layer_of = |document, id| document.layers.find_first(|layer| layer.id == id)

	## How far along the track a frame is.
	place_of : U32 -> I32
	place_of = |frame| track_left + (frame.to_i32_wrap() * track_width) // last_frame.to_i32_wrap()

	frame_at : I32 -> U32
	frame_at = |x| {
		along = (x - track_left).max(0).min(track_width)
		((along * last_frame.to_i32_wrap() + track_width // 2) // track_width).to_u32_wrap()
	}
}

## A new version of the document, with the one before it to return to.
edit : Studio.State, Studio.Document -> Studio.State
edit = |state, document| { ..state, document, undo: state.undo.append(state.document), redo: [] }

add : Studio.State, Studio.Kind -> Studio.State
add = |state, kind| {
	id = state.next
	name = "Layer ${id.to_str()}"
	placed = state.document.layers.len()
	step = (placed % 8).to_i32_wrap()
	round = ((placed // 8) % 12).to_i32_wrap()
	layer = { id, name, kind, x: 300 + step * 40 + round * 18, y: 110 + step * 18 + round * 9, width: 130, height: 90, color: if (kind == Rectangle) 0x81b29a else 0xf2cc8f }
	{ ..edit(state, { ..state.document, layers: state.document.layers.append(layer) }), selected: Layer(id), next: id + 1, status: "Added ${name}" }
}

select : Studio.State, U64 -> Studio.State
select = |state, id| match Studio.layer_of(state.document, id) {
	Err(_) => state
	Ok(layer) => { ..state, selected: Layer(id), status: "Selected ${layer.name}" }
}

stage : Studio.State, Input.Press -> Studio.State
stage = |state, { phase, x, y, target }| match (phase, state.drag) {
	(Down, _) =>
		match pressed(state.document, target) {
			Err(_) => { ..state, selected: Nothing, drag: Idle, status: "Nothing selected" }
			Ok(layer) => { ..select(state, layer.id), drag: Holding({ id: layer.id, dx: x - layer.x, dy: y - layer.y, moved: Bool.False }) }
		}
	(Move, Holding(held)) => {
		# A place belongs to the frame it was set on, so a move is a key there.
		at = { x: x - held.dx, y: y - held.dy }
		layers = state.document.layers.map(|layer| if (layer.id == held.id) { ..layer, x: at.x, y: at.y } else layer)
		document = with_key({ ..state.document, layers }, held.id, state.frame, at.x, at.y)
		# The whole drag is one edit, so only its first step starts one.
		if held.moved {
			{ ..state, document }
		} else {
			{ ..edit(state, document), drag: Holding({ ..held, moved: Bool.True }), status: "Moving" }
		}
	}
	(_, Holding({ moved, .. })) if moved => { ..state, drag: Idle, status: "Moved" }
	_ => { ..state, drag: Idle }
}

pressed : Studio.Document, Input.Target -> Try(Studio.Layer, [NotFound])
pressed = |document, target| match target {
	Nothing => Err(NotFound)
	Shape(key) =>
		match U64.from_str(key) {
			Ok(id) => Studio.layer_of(document, id)
			Err(_) => Err(NotFound)
		}
}

with_key : Studio.Document, U64, U32, I32, I32 -> Studio.Document
with_key = |document, layer, frame, x, y| {
	others = document.keys.keep_if(|key| !(key.layer == layer and key.frame == frame))
	earlier = others.keep_if(|key| key.frame <= frame)
	later = others.keep_if(|key| key.frame > frame)
	{ ..document, keys: earlier.append({ layer, frame, x, y }).concat(later) }
}

go_to : Studio.State, U32 -> Studio.State
go_to = |state, frame| {
	status = if (frame != state.frame) "Moved to frame ${frame.to_str()}" else if (frame == 0) "Already at the first frame" else "Already at the last frame"
	show({ ..state, frame, status })
}

## Put every layer where its keys say it is at this frame. Between two keys it
## is on its way from one to the other. Before the first and after the last it
## stays at that key, and without a key it stays where it is.
show : Studio.State -> Studio.State
show = |state| {
	layers = state.document.layers.map(
		|layer| {
			keys = state.document.keys.keep_if(|key| key.layer == layer.id)
			before = keys.keep_if(|key| key.frame <= state.frame).last()
			after = keys.find_first(|key| key.frame > state.frame)
			match (before, after) {
				(Ok(from), Ok(to)) => {
					part = |a, b| between(a, b, state.frame - from.frame, to.frame - from.frame)
					{ ..layer, x: part(from.x, to.x), y: part(from.y, to.y) }
				}
				(Ok(key), _) | (_, Ok(key)) => { ..layer, x: key.x, y: key.y }
				_ => layer
			}
		},
	)
	{ ..state, document: { ..state.document, layers } }
}

## The nearest whole pixel, away from zero when two are as near, so that a way
## and its return are the same.
between : I32, I32, U32, U32 -> I32
between = |from, to, gone, long| {
	span = long.to_i32_wrap()
	way = (to - from) * gone.to_i32_wrap()
	from + (if (way < 0) way - span // 2 else way + span // 2) // span
}

## Another version of the document at the frame that is shown. The selection
## goes when its layer does.
restore : Studio.State, Studio.Document -> Studio.State
restore = |state, document| {
	now = show({ ..state, document, drag: Idle })
	if (Studio.selected_layer(now).is_ok()) now else { ..now, selected: Nothing }
}

after : List(Studio.Msg) -> Studio.State
after = |msgs| msgs.fold(Studio.initial, Studio.update)

press : [Down, Move, Up, Cancel], I32, I32, Input.Target -> Studio.Msg
press = |phase, x, y, target| Stage({ phase, x, y, target })

expect Studio.frame_at(Studio.place_of(60)) == 60 and Studio.frame_at(-50) == 0 and Studio.frame_at(5000) == 120

# A way and its return pass the same places.
expect between(0, 5, 1, 2) == 3 and between(5, 0, 1, 2) == 2 and between(0, -5, 1, 2) == -3

# A press that moves nothing is not an edit, and a drag is one.
expect after([press(Down, 90, 90, Shape("1")), press(Up, 90, 90, Shape("1"))]).undo == []

expect {
	moved = after([press(Down, 90, 90, Shape("1")), press(Move, 95, 90, Shape("1")), press(Move, 100, 95, Shape("1")), press(Up, 100, 95, Shape("1"))])
	moved.undo.len() == 1 and moved.document.keys == [{ layer: 1, frame: 0, x: 90, y: 75 }]
}

# Keys stay in the order of their frames, one for each.
expect after([Forward, AddKey, Back, AddKey, AddKey]).document.keys.map(|key| key.frame) == [0, 10]

# A tick after the pause moves nothing.
expect after([Play, Tick(Ok(0)), Pause, Tick(Ok(0))]).frame == 1

# The selection leaves with its layer.
expect after([Add(Ellipse), Undo]).selected == Nothing
