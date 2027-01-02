import Pack

## Two captures side by side. Counts say what changed, because they repeat
## exactly. Times only inform.
Compare := [].{

	## The queries that a comparison needs of each capture, with the place of
	## the statement in each.
	asks : List((Str, U64))
	asks = [("health", 2), ("counts", 0), ("summary", 0)]

	## The answers to `asks` for the two captures.
	tables : List(Pack.Table), List(Pack.Table) -> List(Pack.Table)
	tables = |before, after|
		match (before, after) {
			([run, counts, times], [run_after, counts_after, times_after]) => [
				{
					title: "What differs between the runs",
					note: "Counts compare across machines, and times only on the same one.",
					columns: ["differs", "before", "after"],
					rows: beside(run.rows, run_after.rows, Pack.unknown).keep_if(|{ was, now, .. }| was != now).map(|{ name, was, now }| [name, cell(was, 1), cell(now, 1)]),
				},
				{
					title: "Counts side by side",
					note: counts.note,
					columns: ["count", "before", "after", "change"],
					rows: beside(counts.rows, counts_after.rows, "0").map(|{ name, was, now }| [name, cell(was, 1), cell(now, 1), change(cell(was, 1), cell(now, 1))]),
				},
				{
					title: "Times side by side",
					note: "They inform and decide nothing. They depend on the machine and the moment.",
					columns: ["work", "before n", "after n", "before p50 ms", "after p50 ms", "before p95 ms", "after p95 ms"],
					rows: beside(times.rows, times_after.rows, Pack.unknown).map(|{ name, was, now }| [name, cell(was, 1), cell(now, 1), cell(was, 2), cell(now, 2), cell(was, 3), cell(now, 3)]),
				},
			]
			_ => crash "a comparison needs an answer to each of its asks"
		}
}

## Rows by their first cell, in the order of the first capture. What only one
## capture has gets `missing` in the other.
beside : List(List(Str)), List(List(Str)), Str -> List({ name : Str, was : List(Str), now : List(Str) })
beside = |before, after, missing| {
	name_of = |row| row.first() ?? ""
	row_of = |rows, name| rows.find_first(|row| name_of(row) == name) ?? [name, missing]
	added = after.map(name_of).keep_if(|name| !before.any(|row| name_of(row) == name))
	before.map(name_of).concat(added).map(|name| { name, was: row_of(before, name), now: row_of(after, name) })
}

cell : List(Str), U64 -> Str
cell = |row, at| row.get(at) ?? Pack.unknown

change : Str, Str -> Str
change = |was, now|
	match (I64.from_str(was), I64.from_str(now)) {
		(Ok(a), Ok(b)) => "${if (b > a) "+" else ""}${(b - a).to_str()}"
		_ => Pack.unknown
	}

# ------------------------------------------------------------------- tests

table = |rows| { title: "", note: "", columns: [], rows }

expect {
	before = [table([["os", "linux"], ["spec", "a"]]), table([["turns", "2"], ["allocations", "-"], ["command ATTR", "3"]]), table([["turn", "2", "1.5", "2.5", "3.0", "4.0"]])]
	after = [table([["os", "linux"], ["spec", "b"], ["size", "4"]]), table([["turns", "5"], ["allocations", "7"], ["command MOVE", "1"]]), table([])]
	Compare.tables(before, after).map(|{ rows, .. }| rows)
		== [
			[["spec", "a", "b"], ["size", "-", "4"]],
			# What was not measured has no change, and what is not there was none.
			[["turns", "2", "5", "+3"], ["allocations", "-", "7", "-"], ["command ATTR", "3", "0", "-3"], ["command MOVE", "0", "1", "+1"]],
			[["turn", "2", "-", "1.5", "-", "2.5", "-"]],
		]
}
