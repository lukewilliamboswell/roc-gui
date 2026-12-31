import engine.Engine as Upstream

## Input facts shared by both frontends: what a click, a key or a pointer
## event says, and the chords that a control listens for.
Input := [].{

	## Facts captured for one click: modifiers and optional link details.
	Click : Upstream.Click

	## A pointer's state when the event was dispatched.
	Pointer : Upstream.Pointer

	## A key and the chord the rendered keymap heard.
	Key : { key : Str, code : Str, ctrl : Bool, alt : Bool, shift : Bool, meta : Bool, repeat : Bool, composing : Bool, heard : KeyChord }

	## A key with exact modifiers.
	Chord : KeyChord

	## The chord of the primary shortcut modifier and `key`: Command on macOS
	## and Control elsewhere. `key` is a lower-case letter or a key name such
	## as `"Enter"`.
	primary : Str -> Chord
	primary = |key| KeyChord.plain(key).primary()

	## The chord of `key` with no modifiers, such as `"Escape"`.
	plain : Str -> Chord
	plain = |key| KeyChord.plain(key)

	## The chord of Control and `key`.
	control : Str -> Chord
	control = |key| KeyChord.plain(key).with_ctrl()

	## One step of a press on an element, in whole pixels from its top left.
	## A press belongs to the element until its `Up`, wherever the pointer goes,
	## so `x` and `y` can lie outside. `Cancel` ends a press that has no `Up`.
	## `target` is the canvas shape under the first `Down` and stays the same
	## for the whole press. Elsewhere it is `Nothing`.
	Press : { phase : [Down, Move, Up, Cancel], x : I32, y : I32, target : Target }

	## The key of a canvas shape.
	Target : [Nothing, Shape(Str)]

	## A pointer that moves over a canvas with no button held.
	Hover : [Over({ x : I32, y : I32, target : Target }), Left]

	## One turn of a wheel or one step of a trackpad, in whole pixels, where
	## the pointer was. `dx` and `dy` are positive towards the content's end.
	Wheel : { x : I32, y : I32, dx : I32, dy : I32, target : Target }

	## What a split asks for: the size of the pane it sizes, and whether that
	## pane is folded away. A folded pane keeps `size` to return to.
	Resize : { size : U32, collapsed : Bool }

	## One choice of a `select`. `value` is what an event says, and `label` is
	## what a person reads.
	Choice : { value : Str, label : Str }

	## One tab of `tabs`. A closable tab has a close button.
	Tab := { value : Str, label : Str, closable : Bool ?? Bool.False }.{
		is_eq : _
	}

	## The rows that a list wants around those in sight.
	Window : { start : U64, count : U64 }

	## Read the host's words for these events. The host and the platform are
	## one release, so a word that can't be read is a defect in it.
	read_press : Str -> Press
	read_press = |text| {
		(word, x, y, target) = match text.split_on(" ") {
			[phase, a, b, .. as rest] => (phase, whole(a), whole(b), target_of(rest))
			_ => crash "contract: malformed press ${Str.inspect(text)}"
		}
		phase = match word {
			"down" => Down
			"move" => Move
			"up" => Up
			"cancel" => Cancel
			_ => crash "contract: malformed press ${Str.inspect(text)}"
		}
		{ phase, x, y, target }
	}

	read_hover : Str -> Hover
	read_hover = |text| match text.split_on(" ") {
		["left"] => Left
		["over", x, y, .. as rest] => Over({ x: whole(x), y: whole(y), target: target_of(rest) })
		_ => crash "contract: malformed hover ${Str.inspect(text)}"
	}

	read_wheel : Str -> Wheel
	read_wheel = |text| match text.split_on(" ") {
		[x, y, dx, dy, .. as rest] => { x: whole(x), y: whole(y), dx: whole(dx), dy: whole(dy), target: target_of(rest) }
		_ => crash "contract: malformed wheel ${Str.inspect(text)}"
	}

	read_resize : Str -> Resize
	read_resize = |text| match text.split_on(" ") {
		[size, "open"] => { size: natural(size).to_u32_wrap(), collapsed: Bool.False }
		[size, "folded"] => { size: natural(size).to_u32_wrap(), collapsed: Bool.True }
		_ => crash "contract: malformed resize ${Str.inspect(text)}"
	}

	read_window : Str -> Window
	read_window = |text| match text.split_on(" ") {
		[start, count] => { start: natural(start), count: natural(count) }
		_ => crash "contract: malformed window ${Str.inspect(text)}"
	}

	read_flag : Str -> Bool
	read_flag = |text| match text {
		"true" => Bool.True
		"false" => Bool.False
		_ => crash "contract: malformed flag ${Str.inspect(text)}"
	}

	read_number : Str -> F64
	read_number = |text| F64.from_str(text) ?? crash "contract: malformed number ${Str.inspect(text)}"
}

