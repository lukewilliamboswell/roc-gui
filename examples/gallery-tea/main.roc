app [grants, main] { pf: platform "../../platform/main.roc" }

import pf.Files
import pf.Grants
import pf.Input
import pf.Layout
import pf.Style
import pf.Tea
import pf.TeaUi as Ui
import Samples

## Every element of the vocabulary, as `gallery-signals` shows it. Both
## produce the same elements.
Model : {
	page : Str,
	news : Str,
	given : Str,
	bold : Bool,
	agreed : Bool,
	wireless : Bool,
	volume : F64,
	fruit : Str,
	details : Bool,
	asking : Bool,
	name : Str,
	notes : Str,
	split : Input.Resize,
	rows : Input.Window,
	open_tabs : List(Input.Tab),
	open_tab : Str,
	card : { x : I32, y : I32 },
	grip : [Free, Held({ dx : I32, dy : I32 })],
	hover : Input.Hover,
	inside : Bool,
	size : Layout.Size,
}

Msg : [
	Page(Str),
	News(Str),
	Given(Files.Received),
	Bold,
	Agreed(Bool),
	Wireless(Bool),
	Volume(F64),
	Fruit(Str),
	Details(Bool),
	Asking(Bool),
	Name(Str),
	Notes(Str),
	Split(Input.Resize),
	Rows(Input.Window),
	OpenTab(Str),
	CloseTab(Str),
	Press(Input.Press),
	Hover(Input.Hover),
	Inside(Bool),
	Sized(Layout.Size),
]

grants : Grants.Config
grants = Grants.use([Grants.files])

main : Tea.Program(Model, Msg)
main = Tea.program({ init, update, view })

init : () -> (Model, Tea.Cmd(Msg))
init = || (
	{
		page: "controls",
		news: "Nothing has happened yet.",
		given: Samples.nothing_given,
		bold: Bool.True,
		agreed: Bool.False,
		wireless: Bool.True,
		volume: 40,
		fruit: "banana",
		details: Bool.False,
		asking: Bool.False,
		name: "",
		notes: Samples.notes,
		split: { size: 260, collapsed: Bool.False },
		rows: Samples.first_page,
		open_tabs: Samples.documents,
		open_tab: "one",
		card: { x: 60, y: 20 },
		grip: Free,
		hover: Left,
		inside: Bool.False,
		size: { width: 0, height: 0 },
	},
	Tea.none(),
)

update : Model, Msg -> (Model, Tea.Cmd(Msg))
update = |model, msg| {
	next = match msg {
		Page(page) => { ..model, page }
		News(news) => { ..model, news }
		Given(received) => { ..model, given: Samples.given_words(received) }
		Bold => { ..model, bold: !model.bold }
		Agreed(agreed) => { ..model, agreed }
		Wireless(wireless) => { ..model, wireless }
		Volume(volume) => { ..model, volume }
		Fruit(fruit) => { ..model, fruit }
		Details(details) => { ..model, details }
		Asking(asking) => { ..model, asking }
		Name(name) => { ..model, name }
		Notes(notes) => { ..model, notes }
		Split(split) => { ..model, split }
		Rows(rows) => { ..model, rows }
		OpenTab(open_tab) => { ..model, open_tab }
		CloseTab(value) => { ..model, open_tabs: model.open_tabs.drop_if(|tab| tab.value == value) }
		Press(press) => {
			(card, grip) = Samples.moved(model.card, model.grip, press)
			{ ..model, card, grip }
		}
		Hover(hover) => { ..model, hover }
		Inside(inside) => { ..model, inside }
		Sized(size) => { ..model, size }
	}
	(next, Tea.none())
}

view : Model -> Tea.View(Msg)
view = |model|
	Ui.window(
		{ title: "Gallery", width: 900, height: 640, style: { gap: 0 } },
		[
			Ui.tabs(model.page, { label: "Pages", tabs: Samples.pages, on_change: |now| Page(now), style: { padding_left: Px(12), padding_top: Px(6) } }),
			Ui.scroll(
				{ label: "Page", style: { grow: Bool.True, padding: 20, gap: 16 } },
				[
					match model.page {
						"text" => text_page(model)
						"containers" => containers_page(model)
						"drawing" => drawing_page(model)
						_ => controls_page(model)
					},
				],
			),
			Ui.shortcut([Input.plain("F1")], News("F1 was pressed.")),
		].concat(if (model.asking) [question] else []),
	)

