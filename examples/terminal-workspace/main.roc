app [grants, main] { pf: platform "../../platform/main.roc" }

import pf.App
import pf.Effect
import pf.Grants
import pf.Input
import pf.Signals exposing [Signal]
import pf.SignalsUi as Ui
import pf.Style
import Look
import Screen
import Shell

## Two terminals side by side. Each runs one command line at a time in the
## system's shell, which can start whatever the person can.
grants : Grants.Config
grants = Grants.use([Grants.cmd({ programs: [Shell.path] }), Grants.workers])

main : App.Program(_)
main = Signals.program_store({ env_vars: ["HOME"] }, start, |_boot| view).with_workers([Shell.run.registration()])

Window := [Window]

Pane(st) : {
	typed : Signals.Cell(st, Str),
	job : Signals.Cell(st, [Idle, Running({ line : Str, cwd : Str })]),
	screen : Signals.Cell(st, Screen.Lines),
	cwd : Signals.Cell(st, Str),

	## The lines that ran, newest last, and how far back the arrows went.
	past : Signals.Cell(st, List(Str)),
	back : Signals.Cell(st, U64),
	wanted : Signals.Cell(st, Str),
	follows : Signals.Cell(st, Bool),

	## The rows that the list has. New output puts it at the newest ones at once.
	## Asked by the list, they would come when others are the newest already.
	window : Signals.Cell(st, [Newest, At(Input.Window)]),
}

pane_cells = || {
	typed: Signals.cell(""),
	job: Signals.cell(Idle),
	screen: Signals.cell(Screen.empty),
	cwd: Signals.cell("/"),
	past: Signals.cell([]),
	back: Signals.cell(0),
	wanted: Signals.cell(""),
	follows: Signals.cell(Bool.True),
	window: Signals.cell(Newest),
}.Signals.Cells

store = Signals.store(
	Window.Window,
	{
		one: pane_cells(),
		two: pane_cells(),

		## The terminal that the keys are for.
		active: Signals.cell(One),
		second: Signals.cell({ size: 480, collapsed: Bool.True }),
		commands: Signals.outbox_cell({}),
	}.Signals.Cells,
)

Which : [One, Two]

cells : {
	one : Pane(_),
	two : Pane(_),
	active : Signals.Cell(_, Which),
	second : Signals.Cell(_, Input.Resize),
	commands : Signals.OutboxCell(_, Effect.Command),
}
cells = store.cells()

start = |boot| {
	home = App.boot_env(boot, "HOME") ?? "/"
	store
		.with_initial(cells.one.cwd, home)
		.with_initial(cells.two.cwd, home)
		.sending([
			cells.commands.sent_by(Signals.on_post(|command| [Signals.command(command)], Signals.ignore({}))),
		])
}

say = |text| Signals.const(text)

of : Which -> Pane(_)
of = |which| match which {
	One => cells.one
	Two => cells.two
}

name : Which -> Str
name = |which| match which {
	One => "Terminal 1"
	Two => "Terminal 2"
}

## All that a key needs to know of a terminal.
reading = |pane| {
	typed: pane.typed.signal(),
	job: pane.job.signal(),
	cwd: pane.cwd.signal(),
	past: pane.past.signal(),
	back: pane.back.signal(),
}.Signal

run = |which, { typed, job, cwd, past, .. }| {
	pane = of(which)
	line = typed.trim()
	if job != Idle or line.is_empty() {
		[]
	} else {
		remembered = if (past.last() == Ok(line)) past else past.append(line).take_last(200)
		ready = [pane.typed.set(""), pane.back.set(0), pane.past.set(remembered), pane.wanted.set("")]
		ready.concat(
			if line == "clear" {
				[pane.screen.set(Screen.empty), pane.window.set(Newest)]
			} else {
				[pane.screen.update(|screen| Screen.add(screen, [{ kind: Asked, text: line }])), pane.job.set(Running({ line, cwd }))]
			},
		)
	}
}

stop = |which, { job, .. }| if job == Idle {
	[]
} else {
	pane = of(which)
	[pane.job.set(Idle), pane.screen.update(|screen| Screen.add(screen, [{ kind: Ended, text: "Stopped." }])), cells.commands.post(Focus(name(which)))]
}

