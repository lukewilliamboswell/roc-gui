import cli.Path
import cli.Sqlite
import cli.Stdout
import observatory.Compare
import observatory.Growth
import observatory.Pack
import App
import Command

## Read captures.
Reading := [].{

	query! : Str, Command.Query => Try({}, _)
	query! = |capture, wanted| {
		check!(capture)?
		match wanted {
			Overview => {
				print!(ask!(capture, "overview", "")?)?
				Stdout.line!("Ask for more with `gui observe query ${capture} QUERY`: ${Str.join_with(Pack.names, ", ")}")?
			}
			Named({ name, id }) => {
				if name != "health" {
					caution!(capture)?
				}
				tables = ask!(capture, name, id)?
				if Pack.needs_id(name) and tables.first().map_ok(|{ rows, .. }| rows.is_empty()) == Ok(Bool.True) {
					return Err(App.unusable("${capture} has no ${name} ${id}"))
				}
				print!(tables)?
			}
		}
		Ok({})
	}

	compare! : Str, Str => Try({}, _)
	compare! = |before, after| {
		for capture in [before, after] {
			check!(capture)?
			caution!(capture)?
		}
		print!(Reading.tables!([before, after], "compare", "")?)
	}

	## Judge the growth of three captures. Answers the status to exit with.
	growth! : { small : Str, medium : Str, large : Str } => Try(I32, _)
	growth! = |{ small, medium, large }| {
		for capture in [small, medium, large] {
			check!(capture)?
			caution!(capture)?
		}
		{ tables, grows } = grown!([small, medium, large])?
		print!(tables)?
		Ok(if (grows) 1 else 0)
	}

	## What `query`, `compare` or `growth` says of captures.
	tables! : List(Str), Str, Str => Try(List(Pack.Table), _)
	tables! = |captures, name, id|
		match (name, captures) {
			("compare", [before, after]) => Ok(Compare.tables(sides!(before)?, sides!(after)?))
			("compare", _) => Err(App.unusable("a comparison needs two captures"))
			("growth", _) => grown!(captures).map_ok(|{ tables, .. }| tables)
			(_, [capture]) if name == "overview" or Pack.names.contains(name) => ask!(capture, name, id)
			_ => Err(App.unusable("there is no query ${name} of ${captures.len().to_str()} captures"))
		}

	## Run one statement on a capture, with the same value for each hole.
	rows! : Str, Str, List(Sqlite.Value) => Try(List(Sqlite.Row), _)
	rows! = |capture, sql, holes| {
		db = opened!(capture, { mode: ReadOnly })?
		answers = db.query_all!(Sqlite.Query.new(sql, holes), Sqlite.Decoder.row).map_err(|error| failed(capture, error))?
		db.close!().map_err(|error| failed(capture, error))?
		Ok(answers)
	}

	## The first cell of the first row, or nothing.
	first! : Str, Str => Try(Str, _)
	first! = |capture, sql| {
		row = Reading.rows!(capture, sql, [])?.first()
		Ok(row.map_ok(|{ values, .. }| values.first().map_ok(cell) ?? "") ?? "")
	}

	## Make a capture look as if its program was stopped before its end.
	forget_end! : Str => Try({}, _)
	forget_end! = |capture| {
		db = opened!(capture, { mode: ReadWrite })?
		db.execute!("DELETE FROM metadata WHERE key = 'final_state'").map_err(|error| failed(capture, error))?
		db.close!().map_err(|error| failed(capture, error))
	}
}

opened! : Str, Sqlite.OpenOptions => Try(Sqlite.Db, _)
opened! = |capture, how| Sqlite.open!(Path.utf8(capture), how).map_err(|error| failed(capture, error))

failed = |capture, error|
	match error {
		Interrupted => Interrupted
		SqliteErr(found) => App.unusable("${capture} can't be read: ${found.to_str()}")
		Closed => App.defect("${capture} was closed while it was read")
		BadRow(_) => App.unusable("${capture} has text that is not UTF-8")
	}

