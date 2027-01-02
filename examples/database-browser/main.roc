app [grants, main] { pf: platform "../../platform/main.roc" }

import pf.App
import pf.Files
import pf.Format
import pf.Grants
import pf.Input
import pf.Sqlite
import pf.Storage
import pf.Style
import pf.Tea
import pf.TeaUi as Ui
import pf.Worker
import Look
import Queries

## Reads the database that a person chose. The file is open for reading only,
## and only while a job works on it.
grants : Grants.Config
grants = Grants.use([Grants.files, Grants.sqlite, Grants.workers])

Model : {
	region : Format.Region,
	file : [NoFile, Has(Files.File)],
	tables : [Reading, Known(List(Queries.Table)), Unknown(Str)],
	sql : Str,
	limit : U64,

	## Which rows of which table the statement asks for, if the page wrote it.
	page : [Own, Table({ name : Str, offset : U64 })],
	state : [Idle, Running, Failed(Str), Stopped],
	result : [NoResult, Result({ columns : List(Str), rows : List(Sqlite.Row), is_whole : Bool, offset : U64 })],
	window : Input.Window,
	chosen : [NoRow, Row(U64)],
	reveal : [Nowhere, Row(U64)],
	notice : Str,
	side : Input.Resize,
}

Msg : [
	Limit(Str),
	Choose,
	Chose(Try(Files.PickFilesResult, Files.PickFilesError)),
	Last(Try(Files.File, Files.RememberedError)),
	Remembered(Bool),
	Reopen,
	Tables(Try(List(Queries.Table), Worker.Error(Str))),
	Table(Str),
	Turn([Next, Previous]),
	Sql(Str),
	Run,
	Stop,
	Ran(U64, Try(Queries.Result, Worker.Error(Str))),
	Window(Input.Window),
	Pick(U64),
	Step(I64),
	Side(Input.Resize),
]

main : Tea.Program(Model, Msg)
main = Tea.program_boot({ storage_keys: ["rows-at-once"] }, { init, update, view, subscriptions: |_| Tea.no_sub() }).with_id("roc-gui.examples.database-browser").with_workers([Queries.tables.registration(), Queries.run.registration()])

init : App.Boot -> (Model, Tea.Cmd(Msg))
init = |boot| {
	word = App.boot_storage(boot, "rows-at-once") ?? ""
	kept = if (limits.contains(word)) U64.from_str(word) ?? usual else usual
	({ ..empty(boot.region), limit: kept }, Tea.send(Files.remembered("last"), |answer| Last(answer)))
}

usual : U64
usual = 1_000

empty : Format.Region -> Model
empty = |region| {
	region,
	file: NoFile,
	tables: Known([]),
	sql: "",
	limit: usual,
	page: Own,
	state: Idle,
	result: NoResult,
	window: first_rows,
	chosen: NoRow,
	reveal: Nowhere,
	notice: "",
	side: { size: 230, collapsed: Bool.False },
}

first_rows : Input.Window
first_rows = { start: 0, count: 40 }

limits : List(Str)
limits = ["100", "1000", "10000"]

