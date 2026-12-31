import pf.Color
import pf.Input
import pf.Style

## A long log and how it looks, apart from how the state is kept.
## `virtual-list` and `virtual-list-signals` have the same copy. An entry is
## made when it is shown, as if it were read from a file.
Log := [].{

	## The storage key that says how many entries there are.
	size_key : Str
	size_key = "rows"

	size : Try(Str, _) -> U64
	size = |stored| U64.from_str(stored ?? "") ?? 10_000

	## The entries that the list gets before it has asked for any.
	first_page : Input.Window
	first_page = { start: 0, count: 40 }

	## The places in the log that a window holds.
	places : Input.Window, U64 -> List(U64)
	places = |window, count| {
		var $places = []
		var $at = window.start
		while $at < window.start + window.count and $at < count {
			$places = $places.append($at)
			$at = $at + 1
		}
		$places
	}

	name : U64 -> Str
	name = |at| "Entry ${(at + 1).to_str()}"

	time : U64 -> Str
	time = |at| {
		two = |n| if (n < 10) "0${n.to_str()}" else n.to_str()
		"${two((at // 3600) % 24)}:${two((at // 60) % 60)}:${two(at % 60)}"
	}

	message : U64 -> Str
	message = |at| match at % 4 {
		0 => "The request was accepted"
		1 => "The reply went out after ${(at % 90 + 10).to_str()} ms"
		2 => "A connection was closed"
		_ => "The cache was read"
	}

	total : U64 -> Str
	total = |count| "${count.to_str()} entries"

	## Where a step from the selected entry goes. Without one it starts at the
	## end that it moves away from.
	Selected : [Nothing, At(U64)]

	step : Selected, [Up, Down, First, Last], U64 -> Selected
	step = |selected, way, count| {
		if count == 0 {
			return Nothing
		}
		last = count - 1
		match (way, selected) {
			(First, _) | (Down, Nothing) => At(0)
			(Last, _) | (Up, Nothing) => At(last)
			(Down, At(at)) => At(if (at < last) at + 1 else last)
			(Up, At(at)) => At(if (at > 0) at - 1 else 0)
		}
	}

	words : Selected -> Str
	words = |selected| match selected {
		Nothing => "Nothing selected"
		At(at) => "${Log.name(at)} selected"
	}

	page : Style.Style
	page = { padding: 16, gap: 12 }

	frame : Style.Style
	frame = { grow: Bool.True, gap: 0, border_width: 1, border_color: Color.adaptive(0xd9d9df, 0x48484a), radius: 6 }

	row : Bool -> Style.Style
	row = |selected| {
		height: Px(28),
		align: Center,
		gap: 16,
		padding_left: Px(12),
		padding_right: Px(16),
		bg: if (selected) Color.adaptive(0xdcebff, 0x1f3a5c) else Default,
	}

	clock : Style.Style
	clock = { ..Log.quiet, font_face: Monospace }

	said : Style.Style
	said = { grow: Bool.True, text_overflow: Ellipsis }

	small : Style.Style
	small = { height: Px(22), padding_top: Px(0), padding_bottom: Px(0), font_size: 12 }

	quiet : Style.Style
	quiet = { fg: Color.adaptive(0x6c6c72, 0x98989f) }
}

expect Log.places({ start: 2, count: 3 }, 4) == [2, 3]
expect Log.time(3_725) == "01:02:05"
expect Log.step(Nothing, Up, 5) == At(4)
expect Log.step(At(4), Down, 5) == At(4)
expect Log.step(At(0), Up, 5) == At(0)
expect Log.step(At(3), Down, 0) == Nothing
