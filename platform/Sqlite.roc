import engine.EngineHost
import engine.WireCodec
import FileInternal
import HandleWire
import ServiceWire
import SqliteHost
import WaitHost

## Keep an app's data in a SQLite database, or read one a person picked,
## from a worker job. List `Grants.sqlite` and `Grants.workers`.
##
## The SQLite is the one macOS has, so its version is the user's.
##
## A statement that finds the database busy with another job's write waits for
## it, for up to 10 seconds, and holds no worker meanwhile. Then it answers
## `StillBusy`.
Sqlite := [].{

	## A SQL value in its storage class. An empty blob and NULL stay apart.
	Cell : [Null, Int(I64), Real(F64), Text(Str), Blob(List(U8))]

	## One cell per column, in the statement's column order.
	Row : List(Cell)

	## The rows of a result, in order. A job can answer with them as they are,
	## and they cross to the page as one piece of bytes.
	Rows :: { list : List(Row) }.{
		to_list : Rows -> List(Row)
		to_list = |rows| rows.list

		from_list : List(Row) -> Rows
		from_list = |list| { list: list }

		len : Rows -> U64
		len = |rows| rows.list.len()

		is_eq : _

		to_inspect : Rows -> Str
		to_inspect = |rows| Str.inspect(rows.list)

		# TODO(generic-record-write)
		encoder_for : encoding -> (Rows, state -> Try(state, err))
			where [encoding.encode_bytes : encoding, List(U8), state -> Try(state, err)]
		encoder_for = |encoding| {
			Encoding : encoding
			|rows, state| Encoding.encode_bytes(encoding, pack(rows.list), state)
		}

		parser_for : encoding -> (state -> Try({ value : Rows, rest : state }, err))
			where [encoding.parse_bytes : encoding, state -> Try({ value : List(U8), rest : state }, err), encoding.invalid_value : encoding, state -> err]
		parser_for = |encoding| {
			Encoding : encoding
			|state| {
				{ value, rest } = Encoding.parse_bytes(encoding, state)?
				list = unpack(value) ? |_| Encoding.invalid_value(encoding, rest)
				Ok({ value: Rows.({ list: list }), rest })
			}
		}
	}

	## `Truncated`: at least one more row exists. `rows` reads all of them.
	QueryResult : { columns : List(Str), rows : Rows, completeness : [Complete, Truncated] }

	## One read-only statement. `params` bind to ?1, ?2 and on. Never write a
	## value into `sql`. The host stops at 100,000 rows or 16 MiB, whatever
	## `max_rows` says.
	QueryProps := { sql : Str, params : List(Cell) ?? [], max_rows : U32 ?? 500 }

	## One statement with no result columns. `params` bind to ?1, ?2 and on.
	ExecuteProps := { sql : Str, params : List(Cell) ?? [] }

	## One statement with no result columns, run once for each item of `rows`,
	## whose cells bind to ?1, ?2 and on.
	ExecuteEachProps := { sql : Str, rows : Iter(List(Cell)) }

	## One read-only statement. `params` bind to ?1, ?2 and on.
	RowsProps := { sql : Str, params : List(Cell) ?? [] }

	## The row ID is the connection's last one. An insert changes it.
	Changes : { rows_affected : U64, last_insert_rowid : I64 }

	## SQLite's own failure: its extended result code and its message.
	SqlError : { code : I32, message : Str }

	## The SQLite this Mac has.
	Version : { major : U16, minor : U16, patch : U16 }

	## Why the host would not run a statement.
	Refusal : [
		NotOneStatement,

		## `query!` was given a statement that writes or has no columns.
		NotAQuery,

		## `execute!` was given a statement with result columns.
		ReturnsRows,
		WrongParameterCount({ expected : U64, given : U64 }),

		## ATTACH, DETACH, a transaction statement, `load_extension`, a PRAGMA
		## that is not on the list, or a transaction inside another.
		Forbidden,

		## A TEXT value or a column's name is not UTF-8.
		BadUtf8,
		RowTooLarge({ limit : U64 }),

		## A failure, such as a full disk, made SQLite undo the whole
		## transaction, so nothing more runs in it.
		RolledBack,
	]

	OpenError : [
		NotGranted,
		WrongContext,
		InvalidFile,

		## macOS does not let the app look for a journal beside the picked file, so
		## the file can hold half of an interrupted write.
		JournalOutOfReach,
		TooManyDatabases({ limit : U64 }),
		StillBusy({ waited_ms : U64 }),
		FileChanged,
		Sql(SqlError),
	]

	QueryError : [
		Closed,
		WrongContext,
		Refused(Refusal),

		## This Mac's SQLite could not compile the statement: a misspelling, a
		## table that is not there, or SQL that its version lacks.
		NotPrepared({ sqlite : Version, error : SqlError }),

		## Another connection was writing all this time. The statement did nothing.
		StillBusy({ waited_ms : U64 }),

		## Another program changed the picked file while it was being read.
		## Close the database and open the file again.
		FileChanged,

		## The job reads this many streams of rows already.
		TooManyStreams({ limit : U64 }),

		## The statement is sound, and SQLite failed to run it.
		Sql(SqlError),
	]

	## The name of a database of the app's own: 1 to 64 lowercase ASCII letters,
	## digits, `-` and `_`. A Mac's file names can ignore case, so two names that
	## differ in nothing else would be one database.
	DbName :: { text : Str }.{
		from_str : Str -> Try(DbName, [InvalidName])
		from_str = |text| {
			bytes = text.to_utf8()
			if bytes.is_empty() or bytes.len() > 64 or !(bytes.all(name_byte)) {
				Err(InvalidName)
			} else {
				Ok({ text: text })
			}
		}

		## Checks a name written in the app's code as the app compiles.
		from_quote : Str -> Try(DbName, [BadQuotedBytes(Str)])
		from_quote = |text| DbName.from_str(text).map_err(|_| BadQuotedBytes("A database name is 1 to 64 lowercase ASCII letters, digits, - and _."))

		to_str : DbName -> Str
		to_str = |name| name.text

		to_inspect : DbName -> Str
		to_inspect = |name| "DbName(${name.text})"

		is_eq : _
		to_hash : _
	}

	## A fresh private database. It goes when it is closed.
	open_memory! : () => Try(Db, OpenError)
	open_memory! = || open!([0])

	## The app's own database of this name, created if it is not there.
	open_app_db! : { name : DbName } => Try(Db, OpenError)
	open_app_db! = |{ name }| open!(ServiceWire.put_str([1], name.to_str()))

	## A database of this name for this run of the app, created if it is not there.
	## Several jobs can have it open at the same time, and it stays while none has.
	## It goes when the app ends or crashes, and another running copy of the app has
	## its own. `open_app_db!` with the same name opens another one. A hot reload starts the
	## page again in the same run, with the rows still there, so empty the tables first.
	open_temporary_db! : { name : DbName } => Try(Db, OpenError)
	open_temporary_db! = |{ name }| open!(ServiceWire.put_str([3], name.to_str()))

	## A whole file that a person picked or dropped, read-only. A range, and a
	## file that a job or a response made, answer `InvalidFile`. SQLite makes no
	## file beside a copy that came without its `-wal` file.
	open_readonly_file! : FileInternal.File => Try(Db, OpenError)
	open_readonly_file! = |file| {
		{ token, start, len } = FileInternal.file_ref(file)
		open!([2] |> ServiceWire.put_u64(token) |> ServiceWire.put_u64(start) |> ServiceWire.put_u64(len))
	}

	## An open database, which one job or the page has at a time. A job can answer
	## with it, and a request can take it to the next job. Every other copy is then
	## `Closed`, and so is a stream of rows that a job left halfway. On the page no
	## statement runs. It closes at `close!`, when its last copy is dropped, and
	## when a job that has it ends without giving it back.
	Db :: { handle : EngineHost.HostHandle }.{

		## Run one read-only statement and copy its rows.
		query! : Db, QueryProps => Try(QueryResult, QueryError)
		query! = |db, { sql, params, max_rows }| {
			read_rows(run!(db, [0] |> ServiceWire.put_u32(max_rows) |> ServiceWire.put_str(sql) |> put_cells(params))?, Sqlite.decode_rows)
		}

		## Run one statement that has no result columns.
		execute! : Db, ExecuteProps => Try(Changes, QueryError)
		execute! = |db, { sql, params }|
			run!(db, [1] |> ServiceWire.put_str(sql) |> put_cells(params)).map_ok(decode_changes)

		## Run one statement for many rows. All of them are kept or none, in a
		## transaction of its own. Inside `transaction!` that one decides.
		execute_each! : Db, ExecuteEachProps => Try(Changes, QueryError)
		execute_each! = |db, { sql, rows: each }| {
			begun = run!(db, [2, 1])?
			changes = match send_rows!(db, sql, each) {
				Ok(all) => all
				Err(problem) => {
					if begun == [1] {
						_ = run!(db, [4])
					}
					return Err(problem)
				}
			}
			if (begun == [1]) commit!(db).map_ok(|_| changes) else Ok(changes)
		}

		## Every row of a read-only statement, in order, however many there are.
		## They are the rows as they were when the first was read, whatever is
		## written meanwhile. The host reads ahead by at most 256 rows, so
		## memory does not grow with the result.
		##
		## An item is a row, or the failure that ended the stream. The statement
		## starts with the first item, and ends with the last one, when the
		## stream is dropped and at the end of the job.
		rows : Db, RowsProps -> Stream(Try(Row, QueryError))
		rows = |db, { sql, params }| {
			request = rows_request(sql, params)
			Stream.custom({ rows: [], at: 0.U64, after: Start }, Err(Unknown), |state| next_row!(db, request, state))
		}

		## The same rows as `rows`, as many at a time as the host reads: at most
		## 256, and never none. Use it to send a long result to the page or to
		## write it out, because `Rows` cross in one step.
		pieces : Db, RowsProps -> Stream(Try(Rows, QueryError))
		pieces = |db, { sql, params }| {
			request = rows_request(sql, params)
			Stream.custom(Start, Err(Unknown), |after| next_piece!(db, request, after))
		}

		## Keep all that `body!` writes if it answers `Ok`, and none of it if it
		## answers `Err`, or if the job stops. No other connection writes
		## meanwhile. A transaction inside another is `Forbidden`.
		transaction! : Db, (Db => Try(a, err)) => Try(a, [Db(QueryError), User(err)])
		transaction! = |db, body!| {
			_ = run!(db, [2, 0]) ? |problem| Db(problem)
			match body!(db) {
				Ok(value) => commit!(db).map_ok(|_| value).map_err(|problem| Db(problem))
				Err(problem) => {
					_ = run!(db, [4])
					Err(User(problem))
				}
			}
		}

		## Close the database now. One that is closed already stays closed.
		close! : Db => Try({}, [WrongContext])
		close! = |db| match SqliteHost.run!(db.handle.token(), [5]) {
			[0] | [48] => Ok({})
			[254] => Err(WrongContext)
			_ => crash "contract: malformed SQLite close answer"
		}

		## Equal databases are the same open database.
		is_eq : Db, Db -> Bool
		is_eq = |a, b| a.handle.is_eq(b.handle)

		encoder_for : encoding -> (Db, state -> Try(state, err))
			where [encoding.encode_handle : encoding, { attachment : HandleWire.Attachment, metadata : List(WireCodec.Field) }, state -> Try(state, err)]
		encoder_for = |encoding| {
			Encoding : encoding
			|db, state| Encoding.encode_handle(encoding, { attachment: HandleWire.attach(db.handle, []), metadata: [] }, state)
		}

		parser_for : encoding -> (state -> Try({ value : Db, rest : state }, err))
			where [encoding.parse_handle : encoding, { fields : List(WireCodec.FieldKind), state : state } -> Try({ value : { attachment : HandleWire.Attachment, metadata : List(WireCodec.Field) }, rest : state }, err), encoding.invalid_value : encoding, state -> err]
		parser_for = |encoding| {
			Encoding : encoding
			|state| {
				{ value: { attachment, metadata: _ }, rest } = Encoding.parse_handle(encoding, { fields: [], state })?
				{ handle, reach: _ } = HandleWire.take(attachment, db_kind) ? |_| Encoding.invalid_value(encoding, rest)
				Ok({ value: { handle }, rest })
			}
		}

		to_inspect : Db -> Str
		to_inspect = |_| "Db"
	}

	## Private to the platform's tests: the wire of a cell and of a result.
	put_cell : List(U8), Cell -> List(U8)
	put_cell = |bytes, cell| match cell {
		Null => bytes.append(0)
		Int(value) => bytes.append(1) |> ServiceWire.put_i64(value)
		Real(value) => bytes.append(2) |> ServiceWire.put_u64(value.to_bits())
		Text(value) => bytes.append(3) |> ServiceWire.put_str(value)
		Blob(value) => (bytes.append(4) |> ServiceWire.put_u32(value.len().to_u32_wrap())).concat(value)
	}

	decode_rows : List(U8) -> Try(QueryResult, [Malformed, BadUtf8])
	decode_rows = |bytes| {
		{ result, ending } = decode_some(bytes)?
		match ending {
			Whole => Ok(result)
			BadText => Err(BadUtf8)
		}
	}

	## The rows before the first text that is not UTF-8.
	decode_some : List(U8) -> Try({ result : QueryResult, ending : [Whole, BadText] }, [Malformed, BadUtf8])
	decode_some = |bytes| {
		completeness = match bytes.get(0) {
			Ok(0) => Complete
			Ok(1) => Truncated
			_ => return Err(Malformed)
		}
		width = (ServiceWire.get_u32(bytes, 1) ? |_| Malformed).to_u64()
		height = (ServiceWire.get_u32(bytes, 5) ? |_| Malformed).to_u64()
		if width == 0 or width > bytes.len() or height > bytes.len() {
			return Err(Malformed)
		}
		var $at = 9.U64
		var $columns = List.with_capacity(width)
		# TODO(range-loop)
		while $columns.len() < width {
			{ text, after } = read_text(bytes, $at)?
			$columns = $columns.append(text)
			$at = after
		}
		var $rows = List.with_capacity(height)
		while $rows.len() < height {
			var $row = List.with_capacity(width)
			while $row.len() < width {
				match read_cell(bytes, $at) {
					Ok({ cell, after }) => {
						$row = $row.append(cell)
						$at = after
					}
					Err(BadUtf8) => return Ok({ result: { columns: $columns, rows: Rows.from_list($rows), completeness }, ending: BadText })
					Err(Malformed) => return Err(Malformed)
				}
			}
			$rows = $rows.append($row)
		}
		if $at == bytes.len() {
			Ok({ result: { columns: $columns, rows: Rows.from_list($rows), completeness }, ending: Whole })
		} else {
			Err(Malformed)
		}
	}
}