whole : Str -> I32
whole = |text| I32.from_str(text) ?? crash "contract: malformed coordinate ${Str.inspect(text)}"

natural : Str -> U64
natural = |text| U64.from_str(text) ?? crash "contract: malformed count ${Str.inspect(text)}"

## A shape's key is the rest of the word, so it can hold spaces.
target_of : List(Str) -> Input.Target
target_of = |rest| if (rest.is_empty()) Nothing else Shape(Str.join_with(rest, " "))

KeyChord :: { key : Str, ctrl : Bool, alt : Bool, shift : Bool, meta : Bool, is_primary : Bool }.{
	is_eq : _

	## A chord for `key` with no modifiers, such as `"Escape"`.
	plain : Str -> KeyChord
	plain = |key| { key, ctrl: Bool.False, alt: Bool.False, shift: Bool.False, meta: Bool.False, is_primary: Bool.False }

	## Add the platform's primary shortcut modifier: Command on macOS and
	## Control elsewhere.
	primary : KeyChord -> KeyChord
	primary = |c| { ..c, is_primary: Bool.True }

	## Add Shift to a chord.
	with_shift : KeyChord -> KeyChord
	with_shift = |c| { ..c, shift: Bool.True }

	## Add Control to a chord.
	with_ctrl : KeyChord -> KeyChord
	with_ctrl = |c| { ..c, ctrl: Bool.True }

	## Add Alt (Option) to a chord.
	with_alt : KeyChord -> KeyChord
	with_alt = |c| { ..c, alt: Bool.True }

	## Add Meta (Command, or the Windows key) to a chord.
	with_meta : KeyChord -> KeyChord
	with_meta = |c| { ..c, meta: Bool.True }

	## Convert this chord into the engine's opaque chord.
	to_signals : KeyChord -> Upstream.Chord
	to_signals = |c| {
		var $chord = Upstream.Chord.plain(c.key)
		if c.ctrl {
			$chord = $chord.with_ctrl()
		}
		if c.alt {
			$chord = $chord.with_alt()
		}
		if c.shift {
			$chord = $chord.with_shift()
		}
		if c.meta {
			$chord = $chord.with_meta()
		}
		if c.is_primary {
			$chord = $chord.primary()
		}
		$chord
	}

	## Encode prevented chords as a Protocol 28 `keymap-down` string:
	## `(p|k)(a|o)(C|-)(A|-)(S|-)(M|-)(P|-)<utf8_len>:<key>`.
	keymap_word : List(KeyChord) -> Str
	keymap_word = |chords| Str.join_with(chords.map(encode_chord), "")
}

encode_chord : KeyChord -> Str
encode_chord = |KeyChord.({ key, ctrl, alt, shift, meta, is_primary })| {
	ctrl_flag = if (ctrl) "C" else "-"
	alt_flag = if (alt) "A" else "-"
	shift_flag = if (shift) "S" else "-"
	meta_flag = if (meta) "M" else "-"
	primary_flag = if (is_primary) "P" else "-"
	"pa${ctrl_flag}${alt_flag}${shift_flag}${meta_flag}${primary_flag}${key.count_utf8_bytes().to_str()}:${key}"
}

expect Input.primary("l").to_signals() == Upstream.Chord.plain("l").primary()
expect Input.control("x").with_shift().with_alt().to_signals() == Upstream.Chord.plain("x").with_ctrl().with_shift().with_alt()
expect Input.Chord.keymap_word([Input.primary("l"), Input.control("a"), Input.plain("Escape"), Input.plain("x").with_shift()]) == "pa----P1:lpaC----1:apa-----6:Escapepa--S--1:x"

expect Input.read_press("move -3 12 Layer 5") == { phase: Move, x: -3, y: 12, target: Shape("Layer 5") }
expect Input.read_press("down 0 0").target == Nothing
expect Input.read_hover("left") == Left
expect Input.read_wheel("1 2 -30 4") == { x: 1, y: 2, dx: -30, dy: 4, target: Nothing }
expect Input.read_resize("240 folded") == { size: 240, collapsed: Bool.True }
expect Input.read_window("40 25") == { start: 40, count: 25 }
