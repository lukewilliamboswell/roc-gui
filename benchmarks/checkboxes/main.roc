app [grants, main] { pf: platform "../../platform/main.roc" }

import pf.App
import pf.Color
import pf.Grants
import pf.Signals exposing [Signal]
import pf.SignalsUi as Ui

## The columns of a wide table, of which a person picks the ones to export.
grants : Grants.Config
grants = Grants.none

main : App.Program(_)
main = Signals.program_store(
	{ storage_keys: ["rows"] },
	|boot| store.with_initial(cells.columns, columns(U64.from_str(App.boot_storage(boot, "rows") ?? "") ?? 100)),
	|_| view,
).with_id("roc-gui.benchmarks.checkboxes")

Export := [Export]

Columns : Signals.OrderedTable(U64, Bool)

store = Signals.store(
	Export.Export,
	{
		columns: Signals.ordered_table(Signals.OrderedTable.empty({})),
		picked: Signals.cell(0.U64),
	}.Signals.Cells,
)

cells : { columns : Signals.Cell(_, Columns), picked : Signals.Cell(_, U64) }
cells = store.cells()

columns : U64 -> Columns
columns = |count| Signals.OrderedTable.from_list(up_to(count).map(|key| { key, row: Bool.False })) ?? crash "each column has its own number"

say = |text| Signals.const(text)

pick_all = |on| Signals.handle_by(
	cells.columns.signal(),
	|now, _| [
		cells.columns.update(|all| all.to_list().fold(all, |so_far, { key, .. }| so_far.update(key, |_| on))),
		cells.picked.set(if (on) now.len() else 0),
	],
)

view : Signals.Elem(Signals.StoreRoot(_))
view =
	Ui.window(
		{ title: say("Export"), width: 480, height: 520, style: { padding: 16, gap: 12 } },
		[
			Ui.row(
				{ style: { align: Center } },
				[
					Ui.text({ picked: cells.picked.signal(), columns: cells.columns.signal() }.Signal.map(|now| "${now.picked.to_str()} of ${now.columns.len().to_str()} columns"), { style: { grow: Bool.True } }),
					Ui.button(say("All"), { on_press: pick_all(Bool.True) }),
					Ui.button(say("None"), { on_press: pick_all(Bool.False) }),
				],
			),
			Ui.list(
				{ label: say("Columns"), row_height: 30, style: { grow: Bool.True, gap: 0, border_width: 1, border_color: line, radius: 6 } },
				[Signals.ordered_view(cells.columns, { window: Signals.const(Signals.every_row) }, choice)],
			),
		],
	)

choice = |key, column|
	Ui.row(
		{ style: { height: Px(30), align: Center, padding_left: Px(12), padding_right: Px(12), border_bottom: Px(1), border_color: line } },
		[
			Ui.checkbox(
				key.map(|n| "Column ${n.to_str()}"),
				{
					checked: column.signal(),
					on_change: Signals.handle_by(key, |n, on| [cells.columns.update(|all| all.update(n, |_| on)), cells.picked.update(|count| if (on) count + 1 else count - 1)]),
				},
			),
		],
	)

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
