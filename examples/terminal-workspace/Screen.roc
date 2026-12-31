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

	## What the list has: its rows from `start`, out of `count`.
	Page : { start : U64, count : U64, rows : List({ number : U64, line : Screen.Line }) }

	## The lines with `wanted` in them that are in the window.
	page : Lines, Str, [Newest, At({ start : U64, count : U64 })] -> Page
	page = |{ gone, all }, wanted, window| {
		part = wanted.with_ascii_lowercased()
		if part.is_empty() {
			{ start, len } = place(window, all.len())
			{ start, count: all.len(), rows: all.sublist({ start, len }).map_with_index(|line, index| { number: gone + start + index, line }) }
		} else {
			found = all.map_with_index(|line, index| { number: gone + index, line }).keep_if(|{ line, .. }| line.text.with_ascii_lowercased().contains(part))
			{ start, len } = place(window, found.len())
			{ start, count: found.len(), rows: found.sublist({ start, len }) }
		}
	}
}

place : [Newest, At({ start : U64, count : U64 })], U64 -> { start : U64, len : U64 }
place = |window, count| match window {
	Newest => {
		len = 80.U64
		{ start: if (count > len) count - len else 0, len }
	}
	At({ start, count: len }) => { start: start.min(count), len }
}

said = |count| List.repeat({ kind: Said, text: "a" }, count)

expect Screen.add(Screen.empty, said(3)).all.len() == 3
expect {
	full = Screen.add(Screen.empty, said(12_000))
	full.gone == 3_000 and full.all.len() == 9_000 and Screen.add(full, said(5_000)).all.len() == 8_999
}
expect {
	lines = { gone: 5, all: [{ kind: Said, text: "One" }, { kind: Said, text: "two" }] }
	numbers = |wanted, window| Screen.page(lines, wanted, window).rows.map(|{ number, .. }| number)
	numbers("TWO", Newest) == [6] and numbers("", At({ start: 1, count: 9 })) == [6] and numbers("", At({ start: 4, count: 9 })) == []
}
expect place(Newest, 200) == { start: 120, len: 80 }
expect place(Newest, 3) == { start: 0, len: 80 }
