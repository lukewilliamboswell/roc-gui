app [grants, main] { pf: platform "../../platform/main.roc" }

import pf.App
import pf.Clipboard
import pf.Format
import pf.Grants
import pf.Input
import pf.Tea
import pf.TeaUi as Ui
import pf.Worker
import Look
import Redis

## Looks into the Redis on this machine. It may reach that one address, and it
## sends no command that changes anything.
grants : Grants.Config
grants = Grants.use([Grants.tcp({ endpoints: [Exact(Redis.host, Redis.port)] }), Grants.clipboard, Grants.workers])

Model : {
	region : Format.Region,
	wanted : Str,

	## What the keys in the list were asked for with.
	asked : Str,
	scan : [Idle, Scanning, Stopped, Broken(Str)],
	keys : List(Redis.Key),
	cursor : Str,
	total : [Unknown, Known(U64)],
	chosen : [NoKey, Chosen(Redis.Key)],
	copied : Str,
	value : [NoValue, Reading, Unread(Str), Read(Redis.Value)],
	key_window : Input.Window,
	item_window : Input.Window,
	reveal : [Nowhere, Row(U64)],
	side : Input.Resize,
}

Msg : [
	Wanted(Str),
	Look,
	More,
	Stop,
	Scanned([New, Added], Try(Redis.Found, Worker.Error(Str))),
	Pick(Redis.Key),
	Step(I64),
	Again,
	Got(Try(Redis.Value, Worker.Error(Str))),
	CopyName,
	Copied(Bool),
	KeyWindow(Input.Window),
	ItemWindow(Input.Window),
	Side(Input.Resize),
	ToFilter,
]

main : Tea.Program(Model, Msg)
main = Tea.program_boot({}, { init, update, view, subscriptions: |_| Tea.no_sub() }).with_workers([Redis.scan.registration(), Redis.value.registration()])

init : App.Boot -> (Model, Tea.Cmd(Msg))
init = |boot| look({
	region: boot.region,
	wanted: "",
	asked: "",
	scan: Idle,
	keys: [],
	cursor: "0",
	total: Unknown,
	chosen: NoKey,
	copied: "",
	value: NoValue,
	key_window: first_rows,
	item_window: first_rows,
	reveal: Nowhere,
	side: { size: 330, collapsed: Bool.False },
})

first_rows : Input.Window
first_rows = { start: 0, count: 60 }

update : Model, Msg -> (Model, Tea.Cmd(Msg))
update = |model, msg|
	match msg {
		Wanted(wanted) => ({ ..model, wanted }, Tea.none())
		Look => look(model)
		More => (
			{ ..model, scan: Scanning },
			Tea.latest("scan", Redis.scan.ask({ wanted: model.asked, cursor: model.cursor }), |answer| Scanned(Added, answer)),
		)
		Stop => {
			scan = if (model.scan == Scanning) Stopped else model.scan
			value = if (model.value == Reading) Unread("Stopped.") else model.value
			({ ..model, scan, value }, Tea.batch([Tea.cancel("scan"), Tea.cancel("value")]))
		}
		Scanned(New, Ok({ keys, cursor, total })) => ({ ..model, scan: Idle, keys, cursor, total: Known(total), key_window: first_rows, reveal: Row(0) }, Tea.none())
		Scanned(Added, Ok({ keys, cursor, total })) => ({ ..model, scan: Idle, keys: Redis.merged(model.keys, keys), cursor, total: Known(total) }, Tea.none())
		Scanned(_, Err(problem)) => ({ ..model, scan: Broken(Redis.broken(problem)) }, Tea.none())
		Pick(key) => pick(model, key)
		Step(by) => {
			now = match model.chosen {
				Chosen(key) => model.keys.find_first_index(|other| other.bytes == key.bytes).map_ok(|at| at.to_i64_wrap() + by) ?? 0
				NoKey => 0
			}
			at = now.min(model.keys.len().to_i64_wrap() - 1).max(0).to_u64_wrap()
			match model.keys.get(at) {
				Ok(key) => pick({ ..model, reveal: Row(at) }, key)
				Err(_) => (model, Tea.none())
			}
		}
		Again => match model.chosen {
			Chosen(key) => pick(model, key)
			NoKey => (model, Tea.none())
		}
		Got(Ok(value)) => ({ ..model, value: Read(value), item_window: first_rows }, Tea.none())
		Got(Err(problem)) => ({ ..model, value: Unread(Redis.broken(problem)) }, Tea.none())
		CopyName => match model.chosen {
			Chosen(key) => (model, Tea.send(Clipboard.copy_text(key.name), |answer| Copied(answer.is_ok())))
			NoKey => (model, Tea.none())
		}
		Copied(was) => ({ ..model, copied: if (was) "Copied" else "The name could not be copied." }, Tea.none())
		KeyWindow(key_window) => ({ ..model, key_window }, Tea.none())
		ItemWindow(item_window) => ({ ..model, item_window }, Tea.none())
		Side(side) => ({ ..model, side }, Tea.none())
		ToFilter => (model, Tea.batch([Tea.focus("filter"), Tea.select_text("filter")]))
	}