## Rows on their way between a job and the page. They can have any widths,
## because an app can make them.
pack : List(Sqlite.Row) -> List(U8)
pack = |rows| rows.fold(
	[] |> ServiceWire.put_u32(rows.len().to_u32_wrap()),
	|bytes, row| row.fold(bytes |> ServiceWire.put_u32(row.len().to_u32_wrap()), Sqlite.put_cell),
)

unpack : List(U8) -> Try(List(Sqlite.Row), [Malformed, BadUtf8])
unpack = |bytes| {
	height = (ServiceWire.get_u32(bytes, 0) ? |_| Malformed).to_u64()
	if height > bytes.len() {
		return Err(Malformed)
	}
	var $at = 4.U64
	var $rows = List.with_capacity(height)
	# TODO(range-loop)
	while $rows.len() < height {
		width = (ServiceWire.get_u32(bytes, $at) ? |_| Malformed).to_u64()
		$at = $at + 4
		if width > bytes.len() {
			return Err(Malformed)
		}
		var $row = List.with_capacity(width)
		while $row.len() < width {
			{ cell, after } = read_cell(bytes, $at)?
			$row = $row.append(cell)
			$at = after
		}
		$rows = $rows.append($row)
	}
	if ($at == bytes.len()) Ok($rows) else Err(Malformed)
}

