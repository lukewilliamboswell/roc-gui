app [grants, main] { pf: platform "../../platform/main.roc" }

import pf.App
import pf.Grants
import pf.Input
import pf.Signals
import pf.SignalsUi as Ui

## The same counter as `counter-tea`, written as a cell that the view follows.
## Both produce the same elements.
grants : Grants.Config
grants = Grants.none

main : App.Program(_)
main = Signals.program_store({}, |_boot| store.with_initial(count, 0), |_boot| view)

Counter := [Counter]

store = Signals.store(Counter.Counter, Signals.cell(0.I64))

count : Signals.Cell(_, I64)
count = store.cells()

change = |step| Signals.handle(|_| [count.update(step)])

view : Signals.Elem(Signals.StoreRoot(_))
view = {
	shown = count.signal()
	Ui.window(
		{ title: Signals.const("Counter"), width: 420, height: 260, style: { bg: 0xf2efe6, fg: 0x1f1c17, padding: 32, gap: 20 } },
		[
			Ui.text(Signals.const("Counter"), { style: { font_size: 15, fg: 0x8c8474 } }),
			Ui.text(shown.map(|n| n.to_str()), { style: { font_size: 64, font_weight: 600 } }),
			Ui.row(
				{ label: Signals.const("Controls"), style: { gap: 12 } },
				[
					Ui.button(Signals.const("−"), { label: Signals.const("Decrease"), on_press: change(|n| n - 1) }),
					Ui.button(Signals.const("Reset"), { on_press: change(|_| 0), enabled: shown.map(|n| n != 0) }),
					Ui.button(Signals.const("+"), { label: Signals.const("Increase"), on_press: change(|n| n + 1) }),
				],
			),
			Ui.shortcut([Input.plain("ArrowUp")], change(|n| n + 1)),
			Ui.shortcut([Input.plain("ArrowDown")], change(|n| n - 1)),
		],
	)
}