## Bring back a line that ran before, `by` steps from the one shown.
recall = |which, { past, back, .. }, by| {
	pane = of(which)
	at = match by {
		Older => (back + 1).min(past.len())
		Newer => if (back == 0) 0 else back - 1
	}
	line = if (at == 0) "" else past.get(past.len() - at) ?? ""
	if (at == back) [] else [pane.back.set(at), pane.typed.set(line), cells.commands.post(Focus(name(which)))]
}

## A key acts on the terminal that was used last.
on_active = |act| Signals.handle_by(
	{ active: cells.active.signal(), one: reading(cells.one), two: reading(cells.two) }.Signal,
	|{ active, one, two }, _| match active {
		One => act(One, one)
		Two => act(Two, two)
	},
)

go_to = |which| {
	shown = match which {
		One => []
		Two => [cells.second.update(|now| { ..now, collapsed: Bool.False })]
	}
	shown.concat([cells.active.set(which), cells.commands.post(Focus(name(which)))])
}

view : Signals.Elem(Signals.StoreRoot(_))
view =
	Ui.window(
		{ title: say("Terminal Workspace"), width: 1100, height: 700, style: { gap: 0 } },
		[
			follow_job(One),
			follow_job(Two),
			Signals.watch_latest(say("start"), |_| [Signals.command(Focus(name(One)))], Signals.ignore({})),
			Ui.split(
				{
					label: say("Terminals"),
					pane: Second,
					size: cells.second.signal().map(|{ size, .. }| size),
					min: 300,
					max: 800,
					collapsible: Bool.True,
					collapsed: cells.second.signal().map(|{ collapsed, .. }| collapsed),
					on_resize: Signals.handle(|now| [cells.second.set(now)]),
					style: { grow: Bool.True },
				},
				terminal(One),
				terminal(Two),
			),
			Ui.shortcut([Input.plain("Escape")], on_active(stop)),
			Ui.shortcut([Input.plain("ArrowUp")], on_active(|which, now| recall(which, now, Older))),
			Ui.shortcut([Input.plain("ArrowDown")], on_active(|which, now| recall(which, now, Newer))),
			Ui.shortcut([Input.primary("l")], on_active(|which, _| clear(which))),
			Ui.shortcut([Input.primary("f")], on_active(|which, _| [cells.commands.post(Focus("find ${name(which)}"))])),
			Ui.shortcut([Input.primary("1")], Signals.does(go_to(One))),
			Ui.shortcut([Input.primary("2")], Signals.does(go_to(Two))),
		],
	)

clear = |which| {
	pane = of(which)
	[pane.screen.set(Screen.empty), pane.window.set(Newest), cells.commands.post(Focus(name(which)))]
}

## The job of a terminal. It stops when the terminal has another one or none.
follow_job = |which| {
	pane = of(which)
	add = |lines| pane.screen.update(|screen| Screen.add(screen, lines))
	Signals.watch_latest(
		pane.job.signal(),
		|job| match job {
			Running(asked) => [Shell.run.ask(asked)]
			Idle => []
		},
		Signals.react_by(
			pane.follows.signal(),
			|follows, _, frame| match frame {
				Ok(Updates(pieces)) => pieces.fold(
					if (follows) [pane.window.set(Newest)] else [],
					|writes, piece| writes.concat(
						match piece {
							Lines(lines) => [add(lines.map(|text| { kind: Said, text }))]
							Over({ end, cwd }) => {
								words = ending(end)
								[pane.cwd.set(cwd)].concat(if (words.is_empty()) [] else [add([{ kind: Ended, text: words }])])
							}
						},
					),
				)
				Ok(Ended) => [pane.job.set(Idle)]
				Err(NotStarted(NoFolder)) => [pane.job.set(Idle), pane.cwd.set("/"), add([{ kind: Wrong, text: "The folder is not there any more. This terminal is in / now." }])]
				Err(NotStarted(NoShell(words))) => [pane.job.set(Idle), add([{ kind: Wrong, text: words }])]
				Err(_) => [pane.job.set(Idle), add([{ kind: Wrong, text: "The command ended early." }])]
			},
		),
	)
}

ending : Shell.End -> Str
ending = |end| match end {
	Status(0) => ""
	Status(code) => "Ended with status ${code.to_str()}."
	Signal(code) => "Ended by signal ${code.to_str()}."
}

shown = |pane| { screen: pane.screen.signal(), wanted: pane.wanted.signal(), window: pane.window.signal() }.Signal.map(|{ screen, wanted, window }| Screen.page(screen, wanted, window))