question : Tea.View(Msg)
question =
	Ui.dialog(
		{ label: "Remove the fruit?", on_close: Handled(Asking(Bool.False)), style: { gap: 16 } },
		[
			Ui.text("Remove the fruit?", { style: { font_size: 17, font_weight: 600 } }),
			Ui.text("This only shows a dialog. Nothing is removed.", { style: Samples.quiet }),
			Ui.row(
				{ style: { justify: End } },
				[
					Ui.button("Cancel", { on_press: Asking(Bool.False) }),
					Ui.button("Remove", { on_press: Asking(Bool.False), style: Samples.danger }),
				],
			),
		],
	)

controls_page : Model -> Tea.View(Msg)
controls_page = |model|
	Ui.column(
		{ label: "Controls", style: { gap: 18, align: Start } },
		[
			Ui.row(
				{ label: "Buttons", style: { align: Center } },
				[
					Ui.button("Press", { on_press: News("The button was pressed."), tooltip: "A plain button" }),
					Ui.button("Disabled", { on_press: News("This can't happen."), enabled: Bool.False }),
					Ui.button("Bold", { on_press: Bold, pressed: if (model.bold) On else Off }),
					Ui.button("Learn more", { on_press: News("The plain button was pressed."), style: Samples.link }),
					Ui.content_button(
						{ label: "Open the report", on_press: News("The report was opened."), style: { gap: 2, align: Start } },
						[Ui.column({ style: { gap: 2 } }, [Ui.text("Report", { style: { font_weight: 600 } }), Ui.text("4 pages", { style: { ..Samples.quiet, font_size: 12 } })])],
					),
				],
			),
			Ui.row(
				{ label: "Toggles", style: { gap: 20, align: Center } },
				[
					Ui.checkbox("I agree", { checked: model.agreed, on_change: |now| Agreed(now) }),
					Ui.checkbox("Always on", { checked: Bool.True, on_change: |now| Agreed(now), enabled: Bool.False }),
					Ui.switch("Wireless", { checked: model.wireless, on_change: |now| Wireless(now) }),
				],
			),
			Ui.row(
				{ label: "Loudness", style: { gap: 12, align: Center } },
				[
					Ui.text("Volume", {}),
					Ui.slider(model.volume, { label: "Volume", step: 5, on_change: |now| Volume(now), style: { width: Px(240) } }),
					Ui.text(model.volume.to_str(), { style: { font_face: Monospace } }),
				],
			),
			Ui.row(
				{ label: "Choices", style: { align: Center } },
				[
					Ui.select(model.fruit, { label: "Fruit", options: Samples.fruits, on_change: |now| Fruit(now), style: { width: Px(140) } }),
					Ui.select("", { label: "Nothing chosen", options: Samples.fruits, on_change: |now| Fruit(now), placeholder: "Choose…", style: { width: Px(140) } }),
					Ui.menu(
						"Actions",
						{},
						[
							Ui.menu_item("Rename", { on_press: News("Rename was chosen.") }),
							Ui.menu_item("Archive", { on_press: News("Archive was chosen."), enabled: Bool.False }),
							Ui.divider({}),
							Ui.menu_item("Remove…", { on_press: Asking(Bool.True) }),
						],
					),
					Ui.popover(
						{ label: "Details", open: if (model.details) Open else Closed, on_close: Handled(Details(Bool.False)) },
						Ui.button("Details", { on_press: Details(!model.details) }),
						[Ui.text("A popover floats beside its anchor.", {}), Ui.checkbox("I agree here too", { checked: model.agreed, on_change: |now| Agreed(now) })],
					),
					Ui.popover(
						{ label: "Hint", open: OnHover },
						Ui.button("Hint", { on_press: News("The hint was pressed.") }),
						[Ui.text("This one shows on hover and on focus.", {})],
					),
				],
			),
			Ui.text(model.news, { style: Samples.quiet }),
		],
	)

