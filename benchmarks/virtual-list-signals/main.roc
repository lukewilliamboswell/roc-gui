app [grants, main] { pf: platform "../../platform/main.roc" }

import pf.App
import pf.Grants
import pf.Input
import pf.Signals exposing [Signal]
import pf.SignalsUi as Ui
import Log

## The log of `virtual-list`, written with cells.
grants : Grants.Config
grants = Grants.none

main : App.Program(_)
main = Signals.program_store(
	{ storage_keys: [Log.size_key] },
	|boot| store.with_initial(cells.count, Log.size(App.boot_storage(boot, Log.size_key))),
	|_| view,
).with_id("roc-gui.benchmarks.virtual-list-signals")

Entries := [Entries]

store = Signals.store(
	Entries.Entries,
	{
		count: Signals.cell(0.U64),
		page: Signals.cell(Log.first_page),
		selected: Signals.cell(Nothing),
	}.Signals.Cells,
)

cells : {
	count : Signals.Cell(_, U64),
	page : Signals.Cell(_, Input.Window),
	selected : Signals.Cell(_, Log.Selected),
}
cells = store.cells()

say = |text| Signals.const(text)

step = |way| Signals.handle_by(cells.count.signal(), |count, _| [cells.selected.update(|now| Log.step(now, way, count))])

## The page and the size of the log, which say what the list holds.
held = { page: cells.page.signal(), count: cells.count.signal() }.Signal

view : Signals.Elem(Signals.StoreRoot(_))
view = {
	selected = Signals.keyed(
		cells.selected.signal().map(
			|now| match now {
				Nothing => ""
				At(at) => at.to_str()
			},
		),
		Bool.True,
		Bool.False,
	)
	Ui.window(
		{ title: say("Log"), width: 720, height: 560, style: Log.page },
		[
			Ui.row(
				{ style: { align: Center } },
				[
					Ui.button(say("First"), { on_press: step(First) }),
					Ui.button(say("Last"), { on_press: step(Last) }),
					Ui.text(cells.count.signal().map(Log.total), { style: { grow: Bool.True } }),
					Ui.text(cells.selected.signal().map(Log.words), { style: Log.quiet }),
				],
			),
			Ui.list(
				{
					label: say("Entries"),
					page: held.map(|{ page, count }| Page({ start: page.start, count })),
					on_window: Handled(Signals.handle(|now| [cells.page.set(now)])),
					reveal: cells.selected.signal().map(
						|now| match now {
							Nothing => Nowhere
							At(at) => Row(at)
						},
					),
					style: Log.frame,
				},
				[
					Signals.each(
						held.map(|{ page, count }| Signals.Rows.distinct(Log.places(page, count), |at| at.to_str())),
						|row| entry(row.item(), selected.select()),
					),
				],
			),
			Ui.shortcut([Input.plain("ArrowUp").with_alt()], step(Up)),
			Ui.shortcut([Input.plain("ArrowDown").with_alt()], step(Down)),
		],
	)
}

entry = |at, selected|
	Ui.row(
		{ restyle: Follows(selected.map(Log.row)) },
		[
			Ui.text(at.map(Log.time), { style: Log.clock }),
			Ui.text(at.map(Log.name), {}),
			Ui.text(at.map(Log.message), { style: Log.said }),
			Ui.button(
				say("Select"),
				{
					label: at.map(|n| "Select ${Log.name(n)}"),
					on_press: Signals.handle_by(at, |n, _| [cells.selected.set(At(n))]),
					style: Log.small,
				},
			),
		],
	)
