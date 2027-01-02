## What a program writes, as lines of plain text.
Output := [].{

	## The whole lines in these bytes, and the bytes of the last one, which has
	## not ended. A line that is very long goes on in the next one.
	cut : List(U8) -> { lines : List(Str), rest : List(U8) }
	cut = |bytes| {
		var $lines = []
		var $from = 0.U64
		var $at = 0.U64
		while $at < bytes.len() {
			byte = bytes.get($at) ?? 10
			if byte == 10 or $at - $from >= Output.longest {
				$lines = $lines.append(Output.plain(bytes.sublist({ start: $from, len: $at - $from })))
				$from = if (byte == 10) $at + 1 else $at
			}
			$at = $at + 1
		}
		{ lines: $lines, rest: bytes.drop_first($from) }
	}

	longest : U64
	longest = 8_000

	## Text without the orders to a terminal: colors, movements and titles. Of a
	## line that was written over, the last writing stays.
	plain : List(U8) -> Str
	plain = |bytes| {
		var $out = []
		var $at = 0.U64
		while $at < bytes.len() {
			byte = bytes.get($at) ?? 0
			$at = $at + 1
			if byte == 27 {
				$at = after_order(bytes, $at)
			} else if byte == 9 {
				$out = $out.concat(List.repeat(32, 8 - $out.len() % 8))
			} else if byte == 8 {
				$out = $out.drop_last(1)
			} else if byte == 13 {
				# At the end it belongs to the end of the line.
				$out = if ($at < bytes.len()) [] else $out
			} else if byte >= 32 and byte != 127 {
				$out = $out.append(byte)
			}
		}
		Str.from_utf8_lossy($out)
	}
}

## Where the text goes on after an escape at `at - 1`.
after_order : List(U8), U64 -> U64
after_order = |bytes, at| {
	var $at = at + 1
	match bytes.get(at) {
		Ok('[') => {
			while (bytes.get($at) ?? 64) < 64 {
				$at = $at + 1
			}
			$at + 1
		}
		Ok(']') => {
			while !([7, 92].contains(bytes.get($at) ?? 7)) {
				$at = $at + 1
			}
			$at + 1
		}
		Ok('(') => at + 2
		_ => at + 1
	}
}

expect Output.cut("a\nb\n\nc".to_utf8()) == { lines: ["a", "b", ""], rest: "c".to_utf8() }
expect {
	{ lines, rest } = Output.cut(List.repeat('a', 20_000))
	lines.map(|line| line.count_utf8_bytes()) == [8_000, 8_000] and rest.len() == 4_000
}
expect Output.plain([27, '[', '1', ';', '3', '1', 'm', 'r', 'e', 'd', 27, '[', 'm']) == "red"
expect Output.plain([27, ']', '0', ';', 't', 7, 'x']) == "x"
expect Output.plain("10%\r100%\r".to_utf8()) == "100%"
expect Output.plain("a\tb".to_utf8()) == "a       b"
expect Output.plain([27]) == ""
expect Output.plain([27, '[']) == ""
