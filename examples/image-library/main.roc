app [grants, main] { pf: platform "../../platform/main.roc" }

import pf.App
import pf.Effect
import pf.Files
import pf.Format
import pf.Grants
import pf.Input
import pf.Signals exposing [Signal]
import pf.SignalsUi as Ui
import pf.Worker
import Look
import Pictures

## Shows the pictures of the folder that a person chose. Each picture in sight
## asks for its own bytes, and stops asking when it goes out of sight.
grants : Grants.Config
grants = Grants.use([Grants.files, Grants.workers])

main : App.Program(_)
main = Signals.program_store({}, start, |boot| view(boot.region)).with_workers([Pictures.list.registration(), Pictures.load.registration()])

Window := [Window]

store = Signals.store(
	Window.Window,
	{
		folder: Signals.cell(NoFolder),

		## Counts the changes that were seen in the folder.
		change: Signals.cell(0),
		listing: Signals.cell(Reading),
		notice: Signals.cell(""),
		query: Signals.cell(""),
		tile: Signals.cell(180),
		width: Signals.cell(1000),
		window: Signals.cell({ start: 0, count: 16 }),

		## The picture that the arrows are at.
		at: Signals.cell(""),
		is_open: Signals.cell(Bool.False),
		reveal: Signals.cell(Nowhere),
		fit: Signals.cell("contain"),
		gray: Signals.cell(Bool.False),
		asks: Signals.outbox_cell({}),
		commands: Signals.outbox_cell({}),
	}.Signals.Cells,
)

Listing : [Reading, Known({ pictures : List(Pictures.Entry), others : U64 }), Broken(Str)]

cells : {
	folder : Signals.Cell(_, [NoFolder, Open(Files.Folder)]),
	change : Signals.Cell(_, U64),
	listing : Signals.Cell(_, Listing),
	notice : Signals.Cell(_, Str),
	query : Signals.Cell(_, Str),
	tile : Signals.Cell(_, F64),
	width : Signals.Cell(_, U32),
	window : Signals.Cell(_, Input.Window),
	at : Signals.Cell(_, Str),
	is_open : Signals.Cell(_, Bool),
	reveal : Signals.Cell(_, [Nowhere, Row(U64)]),
	fit : Signals.Cell(_, Str),
	gray : Signals.Cell(_, Bool),
	asks : Signals.OutboxCell(_, {}),
	commands : Signals.OutboxCell(_, Effect.Command),
}
cells = store.cells()

start = |_boot|
	store.sending([
		cells.commands.sent_by(Signals.on_post(|command| [Signals.command(command)], Signals.ignore({}))),
		cells.asks.sent_by(
			Signals.on_post(
				|_| [Files.pick_folder()],
				Signals.react(
					|_, answer| match answer {
						Ok(PickedFolder(folder)) => [
							cells.folder.set(Open(folder)),
							cells.listing.set(Reading),
							cells.notice.set(""),
							cells.query.set(""),
							cells.at.set(""),
							cells.is_open.set(Bool.False),
							cells.reveal.set(Row(0)),
						]
						Ok(Canceled) => []
						Err(NotPermitted) => [cells.notice.set("The system does not let this application read that folder.")]
						Err(_) => [cells.notice.set("The folder could not be opened. Try it again.")]
					},
				),
			),
		),
	])

say = |text| Signals.const(text)

only = |is_shown, kid| Signals.each(is_shown.map(|yes| Signals.Rows.by_position(if (yes) [{}] else [])), |_| kid)

shown = || { listing: cells.listing.signal(), query: cells.query.signal() }.Signal.map(
	|{ listing, query }| match listing {
		Known({ pictures, .. }) => {
			wanted = query.trim().with_ascii_lowercased()
			if (wanted.is_empty()) pictures else pictures.keep_if(|picture| picture.name.with_ascii_lowercased().contains(wanted))
		}
		_ => []
	},
)

gap : U64
gap = 10