name_byte : U8 -> Bool
name_byte = |b| (b >= 'a' and b <= 'z') or (b >= '0' and b <= '9') or b == '-' or b == '_'

open! : List(U8) => Try(Sqlite.Db, Sqlite.OpenError)
open! = |request| {
	var $wait = List.repeat(0.U8, 16)
	var $tries = 0.U64
	while True {
		asked = $wait.concat(request)
		bytes = patiently!(|| SqliteHost.open!(asked))?
		match bytes {
			# Every place is taken, and the host waits for databases that close. It
			# wants back what it said about that wait.
			[224, .. as rest] => {
				$wait = rest
				_ = WaitHost.look_again!(($tries + 1).min(10), $tries)
				$tries = $tries + 1
			}
			_ => match opened(bytes) {
				Ok(token) => return Ok(Sqlite.Db.({ handle: EngineHost.handle_from_box(SqliteHost.boxed!(token)) }))
				Err(failure) => return Err(failure)
			}
		}
	}
}

run! : Sqlite.Db, List(U8) => Try(List(U8), Sqlite.QueryError)
run! = |db, request| answer(patiently!(|| SqliteHost.run!(db.handle.token(), request))?)

commit! : Sqlite.Db => Try({}, Sqlite.QueryError)
commit! = |db| match run!(db, [3]) {
	Ok(_) => Ok({})
	Err(problem) => {
		_ = run!(db, [4])
		Err(problem)
	}
}

