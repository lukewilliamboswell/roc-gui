import pf.Files
import pf.Sqlite
import pf.Worker

## What the page asks of a database, each in a job that opens the file, reads
## and closes it. Each error is a sentence for the person.
Queries := [].{

	Table : { name : Str, is_view : Bool, sql : Str }

	Result : { columns : List(Str), rows : Sqlite.Rows, completeness : [Complete, Truncated] }

	tables : Worker.Task(Files.File, List(Table), Str)
	tables = Worker.task({
		name: "roc-gui/database-browser/tables",
		run!: |file| {
			{ rows, .. } = ask!(file, "SELECT name, type, coalesce(sql, '') FROM sqlite_schema WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' ORDER BY name COLLATE NOCASE", 10_000)?
			Ok(
				rows.to_list().keep_oks(
					|row| match row {
						[Text(name), Text(kind), Text(sql)] => Ok({ name, is_view: kind == "view", sql })
						_ => Err(Other)
					},
				),
			)
		},
	})

	run : Worker.Task({ file : Files.File, sql : Str, limit : U32 }, Result, Str)
	run = Worker.task({
		name: "roc-gui/database-browser/run",
		run!: |{ file, sql, limit }| ask!(file, sql, limit),
	})

	## All rows of a table from one of them on, as a statement that the person
	## can read and change.
	all_of : Str, U64 -> Str
	all_of = |table, offset| {
		start = "SELECT * FROM \"${table.replace_each("\"", "\"\"")}\""
		if (offset == 0) start else "${start} LIMIT -1 OFFSET ${offset.to_str()}"
	}

	class : Sqlite.Cell -> Str
	class = |cell| match cell {
		Null => "NULL"
		Int(_) => "INTEGER"
		Real(_) => "REAL"
		Text(_) => "TEXT"
		Blob(_) => "BLOB"
	}

	## A value as text of at most `most` bytes.
	shown : Sqlite.Cell, U64 -> Str
	shown = |cell, most| match cell {
		Null => "NULL"
		Int(value) => value.to_str()
		Real(value) => value.to_str()
		Text(value) => {
			bytes = value.to_utf8()
			if (bytes.len() <= most) value else "${Str.from_utf8_lossy(bytes.take_first(most))}…"
		}
		Blob(value) => if (value.len() == 1) "1 byte" else "${value.len().to_str()} bytes"
	}

	broken : Worker.Error(Str) -> Str
	broken = |problem| match problem {
		Failed(words) => words
		NotSent(why) => Worker.explain_not_sent(why)
		_ => "The job ended early. Try it again."
	}
}

ask! : Files.File, Str, U32 => Try(Queries.Result, Str)
ask! = |file, sql, max_rows| {
	db = Sqlite.open_readonly_file!(file) ? open_words
	answer = db.query!({ sql, max_rows }) ? query_words
	_ = db.close!()
	Ok(answer)
}

open_words : Sqlite.OpenError -> Str
open_words = |problem| match problem {
	InvalidFile => "The file can't be read any more. Choose it again."
	JournalOutOfReach => "Another program stopped in the middle of a write, and this application can't reach the journal that would repair it."
	FileChanged => changed
	StillBusy(_) => busy
	Sql({ message, .. }) => "SQLite says: ${message}."
	TooManyDatabases(_) => "Too many databases are open. Try it again."
	NotGranted | WrongContext => "This application may not read databases."
}

query_words : Sqlite.QueryError -> Str
query_words = |problem| match problem {
	NotPrepared({ error, .. }) => "SQLite does not understand it: ${error.message}."
	Sql({ message, .. }) => "SQLite says: ${message}."
	Refused(NotOneStatement) => "Write one statement at a time."
	Refused(NotAQuery) => "This only reads: write a statement that gives rows, such as SELECT."
	Refused(Forbidden) => "This statement reaches out of the database, so it is not run."
	Refused(WrongParameterCount(_)) => "Write the values into the statement: there is nothing to fill in a ? with."
	Refused(RowTooLarge(_)) => "A row is too large to be shown. Name fewer columns."
	Refused(BadUtf8) => "A text in the result is not UTF-8. Leave out its column, or read it with hex()."
	Refused(_) => "SQLite refused the statement."
	StillBusy(_) => busy
	FileChanged => changed
	Closed | WrongContext | TooManyStreams(_) => "The database closed early. Try it again."
}

changed : Str
changed = "The file changed while it was open. Open it again."

busy : Str
busy = "Another program is writing to the database. Try it again."

expect Queries.all_of("a \"b\"", 0) == "SELECT * FROM \"a \"\"b\"\"\""
expect Queries.all_of("t", 100) == "SELECT * FROM \"t\" LIMIT -1 OFFSET 100"
expect Queries.shown(Blob([1]), 9) == "1 byte"
expect Queries.shown(Text("abcdef"), 3) == "abc…"
expect Queries.class(Real(1.5)) == "REAL"
