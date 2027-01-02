import "queries/health.sql" as health_sql : Str
import "queries/summary.sql" as summary_sql : Str
import "queries/ticks.sql" as ticks_sql : Str
import "queries/turns.sql" as turns_sql : Str
import "queries/commands.sql" as commands_sql : Str
import "queries/syncs.sql" as syncs_sql : Str
import "queries/frames.sql" as frames_sql : Str
import "queries/input_latency.sql" as input_latency_sql : Str
import "queries/effects.sql" as effects_sql : Str
import "queries/jobs.sql" as jobs_sql : Str
import "queries/allocations.sql" as allocations_sql : Str
import "queries/resources.sql" as resources_sql : Str
import "queries/spec_steps.sql" as spec_steps_sql : Str
import "queries/logs.sql" as logs_sql : Str
import "queries/moments.sql" as moments_sql : Str
import "queries/timeline.sql" as timeline_sql : Str
import "queries/counts.sql" as counts_sql : Str
import "queries/growth.sql" as growth_sql : Str
import "queries/tick.sql" as tick_sql : Str
import "queries/frame.sql" as frame_sql : Str

## The queries, read from their files. A file asks one question, and each
## of its statements has a title and a note in the comment above it.
Pack := [].{

	## `SCHEMA_VERSION` of `crates/observe/src/tables.rs`.
	schema_version : Str
	schema_version = "4"

	## Asks a file for its schema version. Another database has no such table.
	version_sql : Str
	version_sql = "SELECT value FROM metadata WHERE key = 'schema_version'"

	## `holes` is how many values the statement takes, as ?1, ?2 and on.
	Statement : { title : Str, note : Str, sql : Str, holes : U64 }

	Query : { name : Str, question : Str, statements : List(Statement) }

	## An answer. A cell that is `unknown` was not measured or does not apply.
	Table : { title : Str, note : Str, columns : List(Str), rows : List(List(Str)) }

	unknown : Str
	unknown = "-"

	## What stands in the place of the rows when there are none.
	nothing : Str
	nothing = "nothing was recorded"

	## What a table shows, from left to right and from top to bottom.
	texts : Table -> List(Str)
	texts = |{ title, note, columns, rows }| [title].concat(if (note.is_empty()) [] else [note]).concat(if (rows.is_empty()) [Pack.nothing] else columns.concat(rows.join()))

	## A number that is not whole, as `sqlite3` writes it.
	real : F64 -> Str
	real = |x| {
		text = x.to_str()
		if (text.contains(".") or text.contains("e")) text else "${text}.0"
	}

	## Why a file with this schema version can't be read, if it can't.
	readable : Str -> Try({}, Str)
	readable = |version|
		if version == Pack.schema_version {
			Ok({})
		} else {
			Err("it has schema version ${version}, and this version reads ${Pack.schema_version}; record it again")
		}

	all : List(Query)
	all = files.map(|(name, text)| read(name, text))

	names : List(Str)
	names = files.map(|(name, _)| name)

	## Whether the query is about one tick or one frame, and needs its number.
	needs_id : Str -> Bool
	needs_id = |name| name == "tick" or name == "frame"

	## `overview` is the two queries to begin with, as one.
	find : Str -> Query
	find = |name| if (name == "overview") overview else match files.find_first(|(known, _)| known == name) {
		Ok((_, text)) => read(name, text)
		Err(_) => crash "the pack has no query ${name}"
	}

	## Whether a column holds numbers, which line up at their end.
	is_number : List(List(Str)), U64 -> Bool
	is_number = |rows, column| {
		cells = rows.keep_oks(|row| row.get(column)).keep_if(|cell| cell != Pack.unknown)
		!cells.is_empty() and cells.all(|cell| F64.from_str(cell).is_ok())
	}
}

files : List((Str, Str))
files = [
	("health", health_sql),
	("summary", summary_sql),
	("ticks", ticks_sql),
	("turns", turns_sql),
	("commands", commands_sql),
	("syncs", syncs_sql),
	("frames", frames_sql),
	("input_latency", input_latency_sql),
	("effects", effects_sql),
	("jobs", jobs_sql),
	("allocations", allocations_sql),
	("resources", resources_sql),
	("spec_steps", spec_steps_sql),
	("logs", logs_sql),
	("moments", moments_sql),
	("timeline", timeline_sql),
	("counts", counts_sql),
	("growth", growth_sql),
	("tick", tick_sql),
	("frame", frame_sql),
]