## What one hosted call takes or gives.
piece_rows : U64
piece_rows = 256

piece_bytes : U64
piece_bytes = 262_144

## Send the rows in pieces. No rows still have the statement checked.
send_rows! : Sqlite.Db, Str, Iter(List(Sqlite.Cell)) => Try(Sqlite.Changes, Sqlite.QueryError)
send_rows! = |db, sql, rows| {
	head = ServiceWire.put_str([6], sql)
	var $request = head
	var $count = 0.U64
	var $changes = Err(NoneYet)
	for row in rows {
		$request = put_cells($request, row)
		$count = $count + 1
		if $count == piece_rows or $request.len() >= piece_bytes {
			$changes = Ok(add($changes, decode_changes(run!(db, $request)?)))
			$request = head
			$count = 0
		}
	}
	match $changes {
		Ok(all) if $count == 0 => Ok(all)
		_ => Ok(add($changes, decode_changes(run!(db, $request)?)))
	}
}

add : Try(Sqlite.Changes, [NoneYet]), Sqlite.Changes -> Sqlite.Changes
add = |before, now| match before {
	Ok(all) => { ..now, rows_affected: all.rows_affected + now.rows_affected }
	Err(NoneYet) => now
}

rows_request : Str, List(Sqlite.Cell) -> List(U8)
rows_request = |sql, params| [8] |> ServiceWire.put_str(sql) |> put_cells(params)

