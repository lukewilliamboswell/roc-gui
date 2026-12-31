## A native color, or the control's platform default. Colors use `0xRRGGBB`
## literals, or adaptive light/dark pairs resolved by the host at paint time so
## switching window appearance repaints without running a Roc turn.
Color := [Default, Rgb(U32), Adaptive({ light : U32, dark : U32 })].{
	is_eq : _

	## Support color literals such as `bg: 0x24404b`.
	from_numeral : Numeral -> Try(Color, [InvalidNumeral(Str)])
	from_numeral = |numeral| match U32.from_numeral(numeral) {
		Ok(value) => if (value <= 0xffffff) Ok(Rgb(value)) else Err(InvalidNumeral("a colour is 0xRRGGBB, at most 0xffffff"))
		Err(_) => Err(InvalidNumeral("a colour is 0xRRGGBB, at most 0xffffff"))
	}

	## An adaptive color pair: `light` on a light window and `dark` on a dark
	## window. Both values are `0xRRGGBB`.
	adaptive : U32, U32 -> Color
	adaptive = |light, dark| Adaptive({ light, dark })

	## Encode the color as a wire attribute string: `#rrggbb`, or
	## `#rrggbb/#rrggbb` for light and dark. `Default` encodes as `Absent`.
	word : Color -> [Absent, Present(Str)]
	word = |color| match color {
		Default => Absent
		Rgb(value) => Present(hex(value))
		Adaptive({ light, dark }) => Present("${hex(light)}/${hex(dark)}")
	}
}

hex : U32 -> Str
hex = |value| {
	digit = |shift| {
		nibble = value.shr_zf_wrap(shift).bitwise_and(15).to_u8_wrap()
		if (nibble < 10) '0' + nibble else 'a' + nibble - 10
	}
	"#${Str.from_utf8([digit(20), digit(16), digit(12), digit(8), digit(4), digit(0)]) ?? ""}"
}

expect Color.word(Rgb(0x24404b)) == Present("#24404b")
expect Color.word(Color.adaptive(0xffffff, 0x00000a)) == Present("#ffffff/#00000a")
expect Color.word(Default) == Absent
