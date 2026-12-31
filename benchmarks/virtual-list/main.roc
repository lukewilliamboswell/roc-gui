app [grants, main] { pf: platform "../../platform/main.roc" }

import pf.App
import pf.Grants
import pf.Input
import pf.Tea
import pf.TeaUi as Ui
import Log

## A log of up to millions of entries. The list has only the page of them that
## it asked for. `virtual-list-signals` is the same application written with
## cells.
Model : { count : U64, page : Input.Window, selected : Log.Selected }

Msg : [Page(Input.Window), Select(U64), Step([Up, Down, First, Last])]

grants : Grants.Config
grants = Grants.none

main : Tea.Program(Model, Msg)
main = Tea.program_boot({ storage_keys: [Log.size_key] }, { init, update, view, subscriptions: |_| Tea.no_sub() }).with_id("roc-gui.benchmarks.virtual-list")

init : App.Boot -> (Model, Tea.Cmd(Msg))
init = |boot| ({ count: Log.size(App.boot_storage(boot, Log.size_key)), page: Log.first_page, selected: Nothing }, Tea.none())

update : Model, Msg -> (Model, Tea.Cmd(Msg))
update = |model, msg| {
	next = match msg {
		Page(page) => { ..model, page }
		Select(at) => { ..model, selected: At(at) }
		Step(way) => { ..model, selected: Log.step(model.selected, way, model.count) }
	}
	(next, Tea.none())
}

view : Model -> Tea.View(Msg)
view = |{ count, page, selected }|
	Ui.window(
		{ title: "Log", width: 720, height: 560, style: Log.page },
		[
			Ui.row(
				{ style: { align: Center } },
				[
					Ui.button("First", { on_press: Step(First) }),
					Ui.button("Last", { on_press: Step(Last) }),
					Ui.text(Log.total(count), { style: { grow: Bool.True } }),
					Ui.text(Log.words(selected), { style: Log.quiet }),
				],
			),
			Ui.list(
				{
					label: "Entries",
					page: Page({ start: page.start, count }),
					on_window: Handled(|now| Page(now)),
					reveal: match selected {
						Nothing => Nowhere
						At(at) => Row(at)
					},
					style: Log.frame,
				},
				Log.places(page, count).map(|at| entry(at, selected == At(at))),
			),
			Ui.shortcut([Input.plain("ArrowUp").with_alt()], Step(Up)),
			Ui.shortcut([Input.plain("ArrowDown").with_alt()], Step(Down)),
		],
	)

entry : U64, Bool -> Tea.View(Msg)
entry = |at, selected|
	Ui.row(
		{ key: Key(at.to_str()), style: Log.row(selected) },
		[
			Ui.text(Log.time(at), { style: Log.clock }),
			Ui.text(Log.name(at), {}),
			Ui.text(Log.message(at), { style: Log.said }),
			Ui.button("Select", { label: "Select ${Log.name(at)}", on_press: Select(at), style: Log.small }),
		],
	)
