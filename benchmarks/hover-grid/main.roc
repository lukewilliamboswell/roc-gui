app [grants, main] { pf: platform "../../platform/main.roc" }

import pf.App
import pf.Color
import pf.Grants
import pf.Signals exposing [Signal]
import pf.SignalsUi as Ui
import pf.Style

## A grid of small cells that light up under the pointer. A cell that the
## pointer leaves keeps a trace until the grid is cleared. A write names the
## cells that it changes, so nothing else is looked at.
grants : Grants.Config
grants = Grants.none

main : App.Program(_)
main = Signals.program_store(
	{ storage_keys: ["cells"] },
	|boot| store.with_initial(cells.count, U64.from_str(App.boot_storage(boot, "cells") ?? "") ?? 1000),
	|_| view,
).with_id("roc-gui.benchmarks.hover-grid")

Hover := [Hover]

Light : [Dark, Lit, Trace]

store = Signals.store(
	Hover.Hover,
	{
		count: Signals.cell(0.U64),
		lights: Signals.table(Signals.Table.empty({})),
	}.Signals.Cells,
)

cells : { count : Signals.Cell(_, U64), lights : Signals.Cell(_, Signals.Table(Str, Light)) }
cells = store.cells()

say = |text| Signals.const(text)

## How many cells a row has, so that the grid keeps its shape as it grows.
across : U64 -> U64
across = |count| if (count <= 100) 10 else if (count <= 1000) 40 else 125

view : Signals.Elem(Signals.StoreRoot(_))
view = {
	count = cells.count.signal()
	looks = Signals.keyed_table(cells.lights, |light| look(light ?? Dark))
	Ui.window(
		{ title: say("Hover trail"), width: 800, height: 600, style: { padding: 16, gap: 12 } },
		[
			Ui.row(
				{ style: { align: Center } },
				[
					Ui.text(count.map(|n| "Move over the ${n.to_str()} cells"), { style: { grow: Bool.True } }),
					Ui.button(say("Clear"), { on_press: Signals.handle(|_| [cells.lights.update(|lights| lights.to_list().fold(lights, |rest, { key, .. }| rest.remove(key)))]) }),
				],
			),
			Ui.column(
				{ label: say("Cells"), style: { gap: 1 } },
				[Signals.each(count.map(|n| Signals.Rows.by_position(rows(n))), |row| line(row.item(), looks.lift_row()))],
			),
		],
	)
}

## One row of cells: its first cell's number and how many it has.
line = |row, looks|
	Ui.row(
		{ style: { gap: 1, height: Px(5) } },
		[
			Signals.each(
				row.map(|{ first, long }| Signals.Rows.distinct(up_from(first, long), |number| number.to_str())),
				|cell|
					Ui.row(
						{
							label: cell.key().map(|number| "Cell ${number}"),
							on_hover: Handled(Signals.handle_by(cell.key(), |number, inside| [cells.lights.update(|lights| lights.put(number, if (inside) Lit else Trace))])),
							restyle: Follows(looks.select()),
						},
						[],
					),
			),
		],
	)

look : Light -> Style.Style
look = |light| {
	width: Px(5),
	height: Px(5),
	radius: 1,
	bg: match light {
		Dark => Color.adaptive(0xd5dae3, 0x263247)
		Lit => Color.adaptive(0x0a7ea4, 0x66e0ff)
		Trace => Color.adaptive(0xa04fd0, 0xd58aff)
	},
}

rows : U64 -> List({ first : U64, long : U64 })
rows = |count| {
	long = across(count)
	var $rows = []
	var $first = 1.U64
	while $first <= count {
		$rows = $rows.append({ first: $first, long })
		$first = $first + long
	}
	$rows
}

up_from : U64, U64 -> List(U64)
up_from = |first, count| {
	var $all = List.with_capacity(count)
	var $at = first
	while $at < first + count {
		$all = $all.append($at)
		$at = $at + 1
	}
	$all
}

expect rows(1000).len() == 25 and up_from(3, 2) == [3, 4]
