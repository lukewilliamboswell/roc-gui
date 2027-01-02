app [grants, main] { pf: platform "../../platform/main.roc" }

import pf.App
import pf.Color
import pf.Grants
import pf.Tea
import pf.TeaUi as Ui

## An inbox whose messages are one line, a paragraph, or have details. Their
## heights follow from their text, so the list has to lay a message out to know
## its height. A message that stays the same is not made again.
Model : { count : U64, shape : Shape, read : Set(U64) }

Shape : [Short, Long, Detailed]

Msg : [Show(Str), Read(U64)]

grants : Grants.Config
grants = Grants.none

main : Tea.Program(Model, Msg)
main = Tea.program_boot({ storage_keys: ["rows"] }, { init, update, view, subscriptions: |_| Tea.no_sub() }).with_id("roc-gui.benchmarks.text-rows")

init : App.Boot -> (Model, Tea.Cmd(Msg))
init = |boot| ({ count: U64.from_str(App.boot_storage(boot, "rows") ?? "") ?? 100, shape: Short, read: Set.empty() }, Tea.none())

update : Model, Msg -> (Model, Tea.Cmd(Msg))
update = |model, msg| match msg {
	Show(shape) => ({ ..model, shape: shape_of(shape) }, Tea.none())
	Read(id) => ({ ..model, read: model.read.insert(id) }, Tea.none())
}

shape_of : Str -> Shape
shape_of = |word| match word {
	"long" => Long
	"detailed" => Detailed
	_ => Short
}

word_of : Shape -> Str
word_of = |shape| match shape {
	Short => "short"
	Long => "long"
	Detailed => "detailed"
}

view : Model -> Tea.View(Msg)
view = |{ count, shape, read }|
	Ui.window(
		{ title: "Inbox", width: 600, height: 560, style: { padding: 16, gap: 12 } },
		[
			Ui.row(
				{ style: { align: Center } },
				[
					Ui.select(
						word_of(shape),
						{
							label: "Messages",
							options: [{ value: "short", label: "Short" }, { value: "long", label: "Long" }, { value: "detailed", label: "With details" }],
							on_change: |word| Show(word),
						},
					),
					Ui.spacer(),
					Ui.text("${(count - read.len()).to_str()} unread", { style: { fg: faint } }),
				],
			),
			Ui.list(
				{ label: "Inbox", row_height: 48, style: { grow: Bool.True, gap: 0, border_width: 1, border_color: line, radius: 6 } },
				up_to(count).map(
					|id| {
						seen = read.contains(id)
						Tea.lazy("${word_of(shape)} ${if (seen) "read" else "new"}", || message(id, shape, seen))
					},
				),
			),
		],
	)

message : U64, Shape, Bool -> Tea.View(Msg)
message = |id, shape, seen| {
	name = "Message ${id.to_str()}"
	details = match shape {
		Detailed => [
			Ui.row(
				{ style: { gap: 12 } },
				[detail("From", "Station ${(id % 12 + 1).to_str()}"), detail("Status", "Delivered"), detail("Received", "${(id % 28 + 1).to_str()} March")],
			),
		]
		_ => []
	}
	Ui.column(
		{ style: { gap: 4, padding: 10, border_bottom: Px(1), border_color: line } },
		[
			Ui.row(
				{ style: { align: Center } },
				[
					Ui.text(name, { style: { grow: Bool.True, font_weight: if (seen) 400 else 700 } }),
					Ui.button(if (seen) "Read" else "Mark read", { label: "Mark ${name} read", enabled: !seen, on_press: Read(id), style: { height: Px(22), padding_top: Px(0), padding_bottom: Px(0), font_size: 12 } }),
				],
			),
			Ui.text(body(id, shape), {}),
		].concat(details),
	)
}

detail : Str, Str -> Tea.View(Msg)
detail = |what, value| Ui.text("${what}: ${value}", { style: { fg: faint, font_size: 12 } })

body : U64, Shape -> Str
body = |id, shape| match shape {
	Long => "The pump at station ${(id % 12 + 1).to_str()} ran from six until noon and the tank was full by one. Nobody came to read the meter, so it says what it said yesterday. ${if (id % 3 == 0) "Someone should look at the valve before the end of the week, because it closes later every day." else ""}"
	_ => "The tank is full."
}

faint : Color.Color
faint = Color.adaptive(0x6c6c72, 0x98989f)

line : Color.Color
line = Color.adaptive(0xe4e4e8, 0x3a3a3c)

up_to : U64 -> List(U64)
up_to = |count| {
	var $all = List.with_capacity(count)
	var $at = 1.U64
	while $at <= count {
		$all = $all.append($at)
		$at = $at + 1
	}
	$all
}

expect up_to(3) == [1, 2, 3]
expect [Short, Long, Detailed].all(|shape| shape_of(word_of(shape)) == shape)
