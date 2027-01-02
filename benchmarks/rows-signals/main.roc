app [grants, main] { pf: platform "../../platform/main.roc" }

import pf.App
import pf.Grants
import pf.Signals exposing [Signal]
import pf.SignalsUi as Ui
import Records

## The table of records of `rows`, written with cells. A write names the
## records that it changes, so nothing else is looked at.
grants : Grants.Config
grants = Grants.none

main : App.Program(_)
main = Signals.program_store(
	{ storage_keys: [Records.size_key] },
	|boot| {
		size = Records.size(App.boot_storage(boot, Records.size_key))
		store.with_initial(cells.records, filled(1, size)).with_initial(cells.next, size + 1)
	},
	|_| view,
).with_id("roc-gui.benchmarks.rows-signals")

Rows := [Rows]

store = Signals.store(
	Rows.Rows,
	{
		records: Signals.ordered_table(Signals.OrderedTable.empty({})),
		next: Signals.cell(1.U64),
		selected: Signals.cell(0.U64),
	}.Signals.Cells,
)

cells : {
	records : Signals.Cell(_, Signals.OrderedTable(U64, Records.Record)),
	next : Signals.Cell(_, U64),
	selected : Signals.Cell(_, U64),
}
cells = store.cells()

filled : U64, U64 -> Signals.OrderedTable(U64, Records.Record)
filled = |first, count|
	Signals.OrderedTable.from_list(Records.fresh(first, count).map(|record| { key: record.id, row: record })) ?? crash "each record has its own id"

## As many new records as there are now, or a hundred.
fill = Signals.handle_by(
	{ records: cells.records.signal(), next: cells.next.signal() }.Signal,
	|{ records, next }, _| {
		count = if (records.len() == 0) 100 else records.len()
		[cells.records.set(filled(next, count)), cells.next.set(next + count), cells.selected.set(0)]
	},
)

add = Signals.handle_by(
	cells.next.signal(),
	|next, _| [cells.records.update(|records| records.insert_at(next, { id: next, count: 0 }, Last)), cells.next.set(next + 1)],
)

bump_tenths = Signals.handle(
	|_| [
		cells.records.update(
			|records| records.to_list().map_with_index(|{ key, .. }, at| { key, at }).keep_if(|{ at, .. }| at % 10 == 0)
				.fold(records, |all, { key, .. }| all.update(key, Records.bump)),
		),
	],
)

## The second record in the place of the one before the last, and the reverse.
swap_ends = Signals.handle(
	|_| [
		cells.records.update(
			|records| match (records.at(0), records.at(1), records.last()) {
				(Ok(first), Ok(second), Ok(last)) if records.len() >= 4 =>
					match records.neighbours(last.key) {
						Ok({ before: Ok(late), .. }) => records.move(second.key, Before(last.key)).move(late, After(first.key))
						_ => records
					}
				_ => records
			},
		),
	],
)

clear = Signals.handle(|_| [cells.records.set(Signals.OrderedTable.empty({})), cells.selected.set(0)])

say = |text| Signals.const(text)

view : Signals.Elem(Signals.StoreRoot(_))
view = {
	selected = Signals.keyed(cells.selected.signal(), Bool.True, Bool.False)
	Ui.window(
		{ title: say("Records"), width: Records.window.width, height: Records.window.height, style: Records.page },
		[
			Ui.row(
				{ label: say("Actions") },
				[
					Ui.button(say("Fill"), { on_press: fill }),
					Ui.button(say("Add"), { on_press: add }),
					Ui.button(say("Count every tenth"), { on_press: bump_tenths }),
					Ui.button(say("Swap ends"), { on_press: swap_ends }),
					Ui.button(say("Clear"), { on_press: clear }),
				],
			),
			Ui.row(
				{ style: { justify: Between } },
				[
					Ui.text(cells.records.signal().map(|records| Records.total(records.len())), {}),
					Ui.text(cells.selected.signal().map(Records.selection), { style: Records.quiet }),
				],
			),
			Ui.list(
				{ label: say("Records"), row_height: 36, style: Records.table },
				[Signals.ordered_view(cells.records, { window: Signals.const(Signals.every_row) }, |key, record| row(key, record, selected.select()))],
			),
		],
	)
}

row = |key, record, selected| {
	named = |verb| record.signal().map(|it| "${verb} ${Records.name(it)}")
	Ui.row(
		{ restyle: Follows(selected.map(Records.row)) },
		[
			Ui.text(record.signal().map(Records.name), { style: Records.cell }),
			Ui.text(record.signal().map(|it| it.count.to_str()), { style: Records.number }),
			Ui.button(say("Count"), { label: named("Count"), on_press: record.update(Records.bump), style: Records.small }),
			Ui.button(say("Select"), { label: named("Select"), on_press: Signals.handle_by(key, |id, _| [cells.selected.set(id)]), style: Records.small }),
			Ui.button(
				say("Delete"),
				{
					label: named("Delete"),
					on_press: Signals.handle_by(key, |id, _| [cells.records.update(|records| records.remove(id)), cells.selected.update(|now| if (now == id) 0 else now)]),
					style: Records.small,
				},
			),
		],
	)
}
