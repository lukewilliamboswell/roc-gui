app [grants, main] { observatory: "../../observatory/main.roc", pf: platform "../../platform/main.roc" }

import pf.Clipboard
import pf.Clock
import pf.Files
import pf.Grants
import pf.Input
import pf.Style
import pf.Tea
import pf.TeaUi as Ui
import Look
import Reader
import Tables
import Timeline
import observatory.Compare
import observatory.Growth
import observatory.Pack

## Reads the captures that `gui observe record` writes, with the queries that
## `gui observe query` has.
grants : Grants.Config
grants = Grants.use([Grants.workers, Grants.sqlite, Grants.files, Grants.clipboard])

main : Tea.Program(Model, Msg)
main = Tea.program_with({ init: || (start, Tea.none()), update, view, subscriptions }).with_workers([Reader.job.registration()])

## `verdict` is there once a query has answered for the capture.
Capture : { file : Files.File, verdict : [Unread, Read(Reader.Verdict)] }

Place : [Overview, Timeline, Queries, Compare, Growth]

## What a page shows. New answers take the place of the old ones, which stay
## until then.
Page : { tables : List(Pack.Table), problem : Str, waits : Bool, version : U64 }

About : [Nothing, One(Tables.About)]

Model : {
	captures : List(Capture),
	current : U64,

	## The capture to compare with.
	after : U64,
	place : Place,
	query : Str,
	page : Page,
	detail : Page,
	about : About,
	back : List({ place : Place, about : About }),
	span : Timeline.Span,

	## The part of the run in sight, in nanoseconds, or all of it.
	zoom : [Whole, Part({ from : I64, to : I64 })],
	moments : { rows : List(List(Str)), columns : List(Str), start : U64, waits : Bool },
	order : Str,

	## The moment that was chosen last, in nanoseconds.
	chosen : [Nothing, At(I64)],
	hovered : Str,
	width : U32,
	pane : U32,
	said : Str,
}

Msg : [
	Open,
	Opened(List(Files.File), U64),
	Close,
	Current(Str),
	After(Str),
	Go(Str),
	Query(Str),
	Paged(Try(Reader.Answer, Str)),
	Spanned(Try(Reader.Answer, Str)),
	Momented(U64, Try(Reader.Answer, Str)),
	Detailed(Try(Reader.Answer, Str)),
	Window(Input.Window),
	Order(Str),
	Look(Tables.About),
	Choose(Tables.About, I64),
	Step([Up, Down]),
	Back,
	Closer,
	Whole,
	Wide(U32),
	Hover(Str),
	Pane(U32),
	Copy,
	Said(Str),
	Changed(Files.File),
	Refresh,
]

no_page : Page
no_page = { tables: [], problem: "", waits: Bool.False, version: 0 }

start : Model
start = {
	captures: [],
	current: 0,
	after: 0,
	place: Overview,
	query: "ticks",
	page: no_page,
	detail: no_page,
	about: Nothing,
	back: [],
	span: Timeline.empty,
	zoom: Whole,
	moments: { rows: [], columns: [], start: 0, waits: Bool.False },
	order: "time",
	chosen: Nothing,
	hovered: "",
	width: 0,
	pane: 520,
	said: "",
}

subscriptions : Model -> Tea.Sub(Msg)
subscriptions = |model| match model.captures.get(model.current) {
	Ok(capture) => Tea.subs([
		Tea.sub(
			"changes",
			Files.changes(capture.file),
			|change| match change {
				Ok(Changed(file)) => Changed(file)
				Ok(Gone) => Said("The capture has moved or gone")
				Err(_) => Said("The capture can't be watched for changes")
			},
		),
		# What a recorder adds is beside the file at first, and says nothing.
		if (is_live(capture)) Tea.sub("live", Clock.interval(1_000), |_| Refresh) else Tea.no_sub(),
	])
	Err(_) => Tea.no_sub()
}

