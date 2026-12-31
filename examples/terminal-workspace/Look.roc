import pf.Color
import pf.Style

## The colors and type of the application, in light and in dark.
Look := [].{

	quiet : Color.Color
	quiet = Color.adaptive(0x63636a, 0xa1a1a8)

	line : Color.Color
	line = Color.adaptive(0xdcdce2, 0x3e3e42)

	## Behind lists and panes beside the content.
	side : Color.Color
	side = Color.adaptive(0xf4f4f7, 0x242426)

	## Under what is chosen, and under the pointer.
	chosen : Color.Color
	chosen = Color.adaptive(0xdce8fb, 0x24406b)

	over : Color.Color
	over = Color.adaptive(0xe9e9ee, 0x303034)

	clear : Color.Color
	clear = Color.adaptive(0xf4f4f7, 0x242426)

	## The window itself.
	page : Color.Color
	page = Color.adaptive(0xffffff, 0x1c1c1e)

	ink : Color.Color
	ink = Color.adaptive(0x1c1c1e, 0xf2f2f7)

	bad : Color.Color
	bad = Color.adaptive(0xb3261e, 0xff8a80)

	good : Color.Color
	good = Color.adaptive(0x1b6e3a, 0x7ddc9a)

	accent : Color.Color
	accent = Color.adaptive(0x0a5bc4, 0x7fb2ff)

	title : Style.Style
	title = { font_size: 20, font_weight: 600 }

	heading : Style.Style
	heading = { font_weight: 600 }

	note : Style.Style
	note = { fg: quiet, font_size: 13 }

	## A row or button of a side pane.
	pick : Bool -> Style.Style
	pick = |is_chosen| {
		width: Fill,
		align: Start,
		justify: Start,
		radius: 6,
		border_color: if (is_chosen) chosen else clear,
		padding: 7,
		padding_left: Px(10),
		bg: if (is_chosen) chosen else clear,
		hover_bg: if (is_chosen) chosen else over,
		fg: ink,
	}

	## A button that looks like the text around it.
	link : Style.Style
	link = { bg: page, hover_bg: over, border_color: page, padding: 4, padding_left: Px(6), padding_right: Px(6) }

	column_head : Style.Style
	column_head = { ..link, justify: Start, padding: 6, padding_left: Px(14), fg: quiet, font_size: 13 }
}
