## The texts that a person kept, and how they are stored.
Entries := [].{

	Entry : { id : U64, text : Str, is_pinned : Bool }

	## The newest first.
	Kept : List(Entry)

	## Local storage takes at most 1 MiB under a key.
	most_bytes : U64
	most_bytes = 1_000_000

	## Put a text at the top. One that is there already moves up and stays
	## pinned. The oldest that are not pinned go when there is no room.
	add : Kept, Str -> Try(Kept, [Empty, NoRoom])
	add = |kept, text| {
		if text.trim().is_empty() {
			return Err(Empty)
		}
		id = kept.fold(0, |most, entry| most.max(entry.id)) + 1
		(entry, others) = match kept.find_first(|old| old.text == text) {
			Ok(old) => (old, kept.drop_if(|other| other.id == old.id))
			Err(_) => ({ id, text, is_pinned: Bool.False }, kept)
		}
		fit(others.prepend(entry))
	}

	set_pinned : Kept, U64, Bool -> Kept
	set_pinned = |kept, id, is_pinned| kept.map(|entry| if (entry.id == id) { ..entry, is_pinned } else entry)

	## Those that hold what is searched for, pinned ones first.
	shown : Kept, Str -> Kept
	shown = |kept, query| {
		wanted = query.trim().with_ascii_lowercased()
		found = if (wanted.is_empty()) kept else kept.keep_if(|entry| entry.text.with_ascii_lowercased().contains(wanted))
		found.keep_if(|entry| entry.is_pinned).concat(found.drop_if(|entry| entry.is_pinned))
	}

	## A line for each: `+` for one that is pinned or `-`, and the text.
	encode : Kept -> Str
	encode = |kept| Str.join_with(kept.map(|{ text, is_pinned, .. }| (if (is_pinned) "+" else "-").concat(text.replace_each("\\", "\\\\").replace_each("\n", "\\n")).concat("\n")), "")

	decode : Str -> Try(Kept, [Malformed])
	decode = |stored|
		if stored.is_empty() {
			Ok([])
		} else {
			lines = stored.drop_suffix("\n").split_on("\n")
			lines.map_with_index(
				|line, index| {
					id = lines.len() - index
					match line.to_utf8() {
						['+', .. as rest] => Ok({ id, text: unescaped(rest)?, is_pinned: Bool.True })
						['-', .. as rest] => Ok({ id, text: unescaped(rest)?, is_pinned: Bool.False })
						_ => Err(Malformed)
					}
				},
			).map_try(|entry| entry)
		}

	## The first line that says something, for a list.
	headline : Str -> Str
	headline = |text| {
		line = (text.split_on("\n").find_first(|some| !some.trim().is_empty()) ?? "").trim()
		bytes = line.to_utf8()
		if (bytes.len() <= 200) line else Str.from_utf8_lossy(bytes.take_first(200))
	}

	## How long a text is, for those of several lines.
	size : Str -> Str
	size = |text| {
		lines = text.trim().split_on("\n").len()
		if (lines == 1) "" else "${lines.to_str()} lines"
	}
}

fit : Entries.Kept -> Try(Entries.Kept, [Empty, NoRoom])
fit = |kept| {
	var $kept = kept
	var $bytes = Entries.encode(kept).count_utf8_bytes()
	while $bytes > Entries.most_bytes {
		# The newest is the one to keep, so it never makes room itself.
		match $kept.drop_first(1).find_last_index(|entry| !entry.is_pinned) {
			Ok(at) => {
				gone = $kept.sublist({ start: at + 1, len: 1 })
				$kept = $kept.take_first(at + 1).concat($kept.drop_first(at + 2))
				$bytes = $bytes - Entries.encode(gone).count_utf8_bytes()
			}
			Err(_) => return Err(NoRoom)
		}
	}
	Ok($kept)
}

unescaped : List(U8) -> Try(Str, [Malformed])
unescaped = |bytes| {
	var $out = List.with_capacity(bytes.len())
	var $escaped = Bool.False
	for byte in bytes {
		if $escaped {
			$escaped = Bool.False
			$out = match byte {
				'\\' => $out.append('\\')
				'n' => $out.append('\n')
				_ => return Err(Malformed)
			}
		} else if byte == '\\' {
			$escaped = Bool.True
		} else {
			$out = $out.append(byte)
		}
	}
	if ($escaped) Err(Malformed) else Str.from_utf8($out).map_err(|_| Malformed)
}

sample : Entries.Kept
sample = [{ id: 3, text: "a\nb \\n", is_pinned: Bool.False }, { id: 2, text: "Two", is_pinned: Bool.True }, { id: 1, text: "one", is_pinned: Bool.False }]

ids = |kept| kept.map(|entry| entry.id)

expect Entries.decode(Entries.encode(sample)) == Ok(sample)
expect Entries.decode("") == Ok([])
expect Entries.decode("no") == Err(Malformed) and Entries.decode("+a\\") == Err(Malformed)
expect Entries.add(sample, "new").map_ok(ids) == Ok([4, 3, 2, 1])
expect Entries.add(sample, "Two").map_ok(ids) == Ok([2, 3, 1])
expect Entries.add(sample, " \n") == Err(Empty)
expect ids(Entries.shown(sample, "")) == [2, 3, 1]
expect ids(Entries.shown(sample, "TW")) == [2]
expect Entries.add([{ id: 1, text: Str.repeat("x", 600_000), is_pinned: Bool.False }], Str.repeat("y", 600_000)).map_ok(ids) == Ok([2])
expect Entries.add([{ id: 1, text: Str.repeat("x", 600_000), is_pinned: Bool.True }], Str.repeat("y", 600_000)) == Err(NoRoom)
expect Entries.headline("\n  a \nb") == "a" and Entries.size("a\nb\n") == "2 lines"