update : Model, Msg -> (Model, Tea.Cmd(Msg))
update = |model, msg|
	match msg {
		Limit(word) => match U64.from_str(word) {
			Ok(limit) => ({ ..model, limit }, Tea.exec(Storage.local_set({ key: "rows-at-once", value: word })))
			_ => (model, Tea.none())
		}
		Choose => (model, Tea.send(Files.pick_files({}), |answer| Chose(answer)))
		Chose(Ok(PickedFiles({ files: [file, ..], .. }))) => {
			(next, command) = open(model, file)
			(next, Tea.batch([command, Tea.send(Files.remember("last", file), |answer| Remembered(answer.is_ok()))]))
		}
		Chose(Ok(PickedFiles(_))) => ({ ..model, notice: "That file can't be read." }, Tea.none())
		Chose(Ok(Canceled)) => (model, Tea.none())
		Chose(Err(_)) => ({ ..model, notice: "The file could not be opened. Try it again." }, Tea.none())
		Last(Ok(file)) => if (model.file == NoFile) open(model, file) else (model, Tea.none())
		Last(Err(Missing)) => (model, Tea.none())
		Last(Err(_)) => ({ ..model, notice: "The database that was open last is not there any more." }, Tea.none())
		Remembered(was) => (if (was) model else { ..model, notice: "This database will not be offered next time." }, Tea.none())
		Reopen => match model.file {
			Has(file) => open(model, file)
			NoFile => (model, Tea.none())
		}
		Tables(Ok(tables)) => ({ ..model, tables: Known(tables) }, Tea.none())
		Tables(Err(problem)) => ({ ..model, tables: Unknown(Queries.broken(problem)) }, Tea.none())
		Table(name) => run({ ..model, sql: Queries.all_of(name, 0), page: Table({ name, offset: 0 }) })
		Turn(way) => match model.page {
			Table({ name, offset }) => {
				at = match way {
					Next => offset + model.limit
					Previous => if (offset > model.limit) offset - model.limit else 0
				}
				run({ ..model, sql: Queries.all_of(name, at), page: Table({ name, offset: at }) })
			}
			Own => (model, Tea.none())
		}
		Sql(sql) => ({ ..model, sql, page: Own }, Tea.none())
		Run => run(model)
		Stop => if (model.state == Running) ({ ..model, state: Stopped }, Tea.cancel("run")) else (model, Tea.none())
		Ran(offset, Ok({ columns, rows, completeness })) => (
			{ ..model, state: Idle, result: Result({ columns, rows: rows.to_list(), is_whole: completeness == Complete, offset }), window: first_rows, chosen: NoRow, reveal: Row(0) },
			Tea.none(),
		)
		Ran(_, Err(problem)) => ({ ..model, state: Failed(Queries.broken(problem)) }, Tea.none())
		Window(window) => ({ ..model, window }, Tea.none())
		Pick(at) => ({ ..model, chosen: Row(at) }, Tea.none())
		Step(by) => {
			count = rows_of(model).len().to_i64_wrap()
			now = match model.chosen {
				Row(at) => at.to_i64_wrap() + by
				NoRow => 0
			}
			at = now.min(count - 1).max(0).to_u64_wrap()
			if (count == 0) (model, Tea.none()) else ({ ..model, chosen: Row(at), reveal: Row(at) }, Tea.none())
		}
		Side(side) => ({ ..model, side }, Tea.none())
	}

open : Model, Files.File -> (Model, Tea.Cmd(Msg))
open = |model, file| (
	{ ..empty(model.region), side: model.side, limit: model.limit, file: Has(file), tables: Reading },
	Tea.batch([Tea.cancel("run"), Tea.latest("tables", Queries.tables.ask(file), |answer| Tables(answer))]),
)

## The newest statement takes the place of one that runs.
run : Model -> (Model, Tea.Cmd(Msg))
run = |model| match model.file {
	Has(file) if !model.sql.trim().is_empty() => {
		offset = match model.page {
			Table({ offset: from, .. }) => from
			Own => 0
		}
		(
			{ ..model, state: Running },
			Tea.latest("run", Queries.run.ask({ file, sql: model.sql, limit: model.limit.to_u32_wrap() }), |answer| Ran(offset, answer)),
		)
	}
	_ => (model, Tea.none())
}

rows_of : Model -> List(Sqlite.Row)
rows_of = |model| match model.result {
	Result({ rows, .. }) => rows
	NoResult => []
}

view : Model -> Tea.View(Msg)
view = |model|
	Ui.window(
		{ title: title(model), width: 1100, height: 700, style: { gap: 0 } },
		match model.file {
			NoFile => [welcome(model)]
			Has(file) => [
				toolbar(model, file),
				Ui.split(
					{ label: "Tables and rows", size: model.side.size, min: 140, max: 500, collapsed: model.side.collapsed, on_resize: |now| Side(now), style: { grow: Bool.True } },
					table_pane(model),
					Ui.column(
						{ style: { gap: 0, grow: Bool.True, width: Fill, height: Fill } },
						[statement_pane(model), result_pane(model), record_pane(model)],
					),
				),
				Ui.shortcut([Input.primary("Enter")], Run),
				Ui.shortcut([Input.plain("Escape")], Stop),
				Ui.shortcut([Input.plain("ArrowDown")], Step(1)),
				Ui.shortcut([Input.plain("ArrowUp")], Step(-1)),
			]
		}.append(Ui.shortcut([Input.primary("o")], Choose)),
	)

title : Model -> Str
title = |model| match model.file {
	Has(file) => file.name()
	NoFile => "Database Browser"
}

