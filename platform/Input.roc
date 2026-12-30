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
}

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
