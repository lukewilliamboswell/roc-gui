app [grants, main] { pf: platform "../../platform/main.roc" }

import pf.App
import pf.Grants
import pf.Input
import pf.Layout
import pf.Signals exposing [Signal]
import pf.SignalsUi as Ui
import Samples

## Every element of the vocabulary, as `gallery-tea` shows it. Both produce the
## same elements.
grants : Grants.Config
grants = Grants.use([Grants.files])

main : App.Program(_)
main = Signals.program_store({}, |_boot| store, |_boot| view)

Gallery := [Gallery]

store = Signals.store(
	Gallery.Gallery,
	{
		page: Signals.cell("controls"),
		news: Signals.cell("Nothing has happened yet."),
		given: Signals.cell(Samples.nothing_given),
		bold: Signals.cell(Bool.True),
		agreed: Signals.cell(Bool.False),
		wireless: Signals.cell(Bool.True),
		volume: Signals.cell(40.F64),
		fruit: Signals.cell("banana"),
		details: Signals.cell(Bool.False),
		asking: Signals.cell(Bool.False),
		name: Signals.cell(""),
		notes: Signals.cell(Samples.notes),
		split: Signals.cell({ size: 260, collapsed: Bool.False }),
		rows: Signals.cell(Samples.first_page),
		open_tabs: Signals.cell(Samples.documents),
		open_tab: Signals.cell("one"),
		dragged: Signals.cell({ place: { x: 60, y: 20 }, grip: Free }),
		hover: Signals.cell(Left),
		inside: Signals.cell(Bool.False),
		size: Signals.cell({ width: 0, height: 0 }),
	}.Signals.Cells,
)

cells : {
	page : Signals.Cell(_, Str),
	news : Signals.Cell(_, Str),
	given : Signals.Cell(_, Str),
	bold : Signals.Cell(_, Bool),
	agreed : Signals.Cell(_, Bool),
	wireless : Signals.Cell(_, Bool),
	volume : Signals.Cell(_, F64),
	fruit : Signals.Cell(_, Str),
	details : Signals.Cell(_, Bool),
	asking : Signals.Cell(_, Bool),
	name : Signals.Cell(_, Str),
	notes : Signals.Cell(_, Str),
	split : Signals.Cell(_, Input.Resize),
	rows : Signals.Cell(_, Input.Window),
	open_tabs : Signals.Cell(_, List(Input.Tab)),
	open_tab : Signals.Cell(_, Str),
	dragged : Signals.Cell(_, { place : { x : I32, y : I32 }, grip : [Free, Held({ dx : I32, dy : I32 })] }),
	hover : Signals.Cell(_, Input.Hover),
	inside : Signals.Cell(_, Bool),
	size : Signals.Cell(_, Layout.Size),
}
cells = store.cells()

say = |text| Signals.const(text)

## A handler that keeps what the event says in a cell.
keep = |cell| Signals.handle(|now| [cell.set(now)])

news = |words| Signals.handle(|_| [cells.news.set(words)])

take = Signals.handle(|received| [cells.given.set(Samples.given_words(received))])

ask = |asking| Signals.handle(|_| [cells.asking.set(asking)])

view : Signals.Elem(Signals.StoreRoot(_))
view =
	Ui.window(
		{ title: say("Gallery"), width: 900, height: 640, style: { gap: 0 } },
		[
			Ui.tabs(cells.page.signal(), { label: say("Pages"), tabs: Signals.const(Samples.pages), on_change: keep(cells.page), style: { padding_left: Px(12), padding_top: Px(6) } }),
			Ui.scroll(
				{ label: say("Page"), style: { grow: Bool.True, padding: 20, gap: 16 } },
				[
					Signals.switch(
						cells.page.signal(),
						Samples.pages.map(|tab| tab.value),
						|page| match page {
							"text" => text_page
							"containers" => containers_page
							"drawing" => drawing_page
							_ => controls_page
						},
					),
				],
			),
			Ui.shortcut([Input.plain("F1")], news("F1 was pressed.")),
			Signals.each(cells.asking.signal().map(|asking| Signals.Rows.by_position(if (asking) [{}] else [])), |_| question),
		],
	)

question : Signals.Elem(_)
question =
	Ui.dialog(
		{ label: say("Remove the fruit?"), on_close: Handled(ask(Bool.False)), style: { gap: 16 } },
		[
			Ui.text(say("Remove the fruit?"), { style: { font_size: 17, font_weight: 600 } }),
			Ui.text(say("This only shows a dialog. Nothing is removed."), { style: Samples.quiet }),
			Ui.row(
				{ style: { justify: End } },
				[
					Ui.button(say("Cancel"), { on_press: ask(Bool.False) }),
					Ui.button(say("Remove"), { on_press: ask(Bool.False), style: Samples.danger }),
				],
			),
		],
	)

