app [grants, main] { pf: platform "../../platform/main.roc" }

import pf.App
import pf.Files
import pf.Format
import pf.Grants
import pf.Image
import pf.Input
import pf.Tea
import pf.TeaUi as Ui
import pf.Worker
import pf.Workspace
import "icons/file.svg" as file_svg : List(U8)
import "icons/folder.svg" as folder_svg : List(U8)
import Entries
import Jobs
import Look

## Looks into one folder: the one that a person chose. It can't leave it, and
## it changes nothing.
grants : Grants.Config
grants = Grants.use([Grants.files, Grants.workers])

Model : {
	region : Format.Region,
	root : [NoFolder, Open(Files.Folder)],

	## Counts the folders chosen, because two choices can have one name.
	chosen : U64,
	path : List(Str),
	back : List(List(Str)),
	forward : List(List(Str)),

	## The folder on the page, to hear of changes in it.
	here : [Nowhere, Here(Files.Folder)],
	entries : List(Entries.Entry),
	unreadable : U64,
	shown : List(Entries.Entry),
	state : [Reading, Ready, Broken(Str)],
	notice : Str,
	filter : Str,
	hidden : Bool,
	order : Entries.Order,
	rows : Input.Window,
	selected : [Nothing, At(Str)],
	reveal : [Nowhere, Row(U64)],
	preview : Preview,
	split : Input.Resize,
}

Preview : [NoPreview, Peeking, Peeked({ file : Files.File, start : Jobs.Start }), Unread(Str)]

Msg : [
	Choose,
	Chose(Try(Files.PickFolderResult, Files.PickFolderError)),
	Dropped(Files.Received),
	Close,
	Listed(Bool, Try(Jobs.Listed, Worker.Error(Str))),
	Changed([Changed, Gone]),
	Unwatched,
	Go(List(Str)),
	Back,
	Forward,
	Up,
	Again,
	Press(Entries.Entry),
	Step(I64),
	Enter,
	Peek(Try({ file : Files.File, start : Jobs.Start }, Worker.Error(Str))),
	Show(Files.File),
	Showed(Bool),
	Filter(Str),
	FindIt,
	Hidden(Bool),
	Order(Entries.Order),
	Rows(Input.Window),
	Split(Input.Resize),
]

main : Tea.Program(Model, Msg)
main = Tea.program_boot({}, { init, update, view, subscriptions }).with_workers([Jobs.list.registration(), Jobs.peek.registration()])

init : App.Boot -> (Model, Tea.Cmd(Msg))
init = |boot| (
	{
		region: boot.region,
		root: NoFolder,
		chosen: 0,
		path: [],
		back: [],
		forward: [],
		here: Nowhere,
		entries: [],
		unreadable: 0,
		shown: [],
		state: Ready,
		notice: "",
		filter: "",
		hidden: Bool.False,
		order: ByName,
		rows: first_rows,
		selected: Nothing,
		reveal: Nowhere,
		preview: NoPreview,
		split: { size: 520, collapsed: Bool.False },
	},
	Tea.none(),
)

first_rows : Input.Window
first_rows = { start: 0, count: 40 }

place : List(Str) -> Str
place = |path| Str.join_with(path, "/")

subscriptions : Model -> Tea.Sub(Msg)
subscriptions = |model| match model.here {
	Here(folder) => Tea.sub(
		"changes ${model.chosen.to_str()} ${place(model.path)}",
		Files.folder_changes(folder),
		|answer| match answer {
			Ok(change) => Changed(change)
			Err(_) => Unwatched
		},
	)
	Nowhere => Tea.no_sub()
}

