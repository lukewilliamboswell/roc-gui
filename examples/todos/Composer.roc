import pf.Color
import pf.Signals exposing [Signal]
import pf.SignalsUi as Ui
import pf.Tea
import Todos

## The field for new todos, a Signals island in the Tea application. What a
## person types stays here until Enter, so a keystroke costs the same however
## many todos the application shows.
Composer := [Composer].{

	## How many todos are open, which the field's hint tells, and how often the
	## application asked for the keyboard to be here.
	Props : { open : U64, asked : U64 }

	Said : [Add(List(Str))]

	mount : Tea.Island(Props, Said)
	mount = Tea.island_store({
		start: || store.sending([cells.said.sent_by(Signals.on_post(|said| [Signals.command(Tea.emit_to_tea(said))], Signals.ignore({})))]),
		view: || view,
		on_props: Signals.handle(|{ open, asked }| [cells.open.set(open), cells.asked.set(asked)]),
	})
}

store = Signals.store(
	Composer.Composer,
	{
		line: Signals.cell(""),
		open: Signals.cell(0.U64),
		asked: Signals.cell(0.U64),
		said: Signals.outbox_cell({}),
	}.Signals.Cells,
)

cells : { line : Signals.Cell(_, Str), open : Signals.Cell(_, U64), asked : Signals.Cell(_, U64), said : Signals.OutboxCell(_, Composer.Said) }
cells = store.cells()

say = |text| Signals.const(text)

view : Signals.Elem(Signals.StoreRoot(_))
view =
	Ui.column(
		{ label: say("New"), style: { gap: 6 } },
		[
			Ui.text_field(
				cells.line.signal(),
				{
					label: say("New todo"),
					placeholder: say("What needs doing?"),
					ref: say("new-todo"),
					on_input: Signals.handle(|line| [cells.line.set(line)]),
					on_submit: Handled(
						Signals.handle_by(
							cells.line.signal(),
							|line, _| match Todos.texts_in(line) {
								[] => []
								texts => [cells.said.post(Add(texts)), cells.line.set("")]
							},
						),
					),
				},
			),
			Signals.watch_latest(cells.asked.signal(), |_| [Signals.command(Focus("new-todo"))], Signals.ignore({})),
			Ui.text(
				{ line: cells.line.signal(), open: cells.open.signal() }.Signal.map(|{ line, open }| hint(Todos.texts_in(line).len(), open)),
				{ style: { font_size: 12, fg: Color.adaptive(0x6c6c72, 0x98989f) } },
			),
		],
	)

hint : U64, U64 -> Str
hint = |new, open| match new {
	0 => if (open == 0) "All done. Commas separate several todos." else "${open.to_str()} open. Commas separate several todos."
	1 => "Enter adds it"
	_ => "Enter adds ${new.to_str()} todos"
}

expect hint(3, 0) == "Enter adds 3 todos"