is_live : Capture -> Bool
is_live = |{ verdict, .. }| match verdict {
	Read({ recording, .. }) => recording == "unfinished"
	Unread => Bool.False
}

update : Model, Msg -> (Model, Tea.Cmd(Msg))
update = |model, msg| match msg {
	Open => (
		model,
		Tea.latest(
			"open",
			Files.pick_files({ selection: MultipleFiles, filters: ["db"] }),
			|answer| match answer {
				Ok(PickedFiles({ files, refused, .. })) => Opened(files, refused)
				Ok(Canceled) => Said("")
				Err(problem) => Said("No dialog: ${Str.inspect(problem)}")
			},
		),
	)
	Opened(files, refused) => {
		said = if (refused > 0) "${refused.to_str()} files could not be opened" else ""
		if files.is_empty() {
			return ({ ..model, said }, Tea.none())
		}
		captures = model.captures.concat(files.map(|file| { file, verdict: Unread }))
		current = model.captures.len()
		# The first of several is the one before. Another one joins the current.
		(before, after) = if (files.len() > 1) (current, current + 1) else (current, model.current)
		load({ ..fresh(model), captures, current: before, after, said })
	}
	Close => {
		captures = model.captures.drop_at(model.current)
		next = { ..fresh(model), captures, current: 0, after: if (captures.len() > 1) 1 else 0 }
		if (captures.is_empty()) ({ ..next, page: no_page }, Tea.batch([Tea.cancel("page"), Tea.cancel("moments"), Tea.cancel("detail")])) else load(next)
	}
	Current(word) => load({ ..fresh(model), current: U64.from_str(word) ?? 0 })
	After(word) => load({ ..model, after: U64.from_str(word) ?? 0 })
	Go(word) => {
		place = place_of(word)
		load({ ..model, place, page: emptied(model.page), back: [] })
	}
	Query(query) => load({ ..model, query, page: emptied(model.page) })
	Paged(answer) => match answer {
		Ok(read) => ({ ..learned(model, read), page: page_of(model, read) }, Tea.none())
		Err(problem) => (failed(model, problem), Tea.none())
	}
	Spanned(answer) => match answer {
		Ok(read) => ({ ..learned(model, read), span: Timeline.read(tables_of(read)), page: { ..model.page, waits: Bool.False, problem: "", version: model.page.version + 1 } }, Tea.none())
		Err(problem) => (failed(model, problem), Tea.none())
	}
	Momented(at, answer) => match answer {
		Ok(read) => match tables_of(read) {
			[{ rows, columns, .. }, ..] => ({ ..model, moments: { rows, columns, start: at, waits: Bool.False } }, Tea.none())
			[] => (model, Tea.none())
		}
		Err(_) => ({ ..model, moments: { ..model.moments, waits: Bool.False } }, Tea.none())
	}
	Detailed(answer) => match answer {
		Ok(read) => ({ ..model, detail: { tables: tables_of(read), problem: "", waits: Bool.False, version: model.detail.version + 1 } }, Tea.none())
		Err(problem) => ({ ..model, detail: { ..model.detail, problem: if (model.detail.tables.is_empty()) problem else "", waits: Bool.False } }, Tea.none())
	}
	Window(window) => (model, ask_moments(model, window))
	Order(order) => {
		next = { ..model, order, moments: { ..model.moments, start: 0, rows: [] } }
		(next, ask_moments(next, first_window))
	}
	Look(about) => {
		next = { ..model, place: Timeline, about: One(about), back: model.back.append({ place: model.place, about: model.about }), detail: emptied(model.detail) }
		if model.place == Timeline {
			(waiting_detail(next), ask_detail(next))
		} else {
			load({ ..next, page: emptied(model.page) })
		}
	}
	Choose(about, moment) => {
		next = { ..model, about: One(about), chosen: At(moment), back: [], detail: emptied(model.detail) }
		(waiting_detail(next), ask_detail(next))
	}
	Step(way) => match stepped(model, way) {
		Ok({ about, moment }) if model.place == Timeline => update(model, Choose(about, moment))
		_ => (model, Tea.none())
	}
	Back => match model.back {
		[.. as before, { place, about }] => {
			next = { ..model, place, about, back: before, detail: emptied(model.detail) }
			if place == model.place {
				(waiting_detail(next), ask_detail(next))
			} else {
				load({ ..next, page: emptied(model.page) })
			}
		}
		[] => (model, Tea.none())
	}
	Closer => {
		moment = match model.chosen {
			At(chosen) => chosen
			Nothing => (model.span.from + model.span.to) // 2
		}
		load(rewound({ ..model, zoom: Part(Timeline.closer(model.span, moment)) }))
	}
	Whole => load(rewound({ ..model, zoom: Whole }))
	Wide(width) => ({ ..model, width }, Tea.none())
	Hover(hovered) => ({ ..model, hovered }, Tea.none())
	Pane(pane) => ({ ..model, pane }, Tea.none())
	Copy => {
		page = if (model.place == Timeline) model.detail else model.page
		if page.tables.is_empty() {
			(model, Tea.none())
		} else {
			(model, Tea.latest("copy", Clipboard.copy_text(Tables.copy(page.tables)), |answer| Said(if (answer.is_ok()) "Copied" else "Nothing was copied")))
		}
	}
	Said(said) => ({ ..model, said }, Tea.none())
	Changed(file) => load({ ..model, captures: model.captures.map_with_index(|capture, at| if (at == model.current) { ..capture, file } else capture) })
	Refresh => if (model.page.waits or model.moments.waits or model.detail.waits) (model, Tea.none()) else load(model)
}

