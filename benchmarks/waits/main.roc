app [grants, main] { pf: platform "../../platform/main.roc" }

import pf.App
import pf.Grants
import pf.Signals
import pf.SignalsUi
import pf.System
import pf.Tea
import pf.TeaUi as Ui
import pf.Worker

## Reminders that wait for their time while a clock runs and a report is
## computed. Each reminder is a worker job of its own. The jobs that wait hold
## no thread, so 10,000 of them leave the clock and the report alone.
Model : { many : U64, wait_ms : U64, due : U64, rung : U64, lost : U64, clock : [Stopped, Running(U64), Ended], report : [Unasked, Working, Found(U64), Lost], check : [Unchecked, Checking, Checked], ticker : Bool }

Msg : [
	Remind,
	Restart,
	Rang(Try(U64, Worker.Error([WrongContext]))),
	StartClock,
	StopClock,
	ShowTicker(Bool),
	Ticked(Try(Worker.Frame(U64), Worker.StreamError([WrongContext]))),
	Report,
	Reported(Try(U64, Worker.Error(Worker.Never))),
	Check,
	Answered(Try(U64, Worker.Error(Worker.Never))),
	Crash,
	Crashed(Try(U64, Worker.Error(Worker.Never))),
]

grants : Grants.Config
grants = Grants.use([Grants.workers])

main : App.Program(_)
main = Tea.program_boot({ max_inflight: 10_100, storage_keys: [many_key, wait_key] }, { init, update, view, subscriptions }).with_id("roc-gui.benchmarks.waits").with_workers([reminder.registration(), ticks.registration(), report.registration(), check.registration(), broken.registration()])

## Local storage holds how many reminders one press asks for.
many_key : Str
many_key = "reminders"

## Local storage holds how many milliseconds a reminder waits.
wait_key : Str
wait_key = "wait-ms"

reminder : Worker.Task({ number : U64, wait_ms : U64 }, U64, [WrongContext])
reminder = Worker.task({
	name: "roc-gui/waits/reminder",
	run!: |{ number, wait_ms }| {
		System.sleep!(wait_ms)?
		Ok(number)
	},
})

ticks : Worker.StreamTask({}, U64, [WrongContext])
ticks = Worker.stream({
	name: "roc-gui/waits/ticks",
	run!: |{}| Ok(Stream.custom(0.U64, Err(Unknown), |n| Ok((System.sleep!(20).map_ok(|_| n + 1), n + 1)))),
})

## A part of the page written with `Signals`, which has a clock of its own.
TickerStore := [TickerStore]

ticker_store = Signals.store(TickerStore.TickerStore, Signals.cell(0.U64))

ticks_seen : Signals.Cell(_, U64)
ticks_seen = ticker_store.cells()

ticker : Tea.Island({}, {})
ticker = Tea.island_store({
	start: || ticker_store,
	view: || SignalsUi.column(
		{},
		[
			SignalsUi.text(ticks_seen.signal().map(|n| if (n < 5) "The ticker starts" else "The ticker runs"), {}),
			Signals.watch_latest(
				Signals.const({}),
				|_| [ticks.ask({})],
				Signals.react(
					|_, answer| match answer {
						Ok(Updates(numbers)) => [ticks_seen.set(numbers.last() ?? 0)]
						_ => []
					},
				),
			),
		],
	),
	on_props: Signals.handle(|_| []),
})

## Count the primes below a limit, one division at a time.
report : Worker.Task(U64, U64, Worker.Never)
report = Worker.task({
	name: "roc-gui/waits/report",
	run!: |limit| {
		var $count = 0.U64
		var $n = 2.U64
		while $n < limit {
			var $divisor = 2.U64
			while $divisor * $divisor <= $n and $n % $divisor != 0 {
				$divisor = $divisor + 1
			}
			if $divisor * $divisor > $n {
				$count = $count + 1
			}
			$n = $n + 1
		}
		Ok($count)
	},
})

## It answers at once.
check : Worker.Task(U64, U64, Worker.Never)
check = Worker.task({ name: "roc-gui/waits/check", run!: |number| Ok(number) })

broken : Worker.Task(U64, U64, Worker.Never)
broken = Worker.task({
	name: "roc-gui/waits/broken",
	run!: |number| if (number > 0) crash "the report has no page ${number.to_str()}" else Ok(number),
})

init : App.Boot -> (Model, Tea.Cmd(Msg))
init = |boot| ({ many: stored_number(boot, many_key) ?? 10_000, wait_ms: stored_number(boot, wait_key) ?? 5_000, due: 0, rung: 0, lost: 0, clock: Stopped, report: Unasked, check: Unchecked, ticker: Bool.False }, Tea.none())

stored_number : App.Boot, Str -> Try(U64, [Missing, BadNumStr])
stored_number = |boot, key| U64.from_str(App.boot_storage(boot, key)?)

