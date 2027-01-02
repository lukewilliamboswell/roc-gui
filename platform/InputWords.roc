import Input

## Read the host's words for the events of `Input`. The host and the platform are
## one release, so a word that can't be read is a defect in it.
InputWords := [].{

	read_press : Str -> Input.Press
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

	read_hover : Str -> Input.Hover
	read_hover = |text| match text.split_on(" ") {
		["left"] => Left
		["over", x, y, .. as rest] => Over({ x: whole(x), y: whole(y), target: target_of(rest) })
		_ => crash "contract: malformed hover ${Str.inspect(text)}"
	}

	read_wheel : Str -> Input.Wheel
	read_wheel = |text| match text.split_on(" ") {
		[x, y, dx, dy, .. as rest] => { x: whole(x), y: whole(y), dx: whole(dx), dy: whole(dy), target: target_of(rest) }
		_ => crash "contract: malformed wheel ${Str.inspect(text)}"
	}

	read_resize : Str -> Input.Resize
	read_resize = |text| match text.split_on(" ") {
		[size, "open"] => { size: natural(size).to_u32_wrap(), collapsed: Bool.False }
		[size, "folded"] => { size: natural(size).to_u32_wrap(), collapsed: Bool.True }
		_ => crash "contract: malformed resize ${Str.inspect(text)}"
	}

	read_window : Str -> Input.Window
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

expect InputWords.read_press("move -3 12 Layer 5") == { phase: Move, x: -3, y: 12, target: Shape("Layer 5") }
expect InputWords.read_press("down 0 0").target == Nothing
expect InputWords.read_hover("left") == Left
expect InputWords.read_wheel("1 2 -30 4") == { x: 1, y: 2, dx: -30, dy: 4, target: Nothing }
expect InputWords.read_resize("240 folded") == { size: 240, collapsed: Bool.True }
expect InputWords.read_window("40 25") == { start: 40, count: 25 }
