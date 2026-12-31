app [grants, main] { pf: platform "../../platform/main.roc" }

import pf.App
import pf.Grants
import pf.Signals
import pf.SignalsUi
import pf.Tea
import pf.TeaUi as Ui

## The rooms of a hotel. Each has a button, a field with a name that the
## keyboard can be sent to, and a lamp that is a `Signals` island. The desk above
## them changes while the rooms stay the same.
Model : { rooms : U64, guests : U64, called : U64, note : [Closed, Open(Str)] }

Msg : [Arrive, Call(U64), Remark(Str), ShowNote(Bool), Note(Str), Lamp]

grants : Grants.Config
grants = Grants.none

main : Tea.Program(Model, Msg)
main = Tea.program_boot({ storage_keys: ["rooms"] }, { init, update, view, subscriptions: |_| Tea.no_sub() }).with_id("roc-gui.benchmarks.rooms")

init : App.Boot -> (Model, Tea.Cmd(Msg))
init = |boot| ({ rooms: U64.from_str(App.boot_storage(boot, "rooms") ?? "") ?? 40, guests: 0, called: 0, note: Closed }, Tea.none())

update : Model, Msg -> (Model, Tea.Cmd(Msg))
update = |model, msg| match msg {
	Arrive => ({ ..model, guests: model.guests + 1 }, Tea.none())
	Call(room) => ({ ..model, called: room }, Tea.focus(remark_name(room)))
	Remark(_) | Lamp => (model, Tea.none())
	ShowNote(shown) => ({ ..model, note: if (shown) Open("") else Closed }, if (shown) Tea.focus("note") else Tea.none())
	Note(text) => ({ ..model, note: Open(text) }, Tea.none())
}

remark_name : U64 -> Str
remark_name = |room| "remark-${room.to_str()}"

lamp : Tea.Island({}, {})
lamp = Tea.island_from_program(Signals.program(|| SignalsUi.text(Signals.const("Lamp off"), {})))

view : Model -> Tea.View(Msg)
view = |{ rooms, guests, called, note }|
	Ui.window(
		{ title: "Rooms", width: 640, height: 520, style: { padding: 16, gap: 12 } },
		[
			Ui.row(
				{ style: { align: Center } },
				[
					Ui.text("${guests.to_str()} guests", {}),
					Ui.button("Guest arrives", { on_press: Arrive }),
					Ui.text(if (called == 0) "No room called" else "Room ${called.to_str()} called", {}),
					Tea.island({ key: "desk", props: {}, mount: lamp, on_emit: |{}| Lamp }),
				],
			),
			match note {
				Closed => Ui.button("Write a note", { on_press: ShowNote(Bool.True) })
				Open(text) =>
					Ui.row(
						{},
						[
							Ui.text_field(text, { label: "Note", on_input: |written| Note(written), ref: "note" }),
							Ui.button("Put the note away", { on_press: ShowNote(Bool.False) }),
						],
					)
			},
			Tea.lazy(
				"rooms",
				|| Ui.list(
					{ label: "Rooms", row_height: 44, style: { grow: Bool.True, gap: 0 } },
					(1.U64).to(rooms).fold([], |rows, room| rows.append(room_row(room))),
				),
			),
		],
	)

room_row : U64 -> Tea.View(Msg)
room_row = |room| {
	name = "Room ${room.to_str()}"
	Ui.row(
		{ style: { height: Px(44), align: Center } },
		[
			Ui.button(name, { label: "Call ${name}", on_press: Call(room) }),
			Ui.text_field("", { label: "Remark on ${name}", on_input: |written| Remark(written), ref: remark_name(room), style: { grow: Bool.True } }),
			Tea.island({ key: "lamp", props: {}, mount: lamp, on_emit: |{}| Lamp }),
		],
	)
}