## Start a new list. It takes the place of one that is still being read.
look : Model -> (Model, Tea.Cmd(Msg))
look = |model| (
	{ ..model, asked: model.wanted, scan: Scanning },
	Tea.latest("scan", Redis.scan.ask({ wanted: model.wanted, cursor: "0" }), |answer| Scanned(New, answer)),
)

## The newest choice takes the place of a value that is still being read.
pick : Model, Redis.Key -> (Model, Tea.Cmd(Msg))
pick = |model, key| (
	{ ..model, chosen: Chosen(key), copied: "", value: Reading },
	Tea.latest("value", Redis.value.ask(key.bytes), |answer| Got(answer)),
)

view : Model -> Tea.View(Msg)
view = |model|
	Ui.window(
		{ title: "Redis Explorer", width: 1060, height: 680, style: { gap: 0 } },
		[
			toolbar(model),
			Ui.split(
				{ label: "Keys and value", size: model.side.size, min: 180, max: 600, collapsed: model.side.collapsed, on_resize: |now| Side(now), style: { grow: Bool.True } },
				key_pane(model),
				value_pane(model),
			),
			Ui.shortcut([Input.primary("f")], ToFilter),
			Ui.shortcut([Input.primary("r")], Look),
			Ui.shortcut([Input.plain("Escape")], Stop),
			Ui.shortcut([Input.plain("ArrowDown")], Step(1)),
			Ui.shortcut([Input.plain("ArrowUp")], Step(-1)),
		],
	)

toolbar : Model -> Tea.View(Msg)
toolbar = |model|
	Ui.row(
		{ label: "Toolbar", style: { padding: 10, align: Center, bg: Look.side, border_bottom: Px(1), border_color: Look.line } },
		[
			Ui.text(Redis.address, { style: Look.heading, tooltip: "Redis Explorer reaches this server and no other." }),
			Ui.text(
				match model.total {
					Unknown => ""
					Known(1) => "1 key"
					Known(total) => "${Format.integer(total, model.region)} keys"
				},
				{ style: Look.note },
			),
			Ui.spacer(),
			Ui.text_field(model.wanted, { label: "Name of the keys", placeholder: "Part of a name, or user:*", on_input: |now| Wanted(now), on_submit: Handled(Look), ref: "filter", style: { width: Px(260) } }),
			if (model.scan == Scanning) Ui.button("Stop", { on_press: Stop, tooltip: "Escape", style: button }) else Ui.button("Find", { on_press: Look, tooltip: "Ctrl+R", style: button }),
		],
	)

button = { width: Px(70), justify: Center }

key_pane : Model -> Tea.View(Msg)
key_pane = |model| {
	count = model.keys.len()
	Ui.column(
		{ label: "Keys", style: { gap: 0, width: Fill, height: Fill, grow: Bool.True, bg: Look.side } },
		[
			match model.scan {
				Broken(words) => note(words, Look.bad)
				Stopped => note("Stopped. The keys below are from before.", Look.quiet)
				Scanning if count == 0 => note("Looking for keys…", Look.quiet)
				Idle if count == 0 => note(if (model.asked.trim().is_empty()) "This server has no keys." else "No key matches “${model.asked.trim()}”.", Look.quiet)
				_ => Tea.fragment([])
			},
			Ui.list(
				{ label: "Keys found", page: Page({ start: model.key_window.start.min(count), count }), on_window: Handled(|now| KeyWindow(now)), row_height: 34, reveal: model.reveal, style: { grow: Bool.True, gap: 0, padding: 6 } },
				model.keys.sublist({ start: model.key_window.start, len: model.key_window.count }).map(
					|key| {
						is_chosen = match model.chosen {
							Chosen(other) => other.bytes == key.bytes
							NoKey => Bool.False
						}
						Ui.content_button(
							{ on_press: Pick(key), label: key.name, tooltip: key.name, pressed: if (is_chosen) On else Off, key: Key(Str.inspect(key.bytes)), style: Look.pick(is_chosen) },
							[Ui.text(key.name, { style: { grow: Bool.True, width: Px(0), text_overflow: Ellipsis } })],
						)
					},
				),
			),
			if model.cursor == "0" or count == 0 {
				Tea.fragment([])
			} else {
				Ui.row(
					{ label: "More", style: { padding: 8, align: Center, border_top: Px(1), border_color: Look.line } },
					[
						Ui.text("The first ${Format.integer(count, model.region)}", { style: Look.note }),
						Ui.spacer(),
						Ui.button("More keys", { on_press: More, enabled: model.scan != Scanning }),
					],
				)
			},
		],
	)
}