## The host's kind for a database, `HandleKind.database`.
db_kind : U8
db_kind = 84

## Where the next piece of a stream is. `Fails` is what comes after the last row.
After : [Start, Next({ handle : EngineHost.HostHandle, number : U64 }), Fails(Sqlite.QueryError), Ended]

## The piece that came last, and the place in it.
Reading : { rows : List(Sqlite.Row), at : U64, after : After }

next_row! : Sqlite.Db, List(U8), Reading => Try((Try(Sqlite.Row, Sqlite.QueryError), Reading), [NoMore])
next_row! = |db, request, { rows, at, after }| match rows.get(at) {
	Ok(row) => Ok((Ok(row), { rows, at: at + 1, after }))
	Err(_) => {
		(piece, rest) = next_piece!(db, request, after)?
		match piece.map_ok(|some| some.to_list()) {
			Ok([first, ..] as some) => Ok((Ok(first), { rows: some, at: 1, after: rest }))
			Ok([]) => crash "contract: a piece of SQLite rows is empty"
			Err(problem) => Ok((Err(problem), { rows: [], at: 0, after: rest }))
		}
	}
}

## Pieces without rows are passed over.
next_piece! : Sqlite.Db, List(U8), After => Try((Try(Sqlite.Rows, Sqlite.QueryError), After), [NoMore])
next_piece! = |db, request, start| {
	var $after = start
	while True {
		read = match $after {
			Start => first_piece!(db, request)
			Next({ handle, number: at }) => answer(SqliteHost.run!(handle.token(), ServiceWire.put_u64([], at))).map_ok(|bytes| (bytes, Next({ handle, number: at + 1 })))
			Fails(problem) => Err(problem)
			Ended => return Err(NoMore)
		}
		match read.map_ok(|(bytes, next)| piece(bytes, next)) {
			Ok(Ok((rows, after))) => {
				if rows.len() > 0 {
					return Ok((Ok(rows), after))
				}
				$after = after
			}
			Ok(Err(problem)) | Err(problem) => return Ok((Err(problem), Ended))
		}
	}
}

