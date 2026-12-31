## The lines of one terminal, of which the oldest go when there are too many.
Screen := [].{

	Line : { kind : [Asked, Said, Ended, Wrong], text : Str }

	## `gone` counts the lines that went, so a line keeps its number.
	Lines : { gone : U64, all : List(Screen.Line) }

	empty : Lines
	empty = { gone: 0, all: [] }

	most : U64
	most = 10_000

	add : Lines, List(Screen.Line) -> Lines
	add = |{ gone, all }, more| {
		now = all.concat(more)
		if now.len() <= Screen.most {
			{ gone, all: now }
		} else {
			# Many go at once, so that this is rare. The count always changes,
			# as the list goes to its last row when that has another number.
			spare = now.len() - Screen.most + Screen.most // 10
			extra = if (now.len() - spare == all.len()) spare + 1 else spare
			{ gone: gone + extra, all: now.drop_first(extra) }
		}
	}

	find : Lines, Str -> List({ number : U64, line : Screen.Line })
	find = |{ gone, all }, wanted| {
		numbered = all.map_with_index(|line, index| { number: gone + index, line })
		part = wanted.with_ascii_lowercased()
		if (part.is_empty()) numbered else numbered.keep_if(|{ line, .. }| line.text.with_ascii_lowercased().contains(part))
	}
}

said = |count| List.repeat({ kind: Said, text: "a" }, count)

expect Screen.add(Screen.empty, said(3)).all.len() == 3
expect {
	full = Screen.add(Screen.empty, said(12_000))
	full.gone == 3_000 and full.all.len() == 9_000 and Screen.add(full, said(5_000)).all.len() == 8_999
}
expect Screen.find({ gone: 5, all: [{ kind: Said, text: "One" }, { kind: Said, text: "two" }] }, "TWO").map(|{ number, .. }| number) == [6]