## Another capture has other moments.
fresh : Model -> Model
fresh = |model| rewound({ ..model, zoom: Whole, about: Nothing, chosen: Nothing, back: [], page: emptied(model.page), detail: emptied(model.detail), span: Timeline.empty, said: "" })

rewound : Model -> Model
rewound = |model| { ..model, moments: { ..model.moments, start: 0, rows: [] }, hovered: "" }

emptied : Page -> Page
emptied = |page| { ..no_page, version: page.version + 1 }

waiting_detail : Model -> Model
waiting_detail = |model| { ..model, detail: { ..model.detail, waits: model.about != Nothing } }

## A capture that is being written can fail once, and what was read stays.
failed : Model, Str -> Model
failed = |model, problem| {
	is_empty = model.page.tables.is_empty() and model.span == Timeline.empty
	{ ..model, page: { ..model.page, waits: Bool.False, problem: if (is_empty) problem else "" } }
}

learned : Model, Reader.Answer -> Model
learned = |model, { verdicts, .. }| {
	asked = asked_captures(model)
	captures = model.captures.map_with_index(
		|capture, at| match List.map2(asked, verdicts, |place, verdict| (place, verdict)).find_first(|(place, _)| place == at) {
			Ok((_, verdict)) => { ..capture, verdict: Read(verdict) }
			Err(_) => capture
		},
	)
	{ ..model, captures }
}

## The places of the captures that the page is about.
asked_captures : Model -> List(U64)
asked_captures = |{ place, current, after, captures, .. }| match place {
	Compare => [current, after]
	Growth => captures.map_with_index(|_, at| at)
	_ => [current]
}

## Ask for all that the place shows.
load : Model -> (Model, Tea.Cmd(Msg))
load = |model| {
	asks = match model.place {
		Overview => [plain("overview")]
		Timeline => [{ name: "timeline", given: bounds(model) }]
		Queries => [plain(model.query)]
		Compare => Compare.asks.map(|(name, _)| plain(name))
		Growth => [plain("growth")]
	}
	files = asked_captures(model).keep_oks(|at| model.captures.get(at)).map(|{ file, .. }| file)
	short = files.is_empty() or (model.place == Compare and model.captures.len() < 2)
	if short {
		return ({ ..model, page: emptied(model.page) }, Tea.cancel("page"))
	}
	page = Tea.latest("page", Reader.job.ask({ files, asks }), |answer| if (model.place == Timeline) Spanned(flat(answer)) else Paged(flat(answer)))
	next = { ..model, page: { ..model.page, waits: Bool.True } }
	if model.place == Timeline {
		held = { start: model.moments.start, count: model.moments.rows.len().max(first_window.count) }
		(waiting_detail({ ..next, moments: { ..model.moments, waits: Bool.True } }), Tea.batch([page, ask_moments(model, held), ask_detail(model)]))
	} else {
		(next, page)
	}
}