update : Model, Msg -> (Model, Tea.Cmd(Msg))
update = |model, msg| match msg {
	Remind => {
		asks = numbers_below(model.many).map(|number| Tea.send(reminder.ask({ number, wait_ms: model.wait_ms }), |answer| Rang(answer)))
		({ ..model, due: model.many, rung: 0, lost: 0 }, Tea.batch(asks))
	}
	# Each reminder has a key, so asking again takes the place of the last time.
	Restart => {
		asks = numbers_below(model.many).map(|number| Tea.latest("reminder ${number.to_str()}", reminder.ask({ number, wait_ms: model.wait_ms }), |answer| Rang(answer)))
		({ ..model, due: model.many, rung: 0, lost: 0 }, Tea.batch(asks))
	}
	Rang(Ok(_)) => ({ ..model, rung: model.rung + 1 }, Tea.none())
	Rang(Err(_)) => ({ ..model, lost: model.lost + 1 }, Tea.none())
	StartClock => ({ ..model, clock: Running(0) }, Tea.none())
	ShowTicker(shown) => ({ ..model, ticker: shown }, Tea.none())
	StopClock => ({ ..model, clock: Stopped }, Tea.none())
	Ticked(Ok(Updates(numbers))) => ({ ..model, clock: Running(numbers.last() ?? 0) }, Tea.none())
	Ticked(_) => ({ ..model, clock: Ended }, Tea.none())
	Report => ({ ..model, report: Working }, Tea.send(report.ask(100_000_000), |answer| Reported(answer)))
	Reported(Ok(count)) => ({ ..model, report: Found(count) }, Tea.none())
	Reported(Err(_)) => ({ ..model, report: Lost }, Tea.none())
	# One check for each reminder, and each only after the answer to the last. So
	# every answer has a turn of its own.
	Check => ({ ..model, check: Checking }, Tea.send(check.ask(model.many), |answer| Answered(answer)))
	Answered(Ok(left)) if left > 1 => (model, Tea.send(check.ask(left - 1), |answer| Answered(answer)))
	Answered(_) => ({ ..model, check: Checked }, Tea.none())
	Crash => (model, Tea.send(broken.ask(7), |answer| Crashed(answer)))
	Crashed(Err(Lost(AppCrash))) => ({ ..model, report: Lost }, Tea.none())
	Crashed(_) => (model, Tea.none())
}

numbers_below : U64 -> List(U64)
numbers_below = |count| {
	var $all = List.with_capacity(count)
	for n in (0.U64).until(count) {
		$all = $all.append(n)
	}
	$all
}

subscriptions : Model -> Tea.Sub(Msg)
subscriptions = |model| match model.clock {
	Running(_) => Tea.sub("clock", ticks.ask({}), |answer| Ticked(answer))
	_ => Tea.no_sub()
}

view : Model -> Tea.View(Msg)
view = |model| {
	clock = match model.clock {
		Stopped => "The clock is stopped"
		Running(n) => if (n < 20) "The clock starts" else "The clock runs"
		Ended => "The clock has failed"
	}
	found = match model.report {
		Unasked => "No report"
		Working => "Counting primes"
		Found(count) => "${count.to_str()} primes"
		Lost => "The report was lost"
	}
	checked = match model.check {
		Unchecked => "Nothing is checked"
		Checking => "Checking the reminders"
		Checked => "The reminders are checked"
	}
	reminders = if model.rung + model.lost < model.due {
		"${model.due.to_str()} reminders wait"
	} else if model.lost > 0 {
		"${model.lost.to_str()} reminders were lost"
	} else if model.due == 0 {
		"No reminders"
	} else {
		"All reminders rang"
	}
	Ui.window(
		{ title: "Reminders", width: 760, height: 420, style: { bg: 0xf2efe6, fg: 0x1f1c17, padding: 32, gap: 20 } },
		[
			Ui.text(reminders, { style: { font_size: 24, font_weight: 600 } }),
			Ui.text(clock, {}),
			Ui.text(found, {}),
			Ui.text(checked, {}),
			Ui.row(
				{ label: "Work", style: { gap: 12 } },
				[
					Ui.button("Remind", { on_press: Remind }),
					Ui.button("Restart", { on_press: Restart }),
					Ui.button("Check", { on_press: Check }),
					Ui.button("Start clock", { on_press: StartClock }),
					Ui.button("Stop clock", { on_press: StopClock }),
					Ui.button("Report", { on_press: Report }),
					Ui.button("Broken report", { on_press: Crash }),
				],
			),
			if model.ticker {
				Ui.button("Hide the ticker", { on_press: ShowTicker(Bool.False) })
			} else {
				Ui.button("Show the ticker", { on_press: ShowTicker(Bool.True) })
			},
		].concat(if (model.ticker) [Tea.island({ key: "ticker", props: {}, mount: ticker, on_emit: |{}| StopClock })] else []),
	)
}