update : Model, Msg -> (Model, Tea.Cmd(Msg))
update = |model, msg|
	match msg {
		Choose => (model, Tea.send(Files.pick_folder(), |answer| Chose(answer)))
		Chose(Ok(PickedFolder(folder))) => {
			next = { ..model, root: Open(folder), chosen: model.chosen + 1, back: [], forward: [], filter: "" }
			go(next, [])
		}
		Chose(Ok(Canceled)) => (model, Tea.none())
		Chose(Err(problem)) => (
			{
				..model,
				notice: match problem {
					NotGranted => "This application may not ask for folders any more."
					NotPermitted => "The system does not let this application read that folder."
					TooManyHandles | Unavailable | Refused => "The folder could not be opened. Try it again."
				},
			},
			Tea.none(),
		)
		Dropped(received) => match received.folders.first() {
			Ok(folder) => update(model, Chose(Ok(PickedFolder(folder))))
			Err(_) => ({ ..model, notice: "Only a folder that can be read opens here." }, Tea.none())
		}
		Close => {
			(fresh, _) = init({ region: model.region })
			({ ..fresh, chosen: model.chosen, split: model.split, hidden: model.hidden, order: model.order }, Tea.batch([Tea.cancel("list"), Tea.cancel("peek")]))
		}
		Listed(is_new, answer) => listed(model, is_new, answer)
		Changed(Changed) => (model, read(model, Bool.False))
		Changed(Gone) => ({ ..model, here: Nowhere, entries: [], shown: [], selected: Nothing, preview: NoPreview, state: Broken("The folder is not there any more.") }, Tea.cancel("peek"))
		Unwatched => ({ ..model, notice: "Changes in this folder can't be followed. “Read again” shows them." }, Tea.none())
		Go(path) => go(remember(model), path)
		Back => match model.back {
			[last, .. as rest] => go({ ..model, back: rest, forward: model.forward.prepend(model.path) }, last)
			[] => (model, Tea.none())
		}
		Forward => match model.forward {
			[next, .. as rest] => go({ ..model, forward: rest, back: model.back.prepend(model.path) }, next)
			[] => (model, Tea.none())
		}
		Up => if (model.path.is_empty()) (model, Tea.none()) else go(remember(model), model.path.drop_last(1))
		Again => ({ ..model, notice: "", state: Reading }, read(model, Bool.True))
		Press(entry) => if (entry.kind == Folder) go(remember(model), model.path.append(entry.name)) else select(model, entry)
		Step(by) => step(model, by)
		Enter => match chosen_entry(model) {
			Ok(entry) if entry.kind == Folder => go(remember(model), model.path.append(entry.name))
			_ => (model, Tea.none())
		}
		Peek(Ok(peeked)) => ({ ..model, preview: Peeked(peeked) }, Tea.none())
		Peek(Err(problem)) => ({ ..model, preview: Unread(Jobs.broken(problem)) }, Tea.none())
		Show(file) => (model, Tea.send(Workspace.show_in_folder(file), |answer| Showed(answer.is_ok())))
		Showed(was) => ({ ..model, notice: if (was) "" else "The file can't be shown: it changed or has gone." }, Tea.none())
		Filter(filter) => (arranged({ ..model, filter, rows: first_rows, reveal: Row(0) }), Tea.none())
		FindIt => (model, Tea.batch([Tea.focus("filter"), Tea.select_text("filter")]))
		Hidden(hidden) => (arranged({ ..model, hidden }), Tea.none())
		Order(order) => (arranged({ ..model, order }), Tea.none())
		Rows(rows) => ({ ..model, rows }, Tea.none())
		Split(split) => ({ ..model, split }, Tea.none())
	}

## Put the place that is on the page behind the Back button.
remember : Model -> Model
remember = |model| { ..model, back: model.back.prepend(model.path), forward: [] }

go : Model, List(Str) -> (Model, Tea.Cmd(Msg))
go = |model, path| {
	next = { ..model, path, here: Nowhere, filter: "", notice: "", state: Reading, selected: Nothing, preview: NoPreview }
	(next, Tea.batch([read(next, Bool.True), Tea.cancel("peek")]))
}

## Read the folder again. `is_new` is false when only something in it changed.
read : Model, Bool -> Tea.Cmd(Msg)
read = |model, is_new| match model.root {
	Open(root) => Tea.latest("list", Jobs.list.ask({ root, path: place(model.path) }), |answer| Listed(is_new, answer))
	NoFolder => Tea.none()
}

listed : Model, Bool, Try(Jobs.Listed, Worker.Error(Str)) -> (Model, Tea.Cmd(Msg))
listed = |model, is_new, answer| match answer {
	Ok({ here, entries, unreadable }) => {
		# The watch goes on with the folder that it began with.
		now = if (model.here == Nowhere) Here(here) else model.here
		next = { ..model, here: now, entries, unreadable, state: Ready }
		placed = if (is_new) { ..next, rows: first_rows, reveal: Row(0) } else next
		arranged_next = arranged(placed)
		match chosen_entry(arranged_next) {
			Ok(entry) if !is_new and entry.kind != Folder => select(arranged_next, entry)
			_ => (arranged_next, Tea.none())
		}
	}
	Err(problem) => ({ ..model, here: Nowhere, entries: [], shown: [], state: Broken(Jobs.broken(problem)) }, Tea.none())
}