controls_page : Signals.Elem(_)
controls_page =
	Ui.column(
		{ label: say("Controls"), style: { gap: 18, align: Start } },
		[
			Ui.row(
				{ label: say("Buttons"), style: { align: Center } },
				[
					Ui.button(say("Press"), { on_press: news("The button was pressed."), tooltip: say("A plain button") }),
					Ui.button(say("Disabled"), { on_press: news("This can't happen."), enabled: Signals.const(Bool.False) }),
					Ui.button(say("Bold"), { on_press: Signals.handle(|_| [cells.bold.update(|bold| !bold)]), pressed: cells.bold.signal().map(|bold| if (bold) On else Off) }),
					Ui.button(say("Learn more"), { on_press: news("The plain button was pressed."), style: Samples.link }),
					Ui.content_button(
						{ label: say("Open the report"), on_press: news("The report was opened."), style: { gap: 2, align: Start } },
						[Ui.column({ style: { gap: 2 } }, [Ui.text(say("Report"), { style: { font_weight: 600 } }), Ui.text(say("4 pages"), { style: { ..Samples.quiet, font_size: 12 } })])],
					),
				],
			),
			Ui.row(
				{ label: say("Toggles"), style: { gap: 20, align: Center } },
				[
					Ui.checkbox(say("I agree"), { checked: cells.agreed.signal(), on_change: keep(cells.agreed) }),
					Ui.checkbox(say("Always on"), { checked: Signals.const(Bool.True), on_change: keep(cells.agreed), enabled: Signals.const(Bool.False) }),
					Ui.switch(say("Wireless"), { checked: cells.wireless.signal(), on_change: keep(cells.wireless) }),
				],
			),
			Ui.row(
				{ label: say("Loudness"), style: { gap: 12, align: Center } },
				[
					Ui.text(say("Volume"), {}),
					Ui.slider(cells.volume.signal(), { label: say("Volume"), step: 5, on_change: keep(cells.volume), style: { width: Px(240) } }),
					Ui.text(cells.volume.signal().map(|n| n.to_str()), { style: { font_face: Monospace } }),
				],
			),
			Ui.row(
				{ label: say("Choices"), style: { align: Center } },
				[
					Ui.select(cells.fruit.signal(), { label: say("Fruit"), options: Signals.const(Samples.fruits), on_change: keep(cells.fruit), style: { width: Px(140) } }),
					Ui.select(say(""), { label: say("Nothing chosen"), options: Signals.const(Samples.fruits), on_change: keep(cells.fruit), placeholder: say("Choose…"), style: { width: Px(140) } }),
					Ui.menu(
						say("Actions"),
						{},
						[
							Ui.menu_item(say("Rename"), { on_press: news("Rename was chosen.") }),
							Ui.menu_item(say("Archive"), { on_press: news("Archive was chosen."), enabled: Signals.const(Bool.False) }),
							Ui.divider({}),
							Ui.menu_item(say("Remove…"), { on_press: ask(Bool.True) }),
						],
					),
					Ui.popover(
						{ label: say("Details"), open: cells.details.signal().map(|open| if (open) Open else Closed), on_close: Handled(Signals.handle(|_| [cells.details.set(Bool.False)])) },
						Ui.button(say("Details"), { on_press: Signals.handle(|_| [cells.details.update(|open| !open)]) }),
						[Ui.text(say("A popover floats beside its anchor."), {}), Ui.checkbox(say("I agree here too"), { checked: cells.agreed.signal(), on_change: keep(cells.agreed) })],
					),
					Ui.popover(
						{ label: say("Hint"), open: Signals.const(OnHover) },
						Ui.button(say("Hint"), { on_press: news("The hint was pressed.") }),
						[Ui.text(say("This one shows on hover and on focus."), {})],
					),
				],
			),
			Ui.text(cells.news.signal(), { style: Samples.quiet }),
		],
	)

text_page : Signals.Elem(_)
text_page =
	Ui.column(
		{ label: say("Text"), style: { gap: 14 } },
		[
			Ui.row(
				{ style: { align: Center } },
				[
					Ui.text_field(cells.name.signal(), { label: say("Name"), placeholder: say("Your name"), on_input: keep(cells.name), on_submit: Handled(news("The name was sent.")), style: { width: Px(240) } }),
					Ui.text_field(say("Read only"), { label: say("Fixed"), on_input: keep(cells.name), read_only: Signals.const(Bool.True) }),
					Ui.text_field(say("Disabled"), { label: say("Off"), on_input: keep(cells.name), enabled: Signals.const(Bool.False) }),
				],
			),
			Ui.text(cells.name.signal().map(Samples.greeting), {}),
			Ui.text_area(cells.notes.signal(), { label: say("Notes"), on_input: keep(cells.notes), style: { height: Px(96) } }),
			Ui.rich_text(Signals.const(Samples.spans), { style: { max_width: Px(420) } }),
			Ui.divider({}),
			Ui.text(say("This text is too long for its box and ends with a marker."), { style: { width: Px(220), text_overflow: Ellipsis } }),
			Ui.text(say("Centered"), { style: { text_align: Center } }),
			Ui.text(say("0123456789 monospaced"), { style: { font_face: Monospace } }),
			Ui.text(say("Large and bold"), { style: { font_size: 24, font_weight: 700 } }),
		],
	)

