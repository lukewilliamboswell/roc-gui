## A picture's encoded bytes, ready to cross to the host. The host reads BMP,
## GIF, JPEG, PNG, SVG, TIFF and WebP, and tells them apart by their bytes.
##
## Making one costs a pass over the bytes. Make it once, where the bytes
## arrive, and keep it in the model. A worker job can make one and answer with
## it, so that a large picture costs the page nothing.
Image :: { word : Str }.{
	is_eq : _
	encoder_for : _
	parser_for : _

	## A picture from a file's bytes, such as those of
	## `import "logo.svg" as logo : List(U8)`.
	from_bytes : List(U8) -> Image
	from_bytes = |bytes| { word: base64(bytes) }

	## The picture as an attribute's text: its bytes in Base64.
	word : Image -> Str
	word = |image| image.word
}

base64 : List(U8) -> Str
base64 = |bytes| {
	var $out = List.with_capacity((bytes.len() + 2) // 3 * 4)
	var $at = 0.U64
	while $at < bytes.len() {
		a = bytes.get($at) ?? 0
		second = bytes.get($at + 1)
		third = bytes.get($at + 2)
		b = second ?? 0
		c = third ?? 0
		$out = $out
			.append(letter(a.shr_zf_wrap(2)))
			.append(letter(a.bitwise_and(3).shl_wrap(4).bitwise_or(b.shr_zf_wrap(4))))
			.append(if (second.is_ok()) letter(b.bitwise_and(15).shl_wrap(2).bitwise_or(c.shr_zf_wrap(6))) else '=')
			.append(if (third.is_ok()) letter(c.bitwise_and(63)) else '=')
		$at = $at + 3
	}
	Str.from_utf8($out) ?? crash "internal: Base64 is ASCII"
}

letter : U8 -> U8
letter = |six|
	if (six < 26)
		'A' + six
	else if (six < 52)
		'a' + six - 26
	else if (six < 62)
		'0' + six - 52
	else if (six == 62) '+' else '/'

expect Image.word(Image.from_bytes("Man".to_utf8())) == "TWFu"
expect Image.word(Image.from_bytes("Ma".to_utf8())) == "TWE="
expect Image.word(Image.from_bytes("M".to_utf8())) == "TQ=="
expect Image.word(Image.from_bytes([])) == ""
expect Image.word(Image.from_bytes([255, 239, 190])) == "/+++"