welcome : Model -> Tea.View(Msg)
welcome = |model|
	Ui.column(
		{ style: { grow: Bool.True, align: Center, justify: Center, gap: 14, padding: 24 } },
		[
			Ui.text("Look into a SQLite database", { style: Look.title }),
			Ui.text("Database Browser reads the file that you choose and never writes to it.", { style: { fg: Look.quiet, max_width: Px(420), text_align: Center } }),
			Ui.button("Choose a database…", { on_press: Choose }),
			said(model.notice),
		],
	)

said : Str -> Tea.View(Msg)
said = |words| if (words.is_empty()) Tea.fragment([]) else Ui.text(words, { style: { fg: Look.bad } })

toolbar : Model, Files.File -> Tea.View(Msg)
toolbar = |model, file|
	Ui.row(
		{ label: "Toolbar", style: { padding: 10, align: Center, bg: Look.side, border_bottom: Px(1), border_color: Look.line } },
		[
			Ui.text(file.name(), { style: Look.heading }),
			Ui.text(Format.bytes(file.size(), model.region), { style: Look.note }),
			said(model.notice),
			Ui.spacer(),
			Ui.text("Rows at once", { style: { fg: Look.quiet } }),
			Ui.select(model.limit.to_str(), { label: "Rows at once", options: limits.map(|word| { value: word, label: word }), on_change: |now| Limit(now), style: { width: Px(100) } }),
			Ui.button("Read again", { on_press: Reopen }),
			Ui.button("Choose…", { on_press: Choose, label: "Choose a database…" }),
		],
	)

table_pane : Model -> Tea.View(Msg)
table_pane = |model|
	Ui.scroll(
		{ label: "Tables", style: { padding: 8, gap: 2, height: Fill, width: Fill, grow: Bool.True, bg: Look.side } },
		match model.tables {
			Reading => [Ui.text("Reading…", { style: { fg: Look.quiet, padding: 6 } })]
			Unknown(words) => [Ui.text(words, { style: { fg: Look.bad, padding: 6 } })]
			Known([]) => [Ui.text("There are no tables.", { style: { fg: Look.quiet, padding: 6 } })]
			Known(tables) => tables.map(
				|table| {
					is_chosen = match model.page {
						Table({ name, .. }) => name == table.name
						Own => Bool.False
					}
					Ui.content_button(
						{ on_press: Table(table.name), label: table.name, tooltip: table.sql, pressed: if (is_chosen) On else Off, style: Look.pick(is_chosen), key: Key(table.name) },
						[
							Ui.text(table.name, { style: { grow: Bool.True, text_overflow: Ellipsis } }),
							if (table.is_view) Ui.text("view", { style: Look.note }) else Tea.fragment([]),
						],
					)
				},
			)
		},
	)

statement_pane : Model -> Tea.View(Msg)
statement_pane = |model|
	Ui.column(
		{ label: "Statement", style: { padding: 10, border_bottom: Px(1), border_color: Look.line } },
		[
			Ui.text_area(model.sql, { label: "SQL", placeholder: "Choose a table, or write a SELECT", on_input: |now| Sql(now), style: { height: Px(88), font_face: Monospace, font_size: 13 } }),
			Ui.row(
				{ style: { align: Center } },
				[
					Ui.button("Run", { on_press: Run, enabled: !model.sql.trim().is_empty(), tooltip: "Ctrl+Enter" }),
					Ui.button("Stop", { on_press: Stop, enabled: model.state == Running, tooltip: "Escape" }),
					match model.state {
						Running => Ui.text("Running…", { style: { fg: Look.quiet } })
						Failed(words) => Ui.text(words, { style: { fg: Look.bad } })
						Stopped => Ui.text("Stopped. The rows below are from before.", { style: { fg: Look.quiet } })
						Idle => Ui.text(summary(model), { style: { fg: Look.quiet } })
					},
				].concat(
					match (model.page, model.result) {
						(Table({ offset, .. }), Result({ is_whole, .. })) if offset > 0 or !is_whole => [
							Ui.spacer(),
							Ui.button("Previous rows", { on_press: Turn(Previous), enabled: offset > 0 }),
							Ui.button("Next rows", { on_press: Turn(Next), enabled: !is_whole }),
						]
						_ => []
					},
				),
			),
		],
	)