plain : Str -> Reader.Ask
plain = |name| { name, given: [] }

bounds : Model -> List(Str)
bounds = |{ zoom, .. }| match zoom {
	Whole => ["", ""]
	Part({ from, to }) => [from.to_str(), to.to_str()]
}

first_window : Input.Window
first_window = { start: 0, count: 60 }

ask_moments : Model, Input.Window -> Tea.Cmd(Msg)
ask_moments = |model, { start: at, count }| read_one(model, "moments", bounds(model).concat([model.order, count.to_str(), at.to_str()]), |answer| Momented(at, answer))

ask_detail : Model -> Tea.Cmd(Msg)
ask_detail = |model| match model.about {
	One({ what, id }) => read_one(model, what, [id], |answer| Detailed(answer))
	Nothing => Tea.cancel("detail")
}

## Ask one query of the current capture. The next one of its kind cancels it.
read_one : Model, Str, List(Str), (Try(Reader.Answer, Str) -> Msg) -> Tea.Cmd(Msg)
read_one = |model, name, given, to_msg| match model.captures.get(model.current) {
	Ok({ file, .. }) => Tea.latest(if (Pack.needs_id(name)) "detail" else name, Reader.job.ask({ files: [file], asks: [{ name, given }] }), |answer| to_msg(flat(answer)))
	Err(_) => Tea.none()
}

flat = |answer| match answer {
	Ok(inner) => inner
	Err(problem) => Err("The capture can't be read: ${Str.inspect(problem)}")
}

tables_of : Reader.Answer -> List(Pack.Table)
tables_of = |{ answers, .. }| answers.first().map_ok(List.join) ?? []

page_of : Model, Reader.Answer -> Page
page_of = |model, read| {
	done = |tables| { tables, problem: "", waits: Bool.False, version: model.page.version + 1 }
	match model.place {
		Compare => match read.answers {
			[before, after] => {
				sides = |answers| List.map2(Compare.asks, answers, |(_, at), tables| tables.get(at)).keep_oks(|table| table)
				done(Compare.tables(sides(before), sides(after)))
			}
			_ => done([])
		}
		Growth => {
			rows = read.answers.map(|asked| asked.join().map(|table| table.rows).join())
			kin = |row| row.take_first(2)
			mine = rows.get(model.current).map_ok(|own| own.first().map_ok(kin) ?? []) ?? []
			match Growth.read(rows.keep_if(|own| own.first().map_ok(kin) == Ok(mine))) {
				Ok({ tables, .. }) => done(tables)
				Err(problem) => { ..done([]), problem }
			}
		}
		_ => done(tables_of(read))
	}
}

## The moment beside the one that the detail is about.
stepped : Model, [Up, Down] -> Try({ about : Tables.About, moment : I64 }, [NoneThere])
stepped = |{ moments, about, .. }, way| {
	name = match about {
		One({ what, id }) => "${what} ${id}"
		Nothing => ""
	}
	at = match (moments.rows.find_first_index(|row| row.first() == Ok(name)), way) {
		(Ok(here), Down) => here + 1
		(Ok(0), Up) => return Err(NoneThere)
		(Ok(here), Up) => here - 1
		(Err(_), _) => 0
	}
	row = moments.rows.get(at) ? |_| NoneThere
	moment_of(row).map_err(|_| NoneThere)
}