arranged : Model -> Model
arranged = |model| {
	shown = Entries.shown(model.entries, { filter: model.filter, hidden: model.hidden, order: model.order })
	still = match model.selected {
		At(name) => shown.any(|entry| entry.name == name)
		Nothing => Bool.False
	}
	if (still) { ..model, shown } else { ..model, shown, selected: Nothing, preview: NoPreview }
}

chosen_entry : Model -> Try(Entries.Entry, _)
chosen_entry = |model| match model.selected {
	At(name) => model.shown.find_first(|entry| entry.name == name)
	Nothing => Err(NotFound)
}

select : Model, Entries.Entry -> (Model, Tea.Cmd(Msg))
select = |model, entry| {
	next = { ..model, selected: At(entry.name) }
	match (entry.kind, model.root) {
		(File(_), Open(root)) => ({ ..next, preview: Peeking }, Tea.latest("peek", Jobs.peek.ask({ root, path: place(model.path.append(entry.name)) }), |answer| Peek(answer)))
		_ => ({ ..next, preview: NoPreview }, Tea.cancel("peek"))
	}
}

step : Model, I64 -> (Model, Tea.Cmd(Msg))
step = |model, by| {
	last = model.shown.len().to_i64_wrap() - 1
	now = match model.selected {
		At(name) => (model.shown.find_first_index(|entry| entry.name == name) ?? 0).to_i64_wrap() + by
		Nothing => 0
	}
	at = now.max(0).min(last).to_u64_wrap()
	match model.shown.get(at) {
		Ok(entry) => {
			(next, command) = select({ ..model, reveal: Row(at) }, entry)
			(next, Tea.batch([command, Tea.focus(row_ref(entry.name))]))
		}
		Err(_) => (model, Tea.none())
	}
}

row_ref : Str -> Str
row_ref = |name| "row ${name}"

file_icon : Image.Image
file_icon = Image.from_bytes(file_svg)

folder_icon : Image.Image
folder_icon = Image.from_bytes(folder_svg)

view : Model -> Tea.View(Msg)
view = |model|
	Ui.window(
		{ title: title(model), width: 1000, height: 640, style: { gap: 0 } },
		[
			Ui.drop_zone(
				{ label: "Folder to open", folders: Take, on_drop: |received| Dropped(received), style: { plain: Bool.True, gap: 0, grow: Bool.True } },
				match model.root {
					NoFolder => [welcome(model)]
					Open(root) => [
						toolbar(model),
						trail(model, root),
						if (model.notice.is_empty()) Tea.fragment([]) else Ui.text(model.notice, { style: { padding: 10, fg: Look.bad } }),
						Ui.split(
							{ label: "Folder and preview", size: model.split.size, min: 260, max: 800, collapsed: model.split.collapsed, on_resize: |now| Split(now), style: { grow: Bool.True } },
							folder_pane(model),
							preview_pane(model),
						),
						status(model),
					]
				},
			),
			Ui.paste_files({ folders: Take, on_files: |received| Dropped(received) }),
			Ui.shortcut([Input.primary("o")], Choose),
		].concat(if (model.root == NoFolder) [] else keys),
	)

keys : List(Tea.View(Msg))
keys = [
	Ui.shortcut([Input.primary("f")], FindIt),
	Ui.shortcut([Input.plain("ArrowDown")], Step(1)),
	Ui.shortcut([Input.plain("ArrowUp")], Step(-1)),
	Ui.shortcut([Input.plain("Enter")], Enter),
	Ui.shortcut([Input.plain("ArrowLeft").with_alt()], Back),
	Ui.shortcut([Input.plain("ArrowRight").with_alt()], Forward),
	Ui.shortcut([Input.plain("ArrowUp").with_alt()], Up),
]

title : Model -> Str
title = |model| match model.root {
	Open(root) => model.path.last() ?? root.name()
	NoFolder => "File Explorer"
}

