app [grants, main] { pf: platform "../../platform/main.roc" }

import pf.App
import pf.Color
import pf.Grants
import pf.Tea
import pf.TeaUi as Ui

## A timetable in a scroll region, which mounts all its content. A list would
## draw only what is in sight. This is what that saves.
Model : { stops : U64, saved : [None, Stop(U64)] }

Msg : [Save(U64)]

grants : Grants.Config
grants = Grants.none

main : Tea.Program(Model, Msg)
main = Tea.program_boot({ storage_keys: ["rows"] }, { init, update, view, subscriptions: |_| Tea.no_sub() }).with_id("roc-gui.benchmarks.scroll")

init : App.Boot -> (Model, Tea.Cmd(Msg))
init = |boot| ({ stops: U64.from_str(App.boot_storage(boot, "rows") ?? "") ?? 100, saved: None }, Tea.none())

update : Model, Msg -> (Model, Tea.Cmd(Msg))
update = |model, msg| match msg {
	Save(stop) => ({ ..model, saved: Stop(stop) }, Tea.none())
}

view : Model -> Tea.View(Msg)
view = |{ stops, saved }|
	Ui.window(
		{ title: "Timetable", width: 560, height: 520, style: { padding: 16, gap: 12 } },
		[
			Ui.row(
				{ style: { align: Center } },
				[
					Ui.text("${stops.to_str()} stops", { style: { grow: Bool.True, font_weight: 700 } }),
					Ui.text(
						match saved {
							None => "No stop saved"
							Stop(stop) => "Stop ${stop.to_str()} saved"
						},
						{ style: { fg: faint } },
					),
				],
			),
			Ui.scroll(
				{ label: "Stops", style: { grow: Bool.True, gap: 0, border_width: 1, border_color: line, radius: 6 } },
				up_to(stops).map(|stop| row(stop, saved == Stop(stop))),
			),
		],
	)

row : U64, Bool -> Tea.View(Msg)
row = |stop, saved|
	Ui.row(
		{ key: Key(stop.to_str()), style: { height: Px(30), align: Center, gap: 16, padding_left: Px(12), padding_right: Px(16), border_bottom: Px(1), border_color: line } },
		[
			Ui.text(time(stop), { style: { font_face: Monospace, fg: faint } }),
			Ui.text("Stop ${stop.to_str()}", { style: { grow: Bool.True } }),
			Ui.button(
				if (saved) "Saved" else "Save",
				{ label: "Save Stop ${stop.to_str()}", on_press: Save(stop), style: { height: Px(22), padding_top: Px(0), padding_bottom: Px(0), font_size: 12 } },
			),
		],
	)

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

## A bus stops every two minutes, from five in the morning.
time : U64 -> Str
time = |stop| {
	minute = 298 + stop * 2
	two = |n| if (n < 10) "0${n.to_str()}" else n.to_str()
	"${two((minute // 60) % 24)}:${two(minute % 60)}"
}

expect time(1) == "05:00"
expect up_to(3) == [1, 2, 3]