moment_of : List(Str) -> Try({ about : Tables.About, moment : I64 }, [Other])
moment_of = |row| match row {
	[name, at_ms, ..] => {
		{ before, after } = name.split_first(" ") ? |_| Other
		at = F64.from_str(at_ms) ? |_| Other
		Ok({ about: { what: before, id: after }, moment: (at * 1_000_000.0).to_i64_wrap() })
	}
	_ => Err(Other)
}

# -------------------------------------------------------------------- view

places : List((Str, Str, Place))
places = [
	("overview", "Overview", Overview),
	("timeline", "Timeline", Timeline),
	("queries", "Queries", Queries),
	("compare", "Compare", Compare),
	("growth", "Growth", Growth),
]

place_of : Str -> Place
place_of = |word| match places.find_first(|(name, _, _)| name == word) {
	Ok((_, _, place)) => place
	Err(_) => Overview
}

word_of : Place -> Str
word_of = |place| match places.find_first(|(_, _, known)| known == place) {
	Ok((name, _, _)) => name
	Err(_) => "overview"
}

view : Model -> Tea.View(Msg)
view = |model| {
	body = if model.captures.is_empty() {
		middle("Open a capture to begin", "Record one with gui observe record. Open two to compare them, or three sizes of a specification for its growth.")
	} else {
		match model.place {
			Overview => tables_page(model.page, "Overview")
			Timeline => timeline(model)
			Queries => Ui.column(
				{ key: Key("queries"), style: { grow: Bool.True, gap: 10 } },
				[
					Ui.select(model.query, { label: "Query", on_change: |query| Query(query), options: asked_plainly, style: { width: Px(560) } }),
					tables_page(model.page, "Answers"),
				],
			)
			Compare => if model.captures.len() < 2 {
				middle("Open a second capture to compare", "The current one is before, and the other one is after.")
			} else {
				Ui.column(
					{ key: Key("compare"), style: { grow: Bool.True, gap: 10 } },
					[
						Ui.row({ style: { align: Center } }, [Ui.text("The current capture is before. After it comes", {}), picker("After", model, model.after, |word| After(word))]),
						tables_page(model.page, "Comparison"),
					],
				)
			}
			Growth => tables_page(model.page, "Growth")
		}
	}
	Ui.window(
		{ title: "Observatory", width: 1180, height: 760, style: { padding: 14, gap: 12, bg: Look.page } },
		[
			header(model),
			Ui.tabs(word_of(model.place), { label: "Views", tabs: places.map(|(value, label, _)| { value, label }), on_change: |word| Go(word) }),
			body,
			Ui.shortcut([Input.primary("o")], Open),
			Ui.shortcut([Input.primary("c")], Copy),
			Ui.shortcut([Input.plain("ArrowLeft").with_alt()], Back),
			Ui.shortcut([Input.plain("ArrowUp").with_alt()], Step(Up)),
			Ui.shortcut([Input.plain("ArrowDown").with_alt()], Step(Down)),
			Ui.shortcut([Input.plain("z").with_alt()], Closer),
			Ui.shortcut([Input.plain("w").with_alt()], Whole),
		].concat(places.map_with_index(|(word, _, _), at| Ui.shortcut([Input.plain((at + 1).to_str()).with_alt()], Go(word)))),
	)
}

## `tick` and `frame` are about one row, and the timeline asks the rest.
asked_plainly : List(Input.Choice)
asked_plainly = Pack.all.keep_if(|{ name, .. }| !["health", "summary", "moments", "timeline", "growth"].contains(name) and !Pack.needs_id(name)).map(|{ name, question, .. }| { value: name, label: "${name}: ${question}" })