containers_page : Signals.Elem(_)
containers_page =
	Ui.column(
		{ label: say("Containers"), style: { gap: 16 } },
		[
			Ui.split(
				{ label: say("Panes"), size: cells.split.signal().map(|split| split.size), min: 120, max: 500, collapsible: Bool.True, collapsed: cells.split.signal().map(|split| split.collapsed), on_resize: keep(cells.split), style: { height: Px(260), border_width: 1, border_color: Samples.line } },
				Ui.list(
					{ label: say("Rows"), page: cells.rows.signal().map(|rows| Page({ start: rows.start, count: Samples.count })), on_window: Handled(keep(cells.rows)), style: { gap: 0 } },
					[Signals.each(cells.rows.signal().map(|rows| Signals.Rows.distinct(Samples.indices(rows), |index| index.to_str())), |index| row(index.item()))],
				),
				Ui.scroll(
					{ label: say("Wide"), axis: Both, style: { padding: 12 } },
					Samples.lines.map(|line| Ui.text(say(line), { style: { font_face: Monospace, text_overflow: NoWrap } })),
				),
			),
			Ui.tabs(
				cells.open_tab.signal(),
				{
					label: say("Documents"),
					tabs: cells.open_tabs.signal(),
					on_change: keep(cells.open_tab),
					on_close: Handled(Signals.handle(|value| [cells.open_tabs.update(|tabs| tabs.drop_if(|tab| tab.value == value))])),
				},
			),
			Ui.row(
				{ style: { align: Center } },
				[
					Ui.stack(
						{ label: say("Inbox"), style: { align: End } },
						[Ui.column({ style: { ..Samples.card, width: Px(120), height: Px(56) } }, [Ui.text(say("Inbox"), {})]), Ui.text(say("12"), { style: Samples.badge })],
					),
					Ui.divider({}),
					Ui.text(say("The spacer pushes"), {}),
					Ui.spacer(),
					Ui.text(say("these apart"), {}),
				],
			),
			Ui.row(
				{ style: { gap: 16, align: Start } },
				[
					Ui.row(
						{ label: say("Wrapped"), style: { wrap: Bool.True, width: Px(320) } },
						Samples.words.map(|word| Ui.text(say(word), { style: { ..Samples.card, padding: 6 } })),
					),
					Ui.drop_zone(
						{ label: say("Drop zone"), folders: Take, filters: [Image], on_drop: take, style: { grow: Bool.True } },
						[Ui.text(cells.given.signal(), {})],
					),
				],
			),
			Ui.paste_files({ folders: Take, filters: [Image], on_files: take }),
		],
	)

row : Signal(ctx, U64) -> Signals.Elem(ctx)
row = |index|
	Ui.row(
		{ restyle: Follows(index.map(Samples.row_style)) },
		[Ui.text(index.map(Samples.row_name), {})],
	)

drawing_page : Signals.Elem(_)
drawing_page =
	Ui.column(
		{ label: say("Drawing"), style: { gap: 16, align: Start } },
		[
			Ui.row(
				{ style: { gap: 16 } },
				[
					Ui.image(Signals.const(Samples.picture), { label: say("Hills under a sun") }),
					Ui.image(Signals.const(Samples.picture), { label: say("The hills in gray"), grayscale: Signals.const(Bool.True), style: { height: Px(80) } }),
					Ui.image(Signals.const(Samples.picture), { label: say("The hills, cropped"), fit: Cover, style: { width: Px(80), height: Px(80) } }),
				],
			),
			Ui.canvas(
				cells.dragged.signal().map(|dragged| Samples.shapes(dragged.place)),
				{
					label: say("Chart"),
					on_pointer: Handled(
						Signals.handle(
							|press| [
								cells.dragged.update(
									|{ place, grip }| {
										(next, held) = Samples.moved(place, grip, press)
										{ place: next, grip: held }
									},
								),
							],
						),
					),
					on_hover: Handled(keep(cells.hover)),
					style: { ..Samples.card, width: Px(340), height: Px(160) },
				},
			),
			Ui.text(cells.hover.signal().map(Samples.hover_words), { style: Samples.quiet }),
			Ui.row(
				{ label: say("Pad"), on_hover: Handled(keep(cells.inside)), on_size: Handled(keep(cells.size)), style: { ..Samples.card, width: Px(240), height: Px(80) } },
				[Ui.text({ inside: cells.inside.signal(), size: cells.size.signal() }.Signal.map(|{ inside, size }| Samples.pad_words(inside, size)), {})],
			),
		],
	)