## How many pictures stand side by side.
across : U32, F64 -> U64
across = |width, tile| ((width.max(100) - 24).to_u64() // (tile.to_u64_wrap() + gap)).max(1)

columns = || { width: cells.width.signal(), tile: cells.tile.signal() }.Signal.map(|{ width, tile }| across(width, tile))

view : Format.Region -> Signals.Elem(Signals.StoreRoot(_))
view = |region|
	Ui.window(
		{ title: cells.folder.signal().map(folder_name), width: 1000, height: 700, style: { gap: 0 } },
		[
			Signals.watch_latest(
				{ folder: cells.folder.signal(), change: cells.change.signal() }.Signal,
				|{ folder, .. }| match folder {
					Open(open) => [Pictures.list.ask(open)]
					NoFolder => []
				},
				Signals.react(
					|_, answer| match answer {
						Ok(found) => [cells.listing.set(Known(found))]
						Err(Failed(words)) => [cells.listing.set(Broken(words))]
						Err(_) => [cells.listing.set(Broken("Reading the folder ended early. Try it again."))]
					},
				),
			),
			Signals.watch_latest(
				cells.folder.signal(),
				|folder| match folder {
					Open(open) => [Files.folder_changes(open)]
					NoFolder => []
				},
				Signals.react(
					|_, answer| match answer {
						Ok(Changed) => [cells.change.update(|n| n + 1)]
						Ok(Gone) => [cells.listing.set(Broken("The folder is not there any more."))]
						Err(_) => [cells.notice.set("Changes in this folder can't be followed. “Read again” shows them.")]
					},
				),
			),
			only(cells.folder.signal().map(|folder| folder == NoFolder), welcome()),
			only(
				cells.folder.signal().map(|folder| folder != NoFolder),
				Ui.column(
					{ style: { gap: 0, grow: Bool.True } },
					[
						toolbar(),
						only({ is_open: cells.is_open.signal(), query: cells.query.signal() }.Signal.map(|now| !now.is_open), library(region)),
						only(cells.is_open.signal(), Ui.column({ style: { gap: 0, grow: Bool.True } }, [viewer(region)])),
					],
				),
			),
			Ui.shortcut([Input.primary("f")], Signals.does([cells.is_open.set(Bool.False), cells.commands.post(Focus("filter")), cells.commands.post(SelectText("filter"))])),
			Ui.shortcut([Input.plain("ArrowRight")], step(|at, _| at + 1)),
			Ui.shortcut([Input.plain("ArrowLeft")], step(|at, _| if (at == 0) 0 else at - 1)),
			Ui.shortcut([Input.plain("ArrowDown")], step(|at, wide| at + wide)),
			Ui.shortcut([Input.plain("ArrowUp")], step(|at, wide| if (at < wide) at else at - wide)),
			Ui.shortcut([Input.plain("Escape")], close()),
			Ui.shortcut([Input.primary("o")], choose()),
		],
	)

folder_name = |folder| match folder {
	Open(open) => open.name()
	NoFolder => "Image Library"
}

choose = || Signals.does([cells.asks.post({})])

## Back to all pictures, at the one that was shown.
close = || Signals.handle_by(cells.at.signal(), |at, _| [cells.is_open.set(Bool.False), cells.commands.post(Focus(tile_ref(at)))])

tile_ref : Str -> Str
tile_ref = |name| "tile ${name}"

step = |move| Signals.handle_by(
	{ all: shown(), at: cells.at.signal(), wide: columns(), is_open: cells.is_open.signal() }.Signal,
	|{ all, at, wide, is_open }, _| {
		next = match all.find_first_index(|picture| picture.name == at) {
			Ok(index) => move(index, wide)
			Err(_) => 0
		}
		last = if (all.is_empty()) 0 else all.len() - 1
		index = next.min(last)
		match all.get(index) {
			Ok({ name, .. }) => [cells.at.set(name), cells.reveal.set(Row(index // wide))].concat(if (is_open) [] else [cells.commands.post(Focus(tile_ref(name)))])
			Err(_) => []
		}
	},
)

welcome = ||
	Ui.column(
		{ style: { grow: Bool.True, align: Center, justify: Center, gap: 14, padding: 24 } },
		[
			Ui.text(say("Look at the pictures of a folder"), { style: Look.title }),
			Ui.text(say("Image Library reads the pictures in the folder that you choose. It never changes a file."), { style: { fg: Look.quiet, max_width: Px(420), text_align: Center } }),
			Ui.button(say("Choose a folder…"), { on_press: choose() }),
			Ui.text(cells.notice.signal(), { style: { fg: Look.bad } }),
		],
	)

toolbar = ||
	Ui.row(
		{ label: say("Toolbar"), style: { padding: 10, align: Center, bg: Look.side, border_bottom: Px(1), border_color: Look.line } },
		[
			Ui.text(cells.folder.signal().map(folder_name), { style: Look.heading }),
			Ui.text(
				{ all: shown(), listing: cells.listing.signal() }.Signal.map(
					|{ all, listing }| match listing {
						Reading => "Reading…"
						Broken(_) => ""
						Known({ others, .. }) => {
							count = if (all.len() == 1) "1 picture" else "${all.len().to_str()} pictures"
							if (others == 0) count else "${count}, ${others.to_str()} other"
						}
					},
				),
				{ style: Look.note },
			),
			Ui.text(cells.notice.signal(), { style: { fg: Look.bad } }),
			Ui.spacer(),
			Ui.text_field(cells.query.signal(), { label: say("Filter"), placeholder: say("Filter by name"), on_input: Signals.handle(|text| [cells.query.set(text), cells.is_open.set(Bool.False), cells.reveal.set(Row(0))]), ref: say("filter"), style: { width: Px(200) } }),
			Ui.slider(cells.tile.signal(), { label: say("Size of the pictures"), min: 100, max: 320, step: 20, on_change: Signals.handle(|size| [cells.tile.set(size)]), style: { width: Px(110) } }),
			Ui.button(say("Read again"), { on_press: Signals.does([cells.change.update(|n| n + 1), cells.notice.set("")]) }),
			Ui.button(say("Choose…"), { on_press: choose(), label: say("Choose a folder…") }),
		],
	)

library = |region|
	Ui.column(
		{ style: { gap: 0, grow: Bool.True }, on_size: Handled(Signals.handle(|size| [cells.width.set(size.width)])) },
		[
			Signals.each(
				{ all: shown(), listing: cells.listing.signal(), query: cells.query.signal() }.Signal.map(
					|{ all, listing, query }| {
						words = match listing {
							Broken(why) => why
							Known({ pictures: [], .. }) => "There are no pictures in this folder."
							Known(_) => if (all.is_empty()) "No picture is called “${query.trim()}”." else ""
							Reading => ""
						}
						Signals.Rows.by_position(if (words.is_empty()) [] else [words])
					},
				),
				|words| Ui.text(words.item(), { style: { fg: Look.quiet, padding: 20 } }),
			),
			Ui.list(
				{
					label: say("Pictures"),
					page: { all: shown(), wide: columns(), window: cells.window.signal() }.Signal.map(
						|{ all, wide, window }| {
							count = (all.len() + wide - 1) // wide
							Page({ start: window.start.min(count), count })
						},
					),
					on_window: Handled(Signals.handle(|window| [cells.window.set(window)])),
					row_height: 220,
					reveal: cells.reveal.signal(),
					style: { grow: Bool.True, gap: 10, padding: 12 },
				},
				[
					Signals.each(
						{ all: shown(), wide: columns(), window: cells.window.signal() }.Signal.map(
							|{ all, wide, window }| Signals.Rows.distinct(
								all.sublist({ start: window.start * wide, len: window.count * wide }).chunks_of(wide).map_with_index(|pictures, index| { index: window.start + index, pictures }),
								|row| row.index.to_str(),
							),
						),
						|row| Ui.row(
							{ style: { gap: 10 } },
							[
								with_pictures(
									row.item().map(|{ pictures, .. }| pictures.map(|picture| picture.name)),
									Pictures.most_small,
									|remote| Signals.each(
										{ row: row.item().lift(), remote }.Signal.map(
											|now| Signals.Rows.distinct(
												now.row.pictures.map_with_index(|{ name, bytes }, index| { name, bytes, found: found(now.remote, index) }),
												|picture| picture.name,
											),
										),
										|picture| tile(region, picture.item()),
									),
								),
							],
						),
					),
				],
			),
		],
	)

## The pictures of these names, as long as what `body` shows is there.
with_pictures = |names, limit, body| Worker.resource_when(
	Pictures.load,
	{ folder: cells.folder.signal(), change: cells.change.signal(), names }.Signal.map(
		|{ folder, change, names: wanted }| match folder {
			Open(open) => Run({ folder: open, names: wanted, limit, change })
			NoFolder => Skip
		},
	),
	body,
)

Found : Try(Pictures.Picture, Str)

found : _, U64 -> Found
found = |remote, index| match (remote.answered(), Worker.status(remote)) {
	(Ok(pictures), _) => pictures.get(index) ?? Err("Reading…")
	(_, Working) | (_, Unasked) => Err("Reading…")
	_ => Err("Reading ended early.")
}

images : Found -> List(_)
images = |now| match now {
	Ok({ image, .. }) => [image]
	Err(_) => []
}

problem = |shown_now| Signals.each(
	shown_now.map(
		|now| match now {
			Ok(_) => Signals.Rows.by_position([])
			Err(words) => Signals.Rows.by_position([words])
		},
	),
	|words| Ui.text(words.item(), { style: { ..Look.note, text_align: Center, padding: 6, width: Fill } }),
)

tile = |region, entry| {
	is_at = { entry, at: cells.at.signal() }.Signal.map(|now| now.entry.name == now.at)
	Ui.content_button(
		{
			label: entry.map(|{ name, .. }| name),
			tooltip: entry.map(|{ name, bytes, .. }| "${name}, ${Format.bytes(bytes, region)}"),
			on_press: Signals.handle_by(entry, |{ name, .. }, _| [cells.at.set(name), cells.is_open.set(Bool.True)]),
			ref: entry.map(|{ name, .. }| tile_ref(name)),
			restyle: Follows(
				{ is_at, size: cells.tile.signal() }.Signal.map(
					|{ is_at: chosen, size }| {
						face = if (chosen) Look.chosen else Look.page
						{ ..Look.pick(chosen), width: Px(size.to_u32_wrap()), padding: 8, padding_left: Px(8), bg: face, border_color: face }
					},
				),
			),
		},
		[
			Ui.column(
				{ style: { gap: 6, width: Fill } },
				[
					Ui.column(
						{ restyle: Follows(cells.tile.signal().map(|size| { width: Fill, height: Px((size * 0.75).to_u32_wrap()), align: Center, justify: Center, radius: 4, bg: Look.side })) },
						[
							Signals.each(
								entry.map(|now| Signals.Rows.by_position(images(now.found))),
								|image| Ui.image(image.item(), { label: say(""), style: { width: Fill, height: Fill } }),
							),
							problem(entry.map(|now| now.found)),
						],
					),
					Ui.text(entry.map(|{ name, .. }| name), { style: { font_size: 13, text_overflow: Ellipsis, width: Fill, text_align: Center } }),
				],
			),
		],
	)
}

viewer = |region| {
	entry = || { all: shown(), at: cells.at.signal() }.Signal.map(|{ all, at }| all.find_first(|picture| picture.name == at) ?? { name: at, bytes: 0 })
	with_pictures(
		cells.at.signal().map(|at| [at]),
		Pictures.most,
		|remote| Ui.column(
			{ label: say("Picture"), style: { gap: 0, grow: Bool.True } },
			[
				Ui.row(
					{ label: say("Picture tools"), style: { padding: 10, align: Center, border_bottom: Px(1), border_color: Look.line } },
					[
						Ui.button(say("Back"), { on_press: close(), label: say("Back to all pictures"), tooltip: say("Escape") }),
						Ui.button(say("Previous"), { on_press: step(|at, _| if (at == 0) 0 else at - 1), tooltip: say("Left") }),
						Ui.button(say("Next"), { on_press: step(|at, _| at + 1), tooltip: say("Right") }),
						Ui.text(cells.at.signal(), { style: { ..Look.heading, text_overflow: Ellipsis, grow: Bool.True } }),
						Ui.text(
							{ entry: entry(), remote }.Signal.map(
								|now| match found(now.remote, 0) {
									Ok({ kind, size, .. }) => {
										pixels = match size {
											Pixels(wide, high) => ", ${wide.to_str()} by ${high.to_str()}"
											Unknown => ""
										}
										"${kind}${pixels}, ${Format.bytes(now.entry.bytes, region)}"
									}
									Err(_) => ""
								},
							),
							{ style: Look.note },
						),
						Ui.select(cells.fit.signal(), { label: say("Fit"), options: say([{ value: "contain", label: "Whole" }, { value: "cover", label: "Filled" }, { value: "none", label: "Actual size" }]), on_change: Signals.handle(|fit| [cells.fit.set(fit)]), style: { width: Px(130) } }),
						Ui.checkbox(say("Gray"), { checked: cells.gray.signal(), on_change: Signals.handle(|gray| [cells.gray.set(gray)]) }),
					],
				),
				Ui.column(
					{ style: { grow: Bool.True, align: Center, justify: Center, bg: Look.side, padding: 16, height: Px(0) } },
					[
						Signals.each(
							{ remote, fit: cells.fit.signal() }.Signal.map(
								|now| Signals.Rows.distinct(found(now.remote, 0).map_ok(|{ image, .. }| [{ image, fit: now.fit }]) ?? [], |{ fit, .. }| fit),
							),
							|row| Ui.column(
								{ style: { width: Fill, height: Fill } },
								[
									Signals.switch(
										row.item().map(|{ fit, .. }| fit),
										["contain", "cover", "none"],
										|fit| Ui.image(
											row.item().map(|{ image, .. }| image),
											{
												label: cells.at.signal(),
												fit: match fit {
													"cover" => Cover
													"none" => None
													_ => Contain
												},
												grayscale: cells.gray.signal(),
												style: { width: Fill, height: Fill },
											},
										),
									),
								],
							),
						),
						problem(remote.map(|now| found(now, 0))),
					],
				),
			],
		),
	)
}
