## The attribute words that `TeaUi` and `SignalsUi` both write, so that one
## prop can't come out as two different elements.
Words := [].{

	Word : [Absent, Present(Str)]

	## Text that is left out when it is empty.
	some : Str -> Word
	some = |text| if (text.is_empty()) Absent else Present(text)

	## A flag that is left out when it is off.
	on : Bool -> Word
	on = |value| if (value) Present("true") else Absent

	## `enabled` is left out unless it is off.
	enabled : Bool -> Word
	enabled = |value| if (value) Absent else Present("false")

	## A flag that is always said, because it is the control's value.
	flag : Bool -> Word
	flag = |value| Present(if (value) "true" else "false")

	number : U32 -> Word
	number = |value| Present(value.to_str())

	axis : [Across, Down, Both], [Across, Down, Both] -> Word
	axis = |value, usual|
		if (value == usual)
			Absent
		else match value {
			Across => Present("across")
			Down => Present("down")
			Both => Present("both")
		}

	pressed : [Plain, On, Off] -> Word
	pressed = |value| match value {
		Plain => Absent
		On => Present("true")
		Off => Present("false")
	}

	show : [Closed, Open, OnHover] -> Word
	show = |value| match value {
		Closed => Absent
		Open => Present("open")
		OnHover => Present("hover")
	}

	appearance : [System, Light, Dark] -> Word
	appearance = |value| match value {
		System => Absent
		Light => Present("light")
		Dark => Present("dark")
	}

	placement : [Below, Above, Before, After] -> Word
	placement = |value| match value {
		Below => Absent
		Above => Present("above")
		Before => Present("before")
		After => Present("after")
	}

	fit : [Contain, Cover, Fill, None] -> Word
	fit = |value| match value {
		Contain => Absent
		Cover => Present("cover")
		Fill => Present("fill")
		None => Present("none")
	}

	## The attributes of a list's page: `start` and `count`.
	page : [Whole, Page({ start : U64, count : U64 })] -> List(Word)
	page = |value| match value {
		Whole => [Absent, Absent]
		Page({ start, count }) => [Present(start.to_str()), Present(count.to_str())]
	}

	reveal : [Nowhere, Row(U64)] -> Word
	reveal = |value| match value {
		Nowhere => Absent
		Row(index) => Present(index.to_str())
	}

	split_names : List(Str)
	split_names = ["size", "min", "max", "step", "axis", "pane", "collapsible", "collapsed"]

	split : { size : U32, min : U32, max : U32, step : U32, axis : [Across, Down], pane : [First, Second], collapsible : Bool, collapsed : Bool } -> List(Word)
	split = |s| [
		number(s.size),
		number(s.min),
		number(s.max),
		number(s.step),
		match s.axis {
			Across => Absent
			Down => Present("down")
		},
		match s.pane {
			First => Absent
			Second => Present("second")
		},
		on(s.collapsible),
		on(s.collapsed),
	]
}

expect Words.split({ size: 1, min: 2, max: 3, step: 4, axis: Down, pane: Second, collapsible: Bool.True, collapsed: Bool.False }).len() == Words.split_names.len()
expect Words.page(Page({ start: 4, count: 9 })) == [Present("4"), Present("9")]