note = |words, color| Ui.text(words, { style: { fg: color, padding: 14 } })

value_pane : Model -> Tea.View(Msg)
value_pane = |model|
	Ui.column(
		{ label: "Value", style: { gap: 0, width: Fill, height: Fill, grow: Bool.True } },
		match model.chosen {
			NoKey => [note("Choose a key to see its value.", Look.quiet)]
			Chosen(key) => [
				Ui.row(
					{ style: { padding: 12, align: Center, border_bottom: Px(1), border_color: Look.line } },
					[
						Ui.column(
							{ style: { gap: 2, grow: Bool.True, width: Px(0) } },
							[
								Ui.text(key.name, { tooltip: key.name, style: { ..Look.heading, text_overflow: Ellipsis } }),
								Ui.text(
									match model.value {
										Read(value) => about(value, model.region)
										_ => " "
									},
									{ style: Look.note },
								),
							],
						),
						Ui.text(model.copied, { style: Look.note }),
						Ui.button("Copy name", { on_press: CopyName }),
						Ui.button("Read again", { on_press: Again }),
					],
				),
				match model.value {
					NoValue | Reading => note("Reading…", Look.quiet)
					Unread(words) => note(words, if (words == "Stopped.") Look.quiet else Look.bad)
					Read(value) => if (value.kind == "string") text_value(value) else rows_value(model, value)
				},
			]
		},
	)

about : Redis.Value, Format.Region -> Str
about = |{ kind, expires, total, rows, .. }, region| {
	size = if kind == "string" {
		if (total > Redis.most_bytes) "${Format.bytes(total, region)}, of which the first ${Format.bytes(Redis.most_bytes, region)} are shown" else Format.bytes(total, region)
	} else if rows.len() < total {
		"${Format.integer(rows.len(), region)} of ${Format.integer(total, region)} items"
	} else if total == 1 {
		"1 item"
	} else {
		"${Format.integer(total, region)} items"
	}
	end = match expires {
		Never => "never expires"
		In(ms) => "expires in ${span(ms)}"
	}
	"${kind}, ${size}, ${end}"
}

## A time in its largest unit.
span : U64 -> Str
span = |ms| {
	seconds = (ms + 999) // 1_000
	(count, unit) = if seconds < 120 {
		(seconds, "second")
	} else if seconds < 7_200 {
		(seconds // 60, "minute")
	} else if seconds < 172_800 {
		(seconds // 3_600, "hour")
	} else {
		(seconds // 86_400, "day")
	}
	"${count.to_str()} ${unit}${if (count == 1) "" else "s"}"
}

text_value : Redis.Value -> Tea.View(Msg)
text_value = |value|
	Ui.scroll(
		{ label: "Text", style: { grow: Bool.True, padding: 14 } },
		[Ui.text(value.text, { style: { font_face: Monospace, font_size: 13 } })],
	)

rows_value : Model, Redis.Value -> Tea.View(Msg)
rows_value = |model, { kind, rows, .. }| {
	count = rows.len()
	Ui.list(
		{ label: "Items", page: Page({ start: model.item_window.start.min(count), count }), on_window: Handled(|now| ItemWindow(now)), row_height: 30, style: { grow: Bool.True, gap: 0, padding: 8 } },
		rows.sublist({ start: model.item_window.start, len: model.item_window.count }).map_with_index(
			|{ left, right }, index| Ui.row(
				{ key: Key((model.item_window.start + index).to_str()), style: { padding: 6, gap: 14, width: Fill } },
				if kind == "set" {
					[Ui.text(left, { style: cell })]
				} else {
					[
						Ui.text(left, { tooltip: left, style: { width: Px(if (kind == "list") 60 else 190), fg: Look.quiet, text_overflow: Ellipsis } }),
						Ui.text(right, { tooltip: right, style: cell }),
					]
				},
			),
		),
	)
}

cell = { grow: Bool.True, width: Px(0), text_overflow: Ellipsis }

expect span(900) == "1 second"
expect span(59_100) == "60 seconds"
expect span(7_200_000) == "2 hours"