welcome : Model -> Tea.View(Msg)
welcome = |model|
	Ui.column(
		{ style: { grow: Bool.True, align: Center, justify: Center, gap: 14, padding: 24 } },
		[
			Ui.image(folder_icon, { label: "", style: { width: Px(48), height: Px(48) } }),
			Ui.text("Look into a folder", { style: Look.title }),
			Ui.text("File Explorer sees the folder that you choose and what is inside it, and nothing else. It never changes a file.", { style: { fg: Look.quiet, max_width: Px(420), text_align: Center } }),
			Ui.button("Choose a folder…", { on_press: Choose }),
			Ui.text("Or drop one here.", { style: { fg: Look.quiet } }),
			if (model.notice.is_empty()) Tea.fragment([]) else Ui.text(model.notice, { style: { fg: Look.bad } }),
		],
	)

toolbar : Model -> Tea.View(Msg)
toolbar = |model|
	Ui.row(
		{ label: "Toolbar", style: { padding: 10, align: Center, bg: Look.side, border_bottom: Px(1), border_color: Look.line } },
		[
			Ui.button("Back", { on_press: Back, enabled: !model.back.is_empty(), tooltip: "Alt+Left" }),
			Ui.button("Forward", { on_press: Forward, enabled: !model.forward.is_empty(), tooltip: "Alt+Right" }),
			Ui.button("Up", { on_press: Up, enabled: !model.path.is_empty(), tooltip: "Alt+Up" }),
			Ui.text_field(model.filter, { label: "Filter", placeholder: "Filter by name", on_input: |now| Filter(now), ref: "filter", style: { grow: Bool.True } }),
			Ui.checkbox("Hidden files", { checked: model.hidden, on_change: |now| Hidden(now) }),
			Ui.button("Read again", { on_press: Again }),
			Ui.button("Choose…", { on_press: Choose, label: "Choose a folder…" }),
			Ui.button("Close", { on_press: Close, label: "Close the folder" }),
		],
	)

## The way from the chosen folder to the one on the page.
trail : Model, Files.Folder -> Tea.View(Msg)
trail = |model, root| {
	link = |name, path| Ui.button(name, { on_press: Go(path), style: { ..Look.link, font_weight: if (path.len() == model.path.len()) 600 else 400 }, key: Key(path.len().to_str()) })
	steps = model.path.map_with_index(|name, at| [Ui.text("/", { style: { fg: Look.quiet } }), link(name, model.path.take_first(at + 1))]).join()
	Ui.row(
		{ label: "Path", style: { padding_left: Px(10), padding_right: Px(10), padding_top: Px(6), padding_bottom: Px(6), gap: 2, align: Center, wrap: Bool.True, border_bottom: Px(1), border_color: Look.line } },
		[link(root.name(), [])].concat(steps),
	)
}

folder_pane : Model -> Tea.View(Msg)
folder_pane = |model|
	Ui.column(
		{ style: { gap: 0, grow: Bool.True, height: Fill, width: Fill } },
		[
			Ui.row(
				{ label: "Columns", style: { gap: 0, align: Center, padding_right: Px(14), border_bottom: Px(1), border_color: Look.line } },
				[
					Ui.button(
						match model.order {
							ByName => "Name ↑"
							ByNameDown => "Name ↓"
							_ => "Name"
						},
						{ label: "Sort by name", on_press: Order(if (model.order == ByName) ByNameDown else ByName), style: { ..Look.column_head, grow: Bool.True } },
					),
					Ui.button(
						match model.order {
							BySize => "Size ↑"
							BySizeDown => "Size ↓"
							_ => "Size"
						},
						{ label: "Sort by size", on_press: Order(if (model.order == BySizeDown) BySize else BySizeDown), style: { ..Look.column_head, justify: End } },
					),
				],
			),
			match model.state {
				Broken(words) => Ui.column(
					{ label: "Problem", style: { padding: 24, gap: 12, align: Start, grow: Bool.True } },
					[Ui.text(words, { style: { fg: Look.bad } }), Ui.button("Try again", { on_press: Again })],
				)
				_ =>
					if model.shown.is_empty() and model.state == Ready {
						Ui.column(
							{ style: { padding: 24, gap: 12, align: Start, grow: Bool.True } },
							[Ui.text(if (model.filter.trim().is_empty()) "This folder is empty." else "Nothing here is called “${model.filter.trim()}”.", { style: { fg: Look.quiet } })],
						)
					} else {
						Ui.list(
							{ label: "Files", page: Page({ start: model.rows.start.min(model.shown.len()), count: model.shown.len() }), on_window: Handled(|now| Rows(now)), row_height: 34, reveal: model.reveal, style: { grow: Bool.True, gap: 0, padding: 4 } },
							model.shown.sublist({ start: model.rows.start, len: model.rows.count }).map(|entry| entry_row(model, entry)),
						)
					}
			},
		],
	)