## The answer has the token for the rest, or 0 when this is all.
first_piece! : Sqlite.Db, List(U8) => Try((List(U8), After), Sqlite.QueryError)
first_piece! = |db, request| {
	bytes = run!(db, request)?
	next = match number(bytes, 0) {
		0 => Ended
		token => Next({ handle: EngineHost.handle_from_box(SqliteHost.boxed!(token)), number: 1 })
	}
	Ok((bytes.drop_first(8), next))
}

piece : List(U8), After -> Try((Sqlite.Rows, After), Sqlite.QueryError)
piece = |bytes, next| {
	{ result, ending } = read_rows(bytes, Sqlite.decode_some)?
	after = match ending {
		BadText => Fails(Refused(BadUtf8))
		Whole => if (result.completeness == Complete) Ended else next
	}
	Ok((result.rows, after))
}

read_rows : List(U8), (List(U8) -> Try(a, [Malformed, BadUtf8])) -> Try(a, Sqlite.QueryError)
read_rows = |bytes, decode| decode(bytes).map_err(
	|failure| match failure {
		BadUtf8 => Refused(BadUtf8)
		Malformed => crash "contract: malformed SQLite rows"
	},
)

## Ask again while another connection writes. The host has done nothing then.
patiently! : (() => List(U8)) => Try(List(U8), [StillBusy({ waited_ms : U64 })])
patiently! = |ask!| {
	var $pause = 1.U64
	var $since = Err(NotYet)
	var $tries = 0.U64
	while True {
		bytes = ask!()
		now = match busy_at(bytes) {
			Ok(ms) => ms
			Err(NotBusy) => return Ok(bytes)
		}
		since = $since ?? now
		waited_ms = now.minus_saturated(since)
		if waited_ms >= busy_ms {
			return Err(StillBusy({ waited_ms: waited_ms }))
		}
		_ = WaitHost.look_again!($pause, $tries)
		$tries = $tries + 1
		$since = Ok(since)
		$pause = ($pause * 2).min(50)
	}
}

busy_ms : U64
busy_ms = 10_000

## When the host found the database busy, in milliseconds on its clock.
busy_at : List(U8) -> Try(U64, [NotBusy])
busy_at = |bytes| match bytes {
	[222, .. as rest] => Ok(number(rest, 0))
	_ => Err(NotBusy)
}

## Read an open's answer: the new database's token, or why there is none.
opened : List(U8) -> Try(U64, Sqlite.OpenError)
opened = |bytes| match bytes {
	[0, .. as rest] => Ok(ServiceWire.get_u64(rest, 0) ?? crash "contract: missing SQLite handle")
	[217] => Err(InvalidFile)
	[218, .. as rest] => Err(TooManyDatabases({ limit: number(rest, 0) }))
	[219, .. as rest] => Err(Sql(sql_error(rest)))
	[223] => Err(FileChanged)
	[225] => Err(JournalOutOfReach)
	[253] => Err(NotGranted)
	[254] => Err(WrongContext)
	_ => crash "contract: unknown SQLite open answer"
}

answer : List(U8) -> Try(List(U8), Sqlite.QueryError)
answer = |bytes| match bytes {
	[0, .. as result] => Ok(result)
	[48] => Err(Closed)
	[218, .. as rest] => Err(TooManyStreams({ limit: number(rest, 0) }))
	[219, .. as rest] => Err(Sql(sql_error(rest)))
	[220, .. as rest] => Err(NotPrepared({ sqlite: version(ServiceWire.get_u32(rest, 0) ?? crash "contract: missing SQLite version"), error: sql_error(rest.drop_first(4)) }))
	[221, .. as rest] => Err(Refused(refusal(rest)))
	[223] => Err(FileChanged)
	[254] => Err(WrongContext)
	_ => crash "contract: unknown SQLite answer"
}