text_page : Model -> Tea.View(Msg)
text_page = |model|
	Ui.column(
		{ label: "Text", style: { gap: 14 } },
		[
			Ui.row(
				{ style: { align: Center } },
				[
					Ui.text_field(model.name, { label: "Name", placeholder: "Your name", on_input: |now| Name(now), on_submit: Handled(News("The name was sent.")), style: { width: Px(240) } }),
					Ui.text_field("Read only", { label: "Fixed", on_input: |now| Name(now), read_only: Bool.True }),
					Ui.text_field("Disabled", { label: "Off", on_input: |now| Name(now), enabled: Bool.False }),
				],
			),
			Ui.text(Samples.greeting(model.name), {}),
			Ui.text_area(model.notes, { label: "Notes", on_input: |now| Notes(now), style: { height: Px(96) } }),
			Ui.rich_text(Samples.spans, { style: { max_width: Px(420) } }),
			Ui.divider({}),
			Ui.text("This text is too long for its box and ends with a marker.", { style: { width: Px(220), text_overflow: Ellipsis } }),
			Ui.text("Centered", { style: { text_align: Center } }),
			Ui.text("0123456789 monospaced", { style: { font_face: Monospace } }),
			Ui.text("Large and bold", { style: { font_size: 24, font_weight: 700 } }),
		],
	)

containers_page : Model -> Tea.View(Msg)
containers_page = |model|
	Ui.column(
		{ label: "Containers", style: { gap: 16 } },
		[
			Ui.split(
				{ label: "Panes", size: model.split.size, min: 120, max: 500, collapsible: Bool.True, collapsed: model.split.collapsed, on_resize: |now| Split(now), style: { height: Px(260), border_width: 1, border_color: Samples.line } },
				Ui.list(
					{ label: "Rows", page: Page({ start: model.rows.start, count: Samples.count }), on_window: Handled(|now| Rows(now)), style: { gap: 0 } },
					Samples.indices(model.rows).map(row),
				),
				Ui.scroll(
					{ label: "Wide", axis: Both, style: { padding: 12 } },
					Samples.lines.map(|line| Ui.text(line, { style: { font_face: Monospace, text_overflow: NoWrap } })),
				),
			),
			Ui.tabs(model.open_tab, { label: "Documents", tabs: model.open_tabs, on_change: |now| OpenTab(now), on_close: Handled(|now| CloseTab(now)) }),
			Ui.row(
				{ style: { align: Center } },
				[
					Ui.stack(
						{ label: "Inbox", style: { align: End } },
						[Ui.column({ style: { ..Samples.card, width: Px(120), height: Px(56) } }, [Ui.text("Inbox", {})]), Ui.text("12", { style: Samples.badge })],
					),
					Ui.divider({}),
					Ui.text("The spacer pushes", {}),
					Ui.spacer(),
					Ui.text("these apart", {}),
				],
			),
			Ui.row(
				{ style: { gap: 16, align: Start } },
				[
					Ui.row(
						{ label: "Wrapped", style: { wrap: Bool.True, width: Px(320) } },
						Samples.words.map(|word| Ui.text(word, { style: { ..Samples.card, padding: 6 } })),
					),
					Ui.drop_zone(
						{ label: "Drop zone", folders: Take, filters: [Image], on_drop: |received| Given(received), style: { grow: Bool.True } },
						[Ui.text(model.given, {})],
					),
				],
			),
			Ui.paste_files({ folders: Take, filters: [Image], on_files: |received| Given(received) }),
		],
	)

row : U64 -> Tea.View(Msg)
row = |index|
	Ui.row(
		{ key: Key(index.to_str()), style: Samples.row_style(index) },
		[Ui.text(Samples.row_name(index), {})],
	)

drawing_page : Model -> Tea.View(Msg)
drawing_page = |model|
	Ui.column(
		{ label: "Drawing", style: { gap: 16, align: Start } },
		[
			Ui.row(
				{ style: { gap: 16 } },
				[
					Ui.image(Samples.picture, { label: "Hills under a sun" }),
					Ui.image(Samples.picture, { label: "The hills in gray", grayscale: Bool.True, style: { height: Px(80) } }),
					Ui.image(Samples.picture, { label: "The hills, cropped", fit: Cover, style: { width: Px(80), height: Px(80) } }),
				],
			),
			Ui.canvas(
				Samples.shapes(model.card),
				{ label: "Chart", on_pointer: Handled(|now| Press(now)), on_hover: Handled(|now| Hover(now)), style: { ..Samples.card, width: Px(340), height: Px(160) } },
			),
			Ui.text(Samples.hover_words(model.hover), { style: Samples.quiet }),
			Ui.row(
				{ label: "Pad", on_hover: Handled(|now| Inside(now)), on_size: Handled(|now| Sized(now)), style: { ..Samples.card, width: Px(240), height: Px(80) } },
				[Ui.text(Samples.pad_words(model.inside, model.size), {})],
			),
		],
	)