terminal = |which| {
	pane = of(which)
	is_running = pane.job.signal().map(|job| job != Idle)
	Ui.column(
		{ label: say(name(which)), style: { gap: 0, width: Fill, height: Fill, grow: Bool.True } },
		[
			Ui.row(
				{ label: say("Tools of ${name(which)}"), style: { padding: 8, padding_left: Px(14), align: Center, bg: Look.side, border_bottom: Px(1), border_color: Look.line } },
				[
					Ui.text(pane.cwd.signal(), { tooltip: pane.cwd.signal(), style: { font_face: Monospace, font_size: 13, grow: Bool.True, width: Px(0), text_overflow: Ellipsis } }),
					Ui.text(is_running.map(|yes| if (yes) "Running…" else ""), { style: Look.note }),
					Ui.text_field(
						pane.wanted.signal(),
						{ label: say("Find in ${name(which)}"), placeholder: say("Find"), ref: say("find ${name(which)}"), on_input: Signals.handle(|wanted| [pane.wanted.set(wanted), pane.window.set(Newest), cells.active.set(which)]), style: { width: Px(120) } },
					),
					Ui.checkbox(say("Follow"), { label: say("Follow the output of ${name(which)}"), checked: pane.follows.signal(), on_change: Signals.handle(|yes| [pane.follows.set(yes)]), tooltip: say("Go to the newest line when one comes") }),
				].concat(
					match which {
						One => [
							Ui.button(
								cells.second.signal().map(|{ collapsed, .. }| if (collapsed) "Split" else "Unsplit"),
								{ tooltip: say("The second terminal goes on when it is hidden"), on_press: Signals.handle_by(cells.second.signal(), |{ size, collapsed }, _| if (collapsed) go_to(Two) else [cells.second.set({ size, collapsed: Bool.True })].concat(go_to(One))) },
							),
						]
						Two => []
					},
				),
			),
			Ui.list(
				{
					label: say("Output of ${name(which)}"),
					page: shown(pane).map(|{ start: from, count, .. }| Page({ start: from, count })),
					on_window: Handled(Signals.handle(|window| [pane.window.set(At(window))])),
					row_height: 21,
					reveal: { page: shown(pane), follows: pane.follows.signal() }.Signal.map(|{ page, follows }| if (follows and page.count > 0) Row(page.count - 1) else Nowhere),
					style: { grow: Bool.True, gap: 0, padding: 10 },
				},
				[
					Signals.each(
						shown(pane).map(|{ rows, .. }| Signals.Rows.distinct(rows, |{ number, .. }| number.to_str())),
						|row| Ui.text(
							row.item().map(|{ line, .. }| if (line.kind == Asked) "$ ${line.text}" else line.text),
							{ restyle: Follows(row.item().map(|{ line, .. }| face(line.kind))) },
						),
					),
				],
			),
			Ui.row(
				{ style: { padding: 8, align: Center, bg: Look.side, border_top: Px(1), border_color: Look.line } },
				[
					Ui.text_field(
						pane.typed.signal(),
						{
							label: say("Command for ${name(which)}"),
							placeholder: is_running.map(|yes| if (yes) "The next command, for when this one has ended" else "Type a command"),
							ref: say(name(which)),
							on_input: Signals.handle(|typed| [pane.typed.set(typed), pane.back.set(0), cells.active.set(which)]),
							on_submit: Handled(Signals.handle_by(reading(pane), |now, _| run(which, now).append(cells.active.set(which)))),
							style: { grow: Bool.True, font_face: Monospace },
						},
					),
					Ui.button(
						is_running.map(|yes| if (yes) "Stop" else "Run"),
						{
							label: is_running.map(|yes| if (yes) "Stop ${name(which)}" else "Run in ${name(which)}"),
							tooltip: is_running.map(|yes| if (yes) "Escape" else "Enter"),
							on_press: Signals.handle_by(reading(pane), |now, _| (if (now.job == Idle) run(which, now) else stop(which, now)).append(cells.active.set(which))),
							style: { width: Px(70), justify: Center },
						},
					),
				],
			),
		],
	)
}

face : _ -> Style.Style
face = |kind| {
	fg = match kind {
		Asked => Look.accent
		Said => Look.ink
		Ended => Look.quiet
		Wrong => Look.bad
	}
	{ fg, font_face: Monospace, font_size: 13 }
}
