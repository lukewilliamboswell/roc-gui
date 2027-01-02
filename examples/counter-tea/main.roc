app [grants, main] { pf: platform "../../platform/main.roc" }

import pf.Grants
import pf.Input
import pf.Tea
import pf.TeaUi as Ui

## The same counter as `counter-signals`, written as a model, messages and an
## update. Both produce the same elements.
Model : I64

Msg : [Increment, Decrement, Reset]

grants : Grants.Config
grants = Grants.none

main : Tea.Program(Model, Msg)
main = Tea.program({ init, update, view })

init : () -> (Model, Tea.Cmd(Msg))
init = || (0, Tea.none())

update : Model, Msg -> (Model, Tea.Cmd(Msg))
update = |count, msg| {
	next = match msg {
		Increment => count + 1
		Decrement => count - 1
		Reset => 0
	}
	(next, Tea.none())
}

view : Model -> Tea.View(Msg)
view = |count|
	Ui.window(
		{ title: "Counter", width: 420, height: 260, style: { bg: 0xf2efe6, fg: 0x1f1c17, padding: 32, gap: 20 } },
		[
			Ui.text("Counter", { style: { font_size: 15, fg: 0x8c8474 } }),
			Ui.text(count.to_str(), { style: { font_size: 64, font_weight: 600 } }),
			Ui.row(
				{ label: "Controls", style: { gap: 12 } },
				[
					Ui.button("−", { label: "Decrease", on_press: Decrement }),
					Ui.button("Reset", { on_press: Reset, enabled: count != 0 }),
					Ui.button("+", { label: "Increase", on_press: Increment }),
				],
			),
			Ui.shortcut([Input.plain("ArrowUp")], Increment),
			Ui.shortcut([Input.plain("ArrowDown")], Decrement),
		],
	)
