import pf.Color
import pf.Style

## Colours and styles that the views share.
Look := [].{

	## Frames and ticks keep their colours wherever they are.
	frame : Color.Color
	frame = Color.adaptive(0xf47230, 0xe76624)

	tick : Color.Color
	tick = Color.adaptive(0x257de0, 0x338ced)

	page : Color.Color
	page = Color.adaptive(0xffffff, 0x1c1c1e)

	faint : Color.Color
	faint = Color.adaptive(0x5f5f66, 0xa2a2a8)

	line : Color.Color
	line = Color.adaptive(0xdcdce1, 0x3a3a3c)

	chosen : Color.Color
	chosen = Color.adaptive(0xdcebff, 0x1f3a5c)

	hover : Color.Color
	hover = Color.adaptive(0xf0f0f3, 0x2c2c2e)

	link : Color.Color
	link = Color.adaptive(0x1757ac, 0x84b9f3)

	quiet : Style.Style
	quiet = { fg: Look.faint, font_size: 12 }

	## Digits that change stay in their place.
	cell : Style.Style
	cell = { font_face: Monospace, font_size: 12, text_overflow: Ellipsis }

	small : Style.Style
	small = { height: Px(28), padding_top: Px(0), padding_bottom: Px(0), font_size: 13 }
}