header : Model -> Tea.View(Msg)
header = |model| {
	(recording, meaning) = match model.captures.get(model.current).map_ok(|{ verdict, .. }| verdict) {
		Ok(Read(verdict)) => (verdict.recording, verdict.meaning)
		_ => ("", "")
	}
	Ui.row(
		{ label: "Capture", style: { align: Center, gap: 10 } },
		[Ui.button("Open…", { on_press: Open, tooltip: "Ctrl+O", style: Look.small })]
			.concat(if (model.captures.is_empty()) [] else [picker("Current capture", model, model.current, |word| Current(word)), Ui.button("Close", { label: "Close the capture", on_press: Close, style: Look.small })])
			.concat([
				Ui.text(recording, { style: { font_weight: 600 } }),
				Ui.text(meaning, { style: { ..Look.quiet, grow: Bool.True, text_overflow: Ellipsis } }),
				Ui.text(model.said, { style: Look.quiet }),
				Ui.button("Copy tables", { on_press: Copy, enabled: !(if (model.place == Timeline) model.detail else model.page).tables.is_empty(), style: Look.small }),
			]),
	)
}

picker : Str, Model, U64, (Str -> Msg) -> Tea.View(Msg)
picker = |label, model, at, on_change|
	Ui.select(at.to_str(), { label, on_change, options: model.captures.map_with_index(|{ file, .. }, place| { value: place.to_str(), label: "${(place + 1).to_str()}. ${file.name()}" }), style: { width: Px(260) } })

tables_page : Page, Str -> Tea.View(Msg)
tables_page = |{ tables, problem, waits, version }, label|
	if !problem.is_empty() {
		middle(problem, "")
	} else if tables.is_empty() {
		middle(if (waits) "Reading…" else "", "")
	} else {
		Ui.column({ key: Key(label), style: { grow: Bool.True, gap: 0, border_width: 1, border_color: Look.line, radius: 6 } }, [Tea.lazy("${label} ${version.to_str()}", || Tables.view({ label, tables, open: |about| Look(about) }))])
	}

middle : Str, Str -> Tea.View(Msg)
middle = |said, more| Ui.column({ key: Key("middle"), style: { grow: Bool.True, align: Center, justify: Center } }, [Ui.text(said, { style: { font_size: 15 } }), Ui.text(more, { style: Look.quiet })])

timeline : Model -> Tea.View(Msg)
timeline = |model| {
	if !model.page.problem.is_empty() {
		return middle(model.page.problem, "")
	}
	bar_at = |x, y| Timeline.at(model.span, { x, y, width: model.width })
	words = if (model.hovered.is_empty()) "Each bar is the longest work of a stretch of time. Press one to look into it." else model.hovered
	Ui.column(
		{ key: Key("timeline"), style: { grow: Bool.True, gap: 8 } },
		[
			Ui.stack(
				{ style: { width: Fill, height: Px(Timeline.height) } },
				[
					Tea.lazy(
						"bars ${model.page.version.to_str()} ${model.width.to_str()}",
						|| Ui.canvas(Timeline.shapes(model.span, model.width), { label: "Work over time", style: { width: Fill, height: Px(Timeline.height) } }),
					),
					# Over the bars lies what follows the pointer and the choice.
					Ui.canvas(
						Timeline.mark(model.span, { width: model.width, chosen: model.chosen }),
						{
							label: "The chosen moment",
							on_size: Handled(|{ width, .. }| Wide(width)),
							on_hover: Handled(
								|hover| Hover(
									match hover {
										Over({ x, y, .. }) => match bar_at(x, y) {
											Bar(bar) => Timeline.words(bar)
											Nothing => ""
										}
										Left => ""
									},
								),
							),
							on_pointer: Handled(
								|{ phase, x, y, .. }| match (phase, bar_at(x, y)) {
									(Down, Bar(bar)) => Choose({ what: bar.what, id: bar.id }, Timeline.middle(model.span, bar.stretch))
									_ => Hover("")
								},
							),
							style: { width: Fill, height: Px(Timeline.height) },
						},
					),
				],
			),
			Ui.row(
				{ style: { align: Center } },
				[
					Ui.text(words, { style: { ..Look.quiet, grow: Bool.True } }),
					Ui.button("Closer", { on_press: Closer, tooltip: "Alt+Z: a quarter of this time, around the chosen moment", style: Look.small }),
					Ui.button("Whole run", { on_press: Whole, enabled: model.zoom != Whole, tooltip: "Alt+W", style: Look.small }),
				],
			),
			Ui.split({ label: "Moments and detail", size: model.pane, min: 300, max: 900, on_resize: |{ size, .. }| Pane(size), style: { grow: Bool.True } }, moments(model), detail(model)),
		],
	)
}