summary : Model -> Str
summary = |model| match model.result {
	NoResult => ""
	Result({ rows, is_whole, offset, .. }) => {
		count = |n| Format.integer(n, model.region)
		if rows.is_empty() {
			"No rows"
		} else if is_whole and offset == 0 {
			if (rows.len() == 1) "1 row" else "${count(rows.len())} rows"
		} else if is_whole {
			"Rows ${count(offset + 1)} to ${count(offset + rows.len())}, the last"
		} else {
			"Rows ${count(offset + 1)} to ${count(offset + rows.len())}, and there are more"
		}
	}
}

cell_width : U32
cell_width = 130

result_pane : Model -> Tea.View(Msg)
result_pane = |model| match model.result {
	NoResult => Ui.spacer()
	Result({ columns, rows, .. }) =>
		Ui.scroll(
			{ label: "Result", axis: Across, style: { grow: Bool.True } },
			[
				Ui.column(
					{ style: { gap: 0, grow: Bool.True, height: Fill, min_width: Px(columns.len().to_u32_wrap() * cell_width + 24) } },
					[
						Ui.row(
							{ label: "Columns", style: { gap: 0, padding_left: Px(8), padding_right: Px(8), bg: Look.side, border_bottom: Px(1), border_color: Look.line } },
							columns.map_with_index(|name, index| Ui.text(name, { tooltip: name, style: { ..grid_cell, text_align: side_of((rows.first() ?? []).get(index) ?? Null), font_weight: 600, font_size: 13 } })),
						),
						Ui.list(
							{ label: "Rows", page: Page({ start: model.window.start.min(rows.len()), count: rows.len() }), on_window: Handled(|now| Window(now)), row_height: 30, reveal: model.reveal, style: { grow: Bool.True, gap: 0 } },
							rows.sublist({ start: model.window.start, len: model.window.count }).map_with_index(|row, index| record_row(model, model.window.start + index, row)),
						),
					],
				),
			],
		)
}

grid_cell : Style.Style
grid_cell = { grow: Bool.True, width: Px(cell_width), padding: 6, text_overflow: Ellipsis }

side_of : Sqlite.Cell -> Style.TextAlign
side_of = |cell| match cell {
	Int(_) | Real(_) => End
	_ => Start
}

record_row : Model, U64, Sqlite.Row -> Tea.View(Msg)
record_row = |model, at, row| {
	is_chosen = model.chosen == Row(at)
	face = if (is_chosen) Look.chosen else Look.page
	Ui.content_button(
		{ label: "Row ${(at + 1).to_str()}", on_press: Pick(at), pressed: if (is_chosen) On else Off, key: Key(at.to_str()), style: { width: Fill, gap: 0, padding: 1, padding_left: Px(8), padding_right: Px(8), radius: 4, bg: face, hover_bg: if (is_chosen) Look.chosen else Look.over, border_color: face, fg: Look.ink } },
		row.map(
			|cell| {
				quiet = match cell {
					Null | Blob(_) => Look.quiet
					_ => Look.ink
				}
				Ui.text(Queries.shown(cell, 200).replace_each("\n", " "), { style: { ..grid_cell, fg: quiet, text_align: side_of(cell) } })
			},
		),
	)
}

## The chosen row with its whole values.
record_pane : Model -> Tea.View(Msg)
record_pane = |model| match (model.result, model.chosen) {
	(Result({ columns, rows, offset, .. }), Row(at)) => match rows.get(at) {
		Ok(row) =>
			Ui.scroll(
				{ label: "Record", style: { height: Px(210), padding: 14, gap: 6, bg: Look.side, border_top: Px(1), border_color: Look.line } },
				[Ui.text("Row ${Format.integer(offset + at + 1, model.region)}", { style: Look.heading })].concat(
					columns.map_with_index(
						|name, index| {
							cell = row.get(index) ?? Null
							Ui.row(
								{ label: name, style: { gap: 12 } },
								[
									Ui.text(name, { style: { width: Px(150), fg: Look.quiet, text_overflow: Ellipsis } }),
									Ui.text(Queries.class(cell), { style: { width: Px(70), fg: Look.quiet, font_size: 12, padding_top: Px(2) } }),
									Ui.text(Queries.shown(cell, 20_000), { style: { grow: Bool.True, width: Px(0) } }),
								],
							)
						},
					),
				),
			)
		Err(_) => Tea.fragment([])
	}
	_ => Tea.fragment([])
}