overview : Pack.Query
overview = {
	health = read("health", health_sql)
	{ name: "overview", question: health.question, statements: health.statements.concat(read("summary", summary_sql).statements) }
}

read : Str, Str -> Pack.Query
read = |name, text| {
	question = (text.split_on("\n").first() ?? "").drop_prefix("-- ${name}.sql: ")
	{ name, question, statements: text.split_on(";\n").keep_oks(statement) }
}

statement : Str -> Try(Pack.Statement, [NoTitle])
statement = |text| {
	lines = text.split_on("\n")
	(said, sql) = lines.fold(
		([], []),
		|(before, code), line|
			if is_title(line) {
				([line.drop_prefix("-- ").split_first(". ").map_ok(|parts| parts.after) ?? ""], [])
			} else if line.starts_with("--") {
				(if (before.is_empty()) [] else before.append(line.drop_prefix("--").trim()), code)
			} else {
				(before, code.append(line))
			},
	)
	if said.is_empty() {
		return Err(NoTitle)
	}
	words = Str.join_with(said, " ").trim().replace_each("`", "")
	body = Str.join_with(sql, "\n").trim()
	{ title, note } = match words.split_first(". ") {
		Ok({ before, after }) => { title: before, note: after }
		Err(_) => { title: words.drop_suffix("."), note: "" }
	}
	holes = [5.U64, 4, 3, 2, 1].find_first(|n| body.contains("?${n.to_str()}")) ?? 0
	Ok({ title, note, sql: body, holes })
}

## Whether a statement rounds to decimal places. The programs that ask the
## queries hold different versions of SQLite, which don't agree on a value that
## is halfway, such as 0.0195. Halfway to a whole number is exact, so a query
## rounds to one and divides after it.
rounds_to_places : Str -> Bool
rounds_to_places = |sql|
	sql.split_on("ROUND(").drop_first(1).any(
		|rest| rest.to_utf8().fold(
			{ depth: 1.U64, found: Bool.False },
			|{ depth, found }, byte|
				if depth == 0 {
					{ depth, found }
				} else match byte {
					'(' => { depth: depth + 1, found }
					')' => { depth: depth - 1, found }
					',' => { depth, found: found or depth == 1 }
					_ => { depth, found }
				},
		).found,
	)

is_title : Str -> Bool
is_title = |line| ["1", "2", "3", "4", "5", "6", "7", "8", "9"].any(|n| line.starts_with("-- ${n}. "))

expect Pack.all.all(|{ question, statements, .. }| question.ends_with("?") and !statements.is_empty())
expect Pack.all.all(|{ statements, .. }| statements.all(|{ title, sql, .. }| !title.is_empty() and (sql.starts_with("SELECT") or sql.starts_with("WITH"))))
expect files.all(|(_, text)| !rounds_to_places(text))
expect rounds_to_places("SELECT ROUND(MAX(a, b) / 1e6, 3)") and !rounds_to_places("SELECT ROUND(MAX(a, b) / 1e3) / 1e3, c")
expect Pack.find("moments").statements.map(|{ holes, .. }| holes) == [5]
expect Pack.find("summary").statements.map(|{ title, .. }| title) == ["Durations", "Amounts"]
expect Pack.find("frame").statements.first().map_ok(|{ title, note, .. }| (title, note)) == Ok(("The frame", "other_ms is what its stages do not hold, such as solving the layout."))
expect Pack.is_number([["1.5", "a"], ["-", "2"]], 0) and !Pack.is_number([["1.5", "a"]], 1)
expect [12.0, 0.5, -3.25].map(Pack.real) == ["12.0", "0.5", "-3.25"]
expect Pack.texts({ title: "T", note: "", columns: ["a"], rows: [["1"], ["-"]] }) == ["T", "a", "1", "-"]
expect Pack.texts({ title: "T", note: "n", columns: ["a"], rows: [] }) == ["T", "n", Pack.nothing]
expect Pack.find("overview").statements.len() == Pack.find("health").statements.len() + 2
