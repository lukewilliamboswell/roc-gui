app [grants, main] { pf: platform "../../platform/main.roc" }

import pf.App
import pf.Grants
import pf.Tea
import pf.TeaUi as Ui
import Records

## A table of records, each of which can be counted up, selected and deleted.
## `rows-signals` is the same application written with cells.
Model : { records : List(Records.Record), next : U64, selected : U64 }

Msg : [Fill, Add, Bump(U64), BumpTenths, Select(U64), Delete(U64), SwapEnds, Clear]

grants : Grants.Config
grants = Grants.none

main : Tea.Program(Model, Msg)
main = Tea.program_boot({ storage_keys: [Records.size_key] }, { init, update, view, subscriptions: |_| Tea.no_sub() }).with_id("roc-gui.benchmarks.rows")

init : App.Boot -> (Model, Tea.Cmd(Msg))
init = |boot| (filled(1, Records.size(App.boot_storage(boot, Records.size_key))), Tea.none())

filled : U64, U64 -> Model
filled = |first, count| { records: Records.fresh(first, count), next: first + count, selected: 0 }

update : Model, Msg -> (Model, Tea.Cmd(Msg))
update = |model, msg| {
	next = match msg {
		# As many new records as there are now, or a hundred.
		Fill => filled(model.next, if (model.records.is_empty()) 100 else model.records.len())
		Add => { ..model, records: model.records.concat(Records.fresh(model.next, 1)), next: model.next + 1 }
		Bump(id) => { ..model, records: model.records.map(|record| if (record.id == id) Records.bump(record) else record) }
		BumpTenths => { ..model, records: model.records.map_with_index(|record, at| if (at % 10 == 0) Records.bump(record) else record) }
		Select(selected) => { ..model, selected }
		Delete(id) => { ..model, records: model.records.drop_if(|record| record.id == id), selected: if (model.selected == id) 0 else model.selected }
		SwapEnds => { ..model, records: swapped(model.records) }
		Clear => { ..model, records: [], selected: 0 }
	}
	(next, Tea.none())
}

## The second record in the place of the one before the last, and the reverse.
swapped : List(Records.Record) -> List(Records.Record)
swapped = |records| {
	count = records.len()
	if count < 4 {
		return records
	}
	records.map_with_index(
		|record, at| if at == 1 {
			records.get(count - 2) ?? record
		} else if at + 2 == count {
			records.get(1) ?? record
		} else {
			record
		},
	)
}

view : Model -> Tea.View(Msg)
view = |{ records, selected, .. }|
	Ui.window(
		{ title: "Records", width: Records.window.width, height: Records.window.height, style: Records.page },
		[
			Ui.row(
				{ label: "Actions" },
				[
					Ui.button("Fill", { on_press: Fill }),
					Ui.button("Add", { on_press: Add }),
					Ui.button("Count every tenth", { on_press: BumpTenths }),
					Ui.button("Swap ends", { on_press: SwapEnds }),
					Ui.button("Clear", { on_press: Clear }),
				],
			),
			Ui.row(
				{ style: { justify: Between } },
				[
					Ui.text(Records.total(records.len()), {}),
					Ui.text(Records.selection(selected), { style: Records.quiet }),
				],
			),
			Ui.list(
				{ label: "Records", row_height: 36, style: Records.table },
				records.map(|record| row(record, record.id == selected)),
			),
		],
	)

row : Records.Record, Bool -> Tea.View(Msg)
row = |record, selected| {
	name = Records.name(record)
	Ui.row(
		{ key: Key(record.id.to_str()), style: Records.row(selected) },
		[
			Ui.text(name, { style: Records.cell }),
			Ui.text(record.count.to_str(), { style: Records.number }),
			Ui.button("Count", { label: "Count ${name}", on_press: Bump(record.id), style: Records.small }),
			Ui.button("Select", { label: "Select ${name}", on_press: Select(record.id), style: Records.small }),
			Ui.button("Delete", { label: "Delete ${name}", on_press: Delete(record.id), style: Records.small }),
		],
	)
}
