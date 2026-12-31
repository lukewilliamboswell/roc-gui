## What a folder holds, and the order in which it is shown.
Entries := [].{

	Kind : [Folder, File(U64), Link, Other]

	Entry : { name : Str, kind : Kind, is_hidden : Bool }

	Order : [ByName, ByNameDown, BySize, BySizeDown]

	## Folders first, and then by name without regard to capitals.
	in_order : Entry, Entry -> [Before, Same, After]
	in_order = |a, b| match (a.kind, b.kind) {
		(Folder, Folder) => names(a.name, b.name)
		(Folder, _) => Before
		(_, Folder) => After
		_ => names(a.name, b.name)
	}

	## The entries that a person asked to see. `all` is by name already.
	shown : List(Entry), { filter : Str, hidden : Bool, order : Order } -> List(Entry)
	shown = |all, { filter, hidden, order }| {
		wanted = filter.trim().with_ascii_lowercased()
		kept = all.keep_if(|entry| (hidden or !entry.is_hidden) and (wanted.is_empty() or entry.name.with_ascii_lowercased().contains(wanted)))
		folders = kept.keep_if(|entry| entry.kind == Folder)
		files = kept.keep_if(|entry| entry.kind != Folder)
		match order {
			ByName => kept
			ByNameDown => folders.rev().concat(files.rev())
			BySize => folders.concat(files.sort_with(by_size))
			BySizeDown => folders.concat(files.sort_with(|a, b| by_size(b, a)))
		}
	}

	kind_name : Kind -> Str
	kind_name = |kind| match kind {
		Folder => "Folder"
		File(_) => "File"
		Link => "Link"
		Other => "Device"
	}
}

size_of : Entries.Entry -> U64
size_of = |entry| match entry.kind {
	File(size) => size
	_ => 0
}

by_size : Entries.Entry, Entries.Entry -> [Before, Same, After]
by_size = |a, b| if (size_of(a) < size_of(b)) Before else if (size_of(a) > size_of(b)) After else Same

names : Str, Str -> [Before, Same, After]
names = |a, b| match bytes(a.with_ascii_lowercased().to_utf8(), b.with_ascii_lowercased().to_utf8()) {
	Same => bytes(a.to_utf8(), b.to_utf8())
	other => other
}

bytes : List(U8), List(U8) -> [Before, Same, After]
bytes = |a, b| {
	var $at = 0.U64
	while $at < a.len() and $at < b.len() {
		x = a.get($at) ?? 0
		y = b.get($at) ?? 0
		if x < y {
			return Before
		}
		if x > y {
			return After
		}
		$at = $at + 1
	}
	if (a.len() < b.len()) Before else if (a.len() > b.len()) After else Same
}

example : List(Entries.Entry)
example = [
	{ name: "b.txt", kind: File(1), is_hidden: Bool.False },
	{ name: "A.txt", kind: File(9), is_hidden: Bool.False },
	{ name: ".rc", kind: File(5), is_hidden: Bool.True },
	{ name: "src", kind: Folder, is_hidden: Bool.False },
].sort_with(Entries.in_order)

called = |entries| entries.map(|entry| entry.name)

expect called(example) == ["src", ".rc", "A.txt", "b.txt"]
expect called(Entries.shown(example, { filter: "", hidden: Bool.False, order: BySize })) == ["src", "b.txt", "A.txt"]
expect called(Entries.shown(example, { filter: "TXT", hidden: Bool.True, order: ByNameDown })) == ["b.txt", "A.txt"]
