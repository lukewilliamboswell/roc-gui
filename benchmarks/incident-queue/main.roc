app [grants, main] { pf: platform "../../platform/main.roc" }

import pf.App
import pf.Color
import pf.Grants
import pf.Signals exposing [Signal]
import pf.SignalsUi as Ui
import pf.Style

## A queue of incidents that people work through: they acknowledge, write
## notes, put one first, replace one or dismiss it.
grants : Grants.Config
grants = Grants.none

main : App.Program(_)
main = Signals.program_store(
	{ storage_keys: ["rows"] },
	|boot| {
		count = U64.from_str(App.boot_storage(boot, "rows") ?? "") ?? 100
		store.with_initial(cells.queue, queue_of(count)).with_initial(cells.next, count + 1)
	},
	|_| view,
).with_id("roc-gui.benchmarks.incident-queue")

Queue := [Queue]

Incident : { acknowledged : Bool, open : Bool, urgent : Bool, note : Str }

fresh : Bool -> Incident
fresh = |urgent| { acknowledged: Bool.False, open: Bool.False, urgent, note: "" }

store = Signals.store(
	Queue.Queue,
	{
		queue: Signals.ordered_table(Signals.OrderedTable.empty({})),
		next: Signals.cell(1.U64),
		closed: Signals.cell(0.U64),
	}.Signals.Cells,
)

cells : {
	queue : Signals.Cell(_, Signals.OrderedTable(U64, Incident)),
	next : Signals.Cell(_, U64),
	closed : Signals.Cell(_, U64),
}
cells = store.cells()

queue_of : U64 -> Signals.OrderedTable(U64, Incident)
queue_of = |count| {
	var $all = List.with_capacity(count)
	while $all.len() < count {
		$all = $all.append({ key: $all.len() + 1, row: fresh(Bool.False) })
	}
	Signals.OrderedTable.from_list($all) ?? crash "each incident has its own number"
}

add_urgent = Signals.handle_by(
	cells.next.signal(),
	|next, _| [cells.queue.update(|queue| queue.insert_at(next, fresh(Bool.True), First)), cells.next.set(next + 1)],
)

say = |text| Signals.const(text)

view : Signals.Elem(Signals.StoreRoot(_))
view =
	Ui.window(
		{ title: say("Incidents"), width: 780, height: 600, style: { padding: 16, gap: 12 } },
		[
			Ui.row(
				{ style: { align: Center, gap: 16 } },
				[
					Ui.text(cells.queue.signal().map(|queue| "${queue.len().to_str()} in the queue"), { style: { font_weight: 700 } }),
					Ui.text(cells.closed.signal().map(|closed| "${closed.to_str()} closed"), { style: { fg: faint, grow: Bool.True } }),
					Ui.button(say("Add urgent"), { on_press: add_urgent }),
				],
			),
			Ui.list(
				{ label: say("Queue"), row_height: 62, style: { grow: Bool.True, gap: 0, border_width: 1, border_color: rim, radius: 6 } },
				[Signals.ordered_view(cells.queue, { window: Signals.const(Signals.every_row) }, entry)],
			),
		],
	)

entry : Signal(row, U64), Signals.State(row, Incident) -> Signals.Elem(row)
	where [row.store : () -> Signals.Reach(row, _)]
entry = |id, incident| {
	now = incident.signal()
	named = |verb| id.map(|n| "${verb} incident ${n.to_str()}")
	change = |by| Signals.handle_by(id, by)
	action = |caption, verb, on_press| Ui.button(caption, { label: named(verb), on_press, style: small })
	Ui.column(
		{ style: { padding: 8, padding_left: Px(12), padding_right: Px(16), border_bottom: Px(1), border_color: rim } },
		[
			Ui.row(
				{ style: { align: Center, gap: 8 } },
				[
					Ui.text(id.map(|n| "Incident ${n.to_str()}"), {}),
					Ui.text(now.map(status), { style: { grow: Bool.True }, restyle: Follows(now.map(status_style)) }),
					action(now.map(|it| if (it.acknowledged) "Reopen" else "Acknowledge"), "Acknowledge", incident.update(|it| { ..it, acknowledged: !it.acknowledged })),
					action(now.map(|it| if (it.open) "Close note" else "Note"), "Note on", incident.update(|it| { ..it, open: !it.open })),
					action(say("Promote"), "Promote", change(|n, _| [cells.queue.update(|queue| queue.move(n, First))])),
					Ui.button(
						say("Replace"),
						{
							label: named("Replace"),
							on_press: Signals.handle_by(
								{ id, next: cells.next.signal() }.Signal,
								|{ id: old, next }, _| [
									cells.queue.update(|queue| queue.insert_at(next, fresh(Bool.False), After(old)).remove(old)),
									cells.next.set(next + 1),
									cells.closed.update(|n| n + 1),
								],
							),
							style: small,
						},
					),
					action(say("Dismiss"), "Dismiss", change(|n, _| [cells.queue.update(|queue| queue.remove(n)), cells.closed.update(|closed| closed + 1)])),
				],
			),
			Signals.when(
				now.map(|it| it.open),
				|| Ui.text_field(
					now.map(|it| it.note),
					{
						label: named("Note for"),
						placeholder: say("What did you find?"),
						on_input: incident.set_value(|it, note| { ..it, note }),
						on_submit: Handled(incident.update(|it| { ..it, open: Bool.False })),
					},
				),
				|| Ui.text(now.map(|it| if (it.note.is_empty()) "No note" else it.note), { style: { fg: faint, font_size: 12 } }),
			),
		],
	)
}

status : Incident -> Str
status = |it| if (it.acknowledged) "acknowledged" else if (it.urgent) "urgent" else "open"

status_style : Incident -> Style.Style
status_style = |it| {
	grow: Bool.True,
	fg: if (it.acknowledged) faint else if (it.urgent) Color.adaptive(0xc0392b, 0xff8a75) else Color.adaptive(0x1f6f43, 0x7fd1a0),
}

small : Style.Style
small = { height: Px(24), padding_top: Px(0), padding_bottom: Px(0), font_size: 12 }

faint : Color.Color
faint = Color.adaptive(0x6c6c72, 0x98989f)

rim : Color.Color
rim = Color.adaptive(0xe4e4e8, 0x3a3a3c)

expect queue_of(3).to_list().map(|it| it.key) == [1, 2, 3]