entry_row : Model, Entries.Entry -> Tea.View(Msg)
entry_row = |model, entry| {
	is_chosen = model.selected == At(entry.name)
	size = match entry.kind {
		File(bytes) => Format.bytes(bytes, model.region)
		_ => ""
	}
	Ui.content_button(
		{
			label: entry.name,
			on_press: Press(entry),
			pressed: if (is_chosen) On else Off,
			key: Key(entry.name),
			ref: row_ref(entry.name),
			style: { ..Look.pick(is_chosen), align: Center, gap: 10, bg: if (is_chosen) Look.chosen else Look.page, border_color: if (is_chosen) Look.chosen else Look.page },
		},
		[
			Ui.image(if (entry.kind == Folder) folder_icon else file_icon, { label: "", style: { width: Px(18), height: Px(18) } }),
			Ui.text(entry.name, { style: { grow: Bool.True, text_overflow: Ellipsis, fg: if (entry.is_hidden or entry.kind == Link) Look.quiet else Look.ink } }),
			Ui.text(if (entry.kind == Link) "Link" else size, { style: { fg: Look.quiet, font_size: 13 } }),
		],
	)
}

preview_pane : Model -> Tea.View(Msg)
preview_pane = |model|
	Ui.column(
		{ label: "Preview", style: { gap: 12, padding: 16, grow: Bool.True, height: Fill, width: Fill, bg: Look.side } },
		match chosen_entry(model) {
			Err(_) => [Ui.text("Choose a file to see how it starts.", { style: { fg: Look.quiet } })]
			Ok(entry) => [
				Ui.text(entry.name, { style: { font_size: 17, font_weight: 600, text_overflow: Ellipsis } }),
				Ui.text(
					match entry.kind {
						File(bytes) => Format.bytes(bytes, model.region)
						kind => Entries.kind_name(kind)
					},
					{ style: { fg: Look.quiet } },
				),
			].concat(
				match (entry.kind, model.preview) {
					(Folder, _) => [Ui.button("Open", { on_press: Press(entry), style: { align: Start } })]
					(Link, _) => [Ui.text("Links are not followed: they can lead out of the folder that you chose.", { style: { fg: Look.quiet } })]
					(_, Peeking) => [Ui.text("Reading…", { style: { fg: Look.quiet } })]
					(_, Unread(words)) => [Ui.text(words, { style: { fg: Look.bad } })]
					(_, Peeked({ file, start })) => [
						Ui.row({}, [Ui.button("Show in the file manager", { on_press: Show(file) })]),
						match start {
							NoText => Ui.text("This is not text.", { style: { fg: Look.quiet } })
							Text({ text: "", .. }) => Ui.text("The file is empty.", { style: { fg: Look.quiet } })
							Text({ text, is_whole }) => Ui.column(
								{ style: { grow: Bool.True, gap: 8 } },
								[
									Ui.text_area(text, { label: "Start of the file", on_input: |_| Again, read_only: Bool.True, style: { grow: Bool.True, font_face: Monospace, font_size: 13 } }),
									if (is_whole) Tea.fragment([]) else Ui.text("Only the first ${Format.bytes(Jobs.most, model.region)} are shown.", { style: Look.note }),
								],
							)
						},
					]
					_ => []
				},
			)
		},
	)

status : Model -> Tea.View(Msg)
status = |model| {
	hidden = if (model.hidden) 0 else model.entries.count_if(|entry| entry.is_hidden)
	parts = [
		counted(model.shown.len(), "item"),
		if (hidden == 0) "" else "${hidden.to_str()} hidden",
		if (model.unreadable == 0) "" else "${model.unreadable.to_str()} can't be shown",
	]
	words = match model.state {
		Reading => "Reading…"
		Ready => Str.join_with(parts.keep_if(|part| !part.is_empty()), ", ")
		Broken(_) => ""
	}
	Ui.row({ label: "Status", style: { padding: 8, padding_left: Px(14), border_top: Px(1), border_color: Look.line, bg: Look.side } }, [Ui.text(words, { style: Look.note })])
}

counted : U64, Str -> Str
counted = |n, thing| if (n == 1) "1 ${thing}" else "${n.to_str()} ${thing}s"
