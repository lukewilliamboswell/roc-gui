import pf.Files
import pf.Sqlite
import pf.Worker
import observatory.Pack

## Reads captures in worker jobs. A job opens a file read-only, asks it the
## queries of the pack and closes it again.
Reader := [].{

	## A query of the pack, with the values for ?1, ?2 and on. An empty one is
	## left out.
	Ask : { name : Str, given : List(Str) }

	## `answers` has the tables of each ask for each capture.
	Answer : { answers : List(List(List(Pack.Table))), verdicts : List(Verdict) }

	## The first answer of `health`.
	Verdict : { recording : Str, meaning : Str }

	job : Worker.Task({ files : List(Files.File), asks : List(Ask) }, Try(Answer, Str), Worker.Never)
	job = Worker.task({
		name: "roc-gui/observatory/read",
		run!: |{ files, asks }| Ok(read_all!(files, asks)),
	})
}

## More rows than this are for `sqlite3`.
most_rows : U32
most_rows = 5_000

read_all! : List(Files.File), List(Reader.Ask) => Try(Reader.Answer, Str)
read_all! = |files, asks| {
	var $answers = []
	var $verdicts = []
	for file in files {
		db = Sqlite.open_readonly_file!(file) ? |problem| opening(problem)
		version = match db.query!({ sql: Pack.version_sql }) {
			Ok({ rows, .. }) => first_cell(rows)
			Err(_) => return Err(no_capture)
		}
		Pack.readable(version) ? |why| "The capture can't be read: ${why}"
		var $tables = []
		for { name, given } in asks {
			$tables = $tables.append(ask!(db, name, given)?)
		}
		$answers = $answers.append($tables)
		verdict = ask_one!(db, Pack.find("health").statements.first() ?? crash "health has a verdict", [])?
		$verdicts = $verdicts.append(
			match verdict.rows {
				[[recording, meaning], ..] => { recording, meaning }
				_ => crash "health answers one row of two cells"
			},
		)
		_ = db.close!()
	}
	Ok({ answers: $answers, verdicts: $verdicts })
}

ask! : Sqlite.Db, Str, List(Str) => Try(List(Pack.Table), Str)
ask! = |db, name, given| {
	var $tables = []
	for statement in Pack.find(name).statements {
		$tables = $tables.append(ask_one!(db, statement, given)?)
	}
	Ok($tables)
}

ask_one! : Sqlite.Db, Pack.Statement, List(Str) => Try(Pack.Table, Str)
ask_one! = |db, { title, note, sql, holes }, given| {
	params = given.concat(List.repeat("", 5)).take_first(holes).map(value)
	{ columns, rows, completeness } = db.query!({ sql, params, max_rows: most_rows }) ? |problem| "The capture can't be read: ${reading(problem)}"
	cut = if (completeness == Truncated) " Only the first ${most_rows.to_str()} rows are here." else ""
	Ok({ title, note: "${note}${cut}".trim(), columns, rows: rows.to_list().map(|row| row.map(text)) })
}

value : Str -> Sqlite.Cell
value = |given| if given.is_empty() {
	Null
} else {
	match I64.from_str(given) {
		Ok(n) => Int(n)
		Err(_) => Text(given)
	}
}

text : Sqlite.Cell -> Str
text = |cell| match cell {
	Null => Pack.unknown
	Int(n) => n.to_str()
	Real(x) => Pack.real(x)
	Text(word) => word
	Blob(bytes) => "${bytes.len().to_str()} bytes"
}

first_cell : Sqlite.Rows -> Str
first_cell = |rows| match rows.to_list() {
	[[cell, ..], ..] => text(cell)
	_ => "none"
}

no_capture : Str
no_capture = "The file is not a capture"

opening : Sqlite.OpenError -> Str
opening = |problem| match problem {
	# SQLITE_NOTADB
	Sql({ code: 26, .. }) => no_capture
	Sql({ message, .. }) => "The capture can't be opened: ${message}"
	InvalidFile | FileChanged => "The capture changed or has gone; open it again"
	JournalOutOfReach => "The capture can't be opened: what is beside it can't be read"
	StillBusy(_) => "The capture can't be opened: another program is writing it"
	other => "The capture can't be opened: ${Str.inspect(other)}"
}

reading : Sqlite.QueryError -> Str
reading = |problem| match problem {
	FileChanged => "it changed meanwhile"
	StillBusy(_) => "another program is writing it"
	Sql({ message, .. }) => message
	NotPrepared({ error, .. }) => error.message
	other => Str.inspect(other)
}

expect value("") == Null
expect value("12") == Int(12)
expect value("longest") == Text("longest")
expect text(Null) == "-"