## A cell as every reader shows it.
cell : Sqlite.Value -> Str
cell = |value|
	match value {
		Null => Pack.unknown
		Integer(n) => n.to_str()
		Real(x) => Pack.real(x)
		String(text) => text
		Bytes(_) => "bytes"
	}

sides! : Str => Try(List(Pack.Table), _)
sides! = |capture| {
	var $tables = []
	for (name, place) in Compare.asks {
		answers = ask!(capture, name, "")?
		$tables = $tables.append(answers.get(place) ?? crash "a comparison asks for a statement that is not there")
	}
	Ok($tables)
}

grown! = |captures| {
	var $rows = []
	for capture in captures {
		$rows = $rows.append((ask!(capture, "growth", "")?.first() ?? crash "the query has a statement").rows)
	}
	Growth.read($rows).map_err(App.unusable)
}

## The answers of a query, one for each statement.
ask! : Str, Str, Str => Try(List(Pack.Table), _)
ask! = |capture, name, id| {
	var $tables = []
	for { title, note, sql, holes } in Pack.find(name).statements {
		given = match I64.from_str(id) {
			Ok(number) => Integer(number)
			Err(_) => Null
		}
		found = Reading.rows!(capture, sql, List.repeat(given, holes))?
		$tables = $tables.append({ title, note, columns: found.first().map_ok(|row| row.column_names) ?? [], rows: found.map(|row| row.values.map(cell)) })
	}
	Ok($tables)
}

## Refuse what this version of the tool can't read.
check! : Str => Try({}, _)
check! = |capture| {
	if !(Path.is_file!(Path.utf8(capture)) ?? Bool.False) {
		return Err(App.unusable("there is no capture ${capture}"))
	}
	match Reading.rows!(capture, Pack.version_sql, []) {
		Ok(found) => {
			version = found.first().map_ok(|{ values, .. }| values.map(cell)) ?? []
			Pack.readable(Str.join_with(version, "")).map_err(|why| App.unusable("${capture} can't be read: ${why}"))
		}
		Err(Stop({ message, .. })) if message.contains("no such table") or message.contains("not a database") => Err(App.unusable("${capture} is not a capture"))
		Err(other) => Err(other)
	}
}

## Say when what follows is not the whole run.
caution! : Str => Try({}, _)
caution! = |capture| {
	verdict = (ask!(capture, "health", "")?.first() ?? crash "health has a verdict").rows.first() ?? []
	if (verdict.first() == Ok("complete")) Ok({}) else Stdout.line!("${capture} is ${Str.join_with(verdict, ": ")}\n")
}

print! : List(Pack.Table) => Try({}, _)
print! = |tables| Stdout.line!("${Str.join_with(tables.map(shown), "\n\n")}\n")

shown : Pack.Table -> Str
shown = |{ title, note, columns, rows }| {
	head = if (note.is_empty()) title else "${title}: ${note}"
	if rows.is_empty() {
		return "${head}\n  ${Pack.nothing}"
	}
	wide = |text| text.to_utf8().count_if(|byte| byte < 128 or byte >= 192)
	lines = [columns].concat(rows)
	padded = columns.map_with_index(
		|_, at| {
			cells = lines.map(|line| line.get(at) ?? "")
			width = cells.fold(0, |most, text| if (wide(text) > most) wide(text) else most)
			numbers = Pack.is_number(rows, at)
			cells.map(|text| if (numbers) "${Str.repeat(" ", width - wide(text))}${text}" else "${text}${Str.repeat(" ", width - wide(text))}")
		},
	)
	body = lines.map_with_index(|_, line| "  ${Str.join_with(padded.map(|column| column.get(line) ?? ""), "  ").trim_end()}")
	"${head}\n${Str.join_with(body, "\n")}"
}

expect shown({ title: "Work", note: "", columns: ["name", "n"], rows: [["é", "10"], ["long", "-"]] }) == "Work\n  name   n\n  é     10\n  long   -"