moments : Model -> Tea.View(Msg)
moments = |model| {
	{ start: at, rows, .. } = model.moments
	# The rows can come before the answer that says how many there are.
	count = (model.span.frames + model.span.ticks).max(at + rows.len())
	name = match model.about {
		One({ what, id }) => "${what} ${id}"
		Nothing => ""
	}
	chosen = rows.find_first_index(|row| row.first() == Ok(name))
	Ui.column(
		{ style: { grow: Bool.True, gap: 6, padding_right: Px(8) } },
		[
			Ui.row(
				{ style: { align: Center } },
				[
					Ui.text("${model.span.frames.to_str()} frames and ${model.span.ticks.to_str()} ticks", { style: { grow: Bool.True } }),
					Ui.select(model.order, { label: "Order", options: [{ value: "time", label: "In order of time" }, { value: "longest", label: "Longest first" }], on_change: |order| Order(order), style: { width: Px(170) } }),
				],
			),
			Ui.row({ style: { ..moment_style, border_bottom: Px(1), border_color: Look.line } }, moment_cells(["moment", "at_ms", "ms", "caused_by"], Look.faint)),
			Ui.list(
				{
					label: "Moments",
					page: Page({ start: at, count }),
					on_window: Handled(|window| Window(window)),
					row_height: 24,
					reveal: match chosen {
						Ok(index) => Row(at + index)
						Err(_) => Nowhere
					},
					style: { grow: Bool.True, gap: 0 },
				},
				rows.map(|row| moment(row, row.first() == Ok(name))),
			),
		],
	)
}

moment : List(Str), Bool -> Tea.View(Msg)
moment = |row, is_chosen| {
	name = row.first() ?? ""
	Tea.keyed(
		name,
		Tea.lazy(
			"${Str.join_with(row, " ")}${if (is_chosen) " chosen" else ""}",
			|| Ui.content_button(
				{
					label: name,
					on_press: match moment_of(row) {
						Ok({ about, moment: at }) => Choose(about, at)
						Err(_) => Hover("")
					},
					style: { ..moment_style, border_top: Px(0), border_right: Px(0), border_bottom: Px(0), border_left: Px(0), bg: if (is_chosen) Look.chosen else Look.page, hover_bg: if (is_chosen) Look.chosen else Look.hover },
				},
				moment_cells(row, Default),
			),
		),
	)
}

moment_cells = |cells, fg| List.map2(
	cells,
	[(96, Start), (84, End), (76, End), (0, Start)],
	|text, (width, text_align)| Ui.text(text, { style: { ..Look.cell, fg, text_align, width: if (width == 0) Fill else Px(width), grow: width == 0 } }),
)

moment_style : Style.Style
moment_style = { height: Px(24), align: Center, justify: Start, gap: 12, padding: 0, padding_left: Px(8), padding_right: Px(8) }

detail : Model -> Tea.View(Msg)
detail = |model| match model.about {
	Nothing => middle("Choose a moment", "Alt+Down goes to the next one.")
	One({ what, id }) => Ui.column(
		{ style: { grow: Bool.True, gap: 6, padding_left: Px(8) } },
		[
			Ui.row(
				{ style: { align: Center } },
				[
					Ui.button("Back", { on_press: Back, enabled: !model.back.is_empty(), tooltip: "Alt+Left", style: Look.small }),
					Ui.text("${what} ${id}", { style: { font_weight: 600, font_size: 15 } }),
				],
			),
			tables_page(model.detail, "Detail"),
		],
	)
}