refusal : List(U8) -> Sqlite.Refusal
refusal = |bytes| match bytes {
	[0] => NotOneStatement
	[1] => NotAQuery
	[2] => ReturnsRows
	[3, .. as rest] => WrongParameterCount({ expected: number(rest, 0), given: number(rest, 8) })
	[4] => Forbidden
	[5] => BadUtf8
	[6, .. as rest] => RowTooLarge({ limit: number(rest, 0) })
	[7] => RolledBack
	_ => crash "contract: unknown SQLite refusal"
}

## SQLite writes 3.43.2 as 3043002.
version : U32 -> Sqlite.Version
version = |n| { major: (n // 1_000_000).to_u16_wrap(), minor: ((n // 1000) % 1000).to_u16_wrap(), patch: (n % 1000).to_u16_wrap() }

sql_error : List(U8) -> Sqlite.SqlError
sql_error = |bytes| {
	code: (ServiceWire.get_u32(bytes, 0) ?? crash "contract: missing SQLite code").to_i32_wrap(),
	message: Str.from_utf8(bytes.drop_first(4)) ?? crash "contract: invalid SQLite message",
}

number : List(U8), U64 -> U64
number = |bytes, at| ServiceWire.get_u64(bytes, at) ?? crash "contract: missing SQLite number"

decode_changes : List(U8) -> Sqlite.Changes
decode_changes = |bytes| { rows_affected: number(bytes, 0), last_insert_rowid: number(bytes, 8).to_i64_wrap() }

put_cells : List(U8), List(Sqlite.Cell) -> List(U8)
put_cells = |bytes, cells| cells.fold(bytes |> ServiceWire.put_u32(cells.len().to_u32_wrap()), Sqlite.put_cell)

read_text : List(U8), U64 -> Try({ text : Str, after : U64 }, [Malformed, BadUtf8])
read_text = |bytes, at| match ServiceWire.get_str(bytes, at) {
	Ok((text, after)) => Ok({ text, after })
	Err(InvalidUtf8) => Err(BadUtf8)
	Err(_) => Err(Malformed)
}

read_cell : List(U8), U64 -> Try({ cell : Sqlite.Cell, after : U64 }, [Malformed, BadUtf8])
read_cell = |bytes, at| {
	start = at + 1
	match bytes.get(at) {
		Ok(0) => Ok({ cell: Null, after: start })
		Ok(1) => Ok({ cell: Int(ServiceWire.get_i64(bytes, start) ? |_| Malformed), after: start + 8 })
		Ok(2) => Ok({ cell: Real(F64.from_bits(ServiceWire.get_u64(bytes, start) ? |_| Malformed)), after: start + 8 })
		Ok(3) => {
			{ text, after } = read_text(bytes, start)?
			Ok({ cell: Text(text), after })
		}
		Ok(4) => {
			len = (ServiceWire.get_u32(bytes, start) ? |_| Malformed).to_u64()
			from = start + 4
			if from > bytes.len() or len > bytes.len() - from {
				Err(Malformed)
			} else {
				Ok({ cell: Blob(bytes.sublist({ start: from, len })), after: from + len })
			}
		}
		_ => Err(Malformed)
	}
}

## A result's bytes, as the host writes them.
result_bytes : { completeness : U8, columns : List(Str), rows : List(Sqlite.Row) } -> List(U8)
result_bytes = |{ completeness, columns, rows }| {
	head = [completeness] |> ServiceWire.put_u32(columns.len().to_u32_wrap()) |> ServiceWire.put_u32(rows.len().to_u32_wrap())
	rows.fold(columns.fold(head, ServiceWire.put_str), |bytes, row| row.fold(bytes, Sqlite.put_cell))
}

## Every storage class comes back as it was sent.
expect {
	row = [Null, Int(-2), Real(0.25), Text("Événement"), Blob([0, 255]), Blob([])]
	columns = ["a", "b", "c", "d", "e", "f"]
	Sqlite.decode_rows(result_bytes({ completeness: 1, columns, rows: [row, row] })) == Ok({ columns, rows: Sqlite.Rows.from_list([row, row]), completeness: Truncated })
}

## Rows of any width cross to the page as they were.
expect {
	rows = [[Null, Int(-2), Real(0.25)], [], [Text("Événement"), Blob([0, 255])]]
	unpack(pack(rows)) == Ok(rows) and unpack(pack(rows).append(0)) == Err(Malformed) and unpack(pack(rows).drop_last(1)) == Err(Malformed)
}

## A short result, an unknown cell and bytes left over are malformed.
expect {
	head = [0] |> ServiceWire.put_u32(1) |> ServiceWire.put_u32(1) |> ServiceWire.put_str("x")
	[[0, 1], head, head.append(8), head.concat([4, 2, 0, 0, 0, 1]), head.concat([0, 0])].all(|bytes| Sqlite.decode_rows(bytes) == Err(Malformed))
}

## Text that is not UTF-8 is refused, and never changed.
expect {
	head = [0] |> ServiceWire.put_u32(1) |> ServiceWire.put_u32(1) |> ServiceWire.put_str("x")
	Sqlite.decode_rows(head.concat([3, 1, 0, 0, 0, 255])) == Err(BadUtf8)
}

## A stream gives the rows before such a text, and then the refusal.
expect {
	head = [0] |> ServiceWire.put_u32(1) |> ServiceWire.put_u32(2) |> ServiceWire.put_str("x")
	bytes = Sqlite.put_cell(head, Int(7)).concat([3, 1, 0, 0, 0, 255])
	Sqlite.decode_some(bytes) == Ok({ result: { columns: ["x"], rows: Sqlite.Rows.from_list([[Int(7)]]), completeness: Complete }, ending: BadText })
}

## A database's name cannot leave the app's folder.
expect ["", "a b", "../x", "a/b", "é", "a.db", "Book", Str.repeat("a", 65)].all(|text| Sqlite.DbName.from_str(text) == Err(InvalidName))

expect ["book", "a-1_b", Str.repeat("a", 64)].all(|text| Sqlite.DbName.from_str(text).map_ok(|name| name.to_str()) == Ok(text))

expect {
	name : Sqlite.DbName
	name = "book"
	Str.inspect(name) == "DbName(book)"
}

## Each answer an open can give.
expect opened([0] |> ServiceWire.put_u64(7)) == Ok(7)

expect opened([218] |> ServiceWire.put_u64(16)) == Err(TooManyDatabases({ limit: 16 }))

expect [217, 223, 225, 253, 254].map(|status| opened([status])) == [Err(InvalidFile), Err(FileChanged), Err(JournalOutOfReach), Err(NotGranted), Err(WrongContext)]

expect answer([218] |> ServiceWire.put_u64(16)) == Err(TooManyStreams({ limit: 16 }))

## Each answer a statement can give.
expect answer([48]) == Err(Closed) and answer([223]) == Err(FileChanged) and answer([254]) == Err(WrongContext) and answer([0, 9]) == Ok([9])

expect answer(([219] |> ServiceWire.put_u32(2067)).concat("UNIQUE".to_utf8())) == Err(Sql({ code: 2067, message: "UNIQUE" }))

expect
	answer(([220] |> ServiceWire.put_u32(3_043_002) |> ServiceWire.put_u32(1)).concat("no such table: x".to_utf8()))
		== Err(NotPrepared({ sqlite: { major: 3, minor: 43, patch: 2 }, error: { code: 1, message: "no such table: x" } }))

expect [0, 1, 2, 4, 5, 7].map(|reason| answer([221, reason])) == [NotOneStatement, NotAQuery, ReturnsRows, Forbidden, BadUtf8, RolledBack].map(|reason| Err(Refused(reason)))

expect answer([221, 3] |> ServiceWire.put_u64(2) |> ServiceWire.put_u64(1)) == Err(Refused(WrongParameterCount({ expected: 2, given: 1 })))

expect answer([221, 6] |> ServiceWire.put_u64(16)) == Err(Refused(RowTooLarge({ limit: 16 })))

## A busy database is asked again, and no other failure is.
expect [[222] |> ServiceWire.put_u64(7), [219, 11, 0, 0, 0], [0], [220, 5]].map(busy_at) == [Ok(7), Err(NotBusy), Err(NotBusy), Err(NotBusy)]
