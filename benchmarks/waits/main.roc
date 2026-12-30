app [grants, main] { pf: platform "../../platform/main.roc" }

import pf.App
import pf.Grants
import pf.System
import pf.Tea
import pf.TeaUi as Ui
import pf.Worker

## Reminders that wait for their time while a clock runs and a report is
## computed. Each reminder is a worker job of its own. The jobs that wait hold
## no thread, so 10,000 of them leave the clock and the report alone.
Model : { due : U64, rung : U64, lost : U64, clock : [Stopped, Running(U64), Ended], report : [Unasked, Working, Found(U64), Lost] }

Msg : [
	Remind(U64),
	Rang(Try(U64, Worker.Error([WrongContext]))),
	StartClock,
	StopClock,
	Ticked(Try(Worker.Frame(U64), Worker.StreamError([WrongContext]))),
	Report,
	Reported(Try(U64, Worker.Error(Worker.Never))),
	Forget,
	Crash,
	Crashed(Try(U64, Worker.Error(Worker.Never))),
]

grants : Grants.Config
grants = Grants.use([Grants.workers])

main : App.Program(_)
main = Tea.program_boot({ max_inflight: 10_100 }, { init, update, view, subscriptions }).with_workers([reminder.registration(), ticks.registration(), report.registration(), broken.registration()])

## How long a reminder waits.
delay_ms : U64
delay_ms = 3_000

reminder : Worker.Task(U64, U64, [WrongContext])
reminder = Worker.task({
	name: "roc-gui/waits/reminder",
	run!: |number| {
		System.sleep!(delay_ms)?
		Ok(number)
	},
})

ticks : Worker.StreamTask({}, U64, [WrongContext])
ticks = Worker.stream({
	name: "roc-gui/waits/ticks",
	run!: |{}| Ok(Stream.custom(0.U64, Err(Unknown), |n| Ok((System.sleep!(20).map_ok(|_| n + 1), n + 1)))),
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

broken : Worker.Task(U64, U64, Worker.Never)
broken = Worker.task({
	name: "roc-gui/waits/broken",
	run!: |number| if (number > 0) crash "the report has no page ${number.to_str()}" else Ok(number),
})

init : App.Boot -> (Model, Tea.Cmd(Msg))
init = |_| ({ due: 0, rung: 0, lost: 0, clock: Stopped, report: Unasked }, Tea.none())

update : Model, Msg -> (Model, Tea.Cmd(Msg))
update = |model, msg| match msg {
	Remind(count) => {
		asks = reminders_up_to(count).map(|n| Tea.latest("reminder ${n.to_str()}", reminder.ask(n), |answer| Rang(answer)))
		({ ..model, due: count, rung: 0, lost: 0 }, Tea.batch(asks))
	}
	Rang(Ok(_)) => ({ ..model, rung: model.rung + 1 }, Tea.none())
	Rang(Err(_)) => ({ ..model, lost: model.lost + 1 }, Tea.none())
	Forget => ({ ..model, due: 0 }, Tea.batch(reminders_up_to(model.due).map(|n| Tea.cancel("reminder ${n.to_str()}"))))
	StartClock => ({ ..model, clock: Running(0) }, Tea.none())
	StopClock => ({ ..model, clock: Stopped }, Tea.none())
	Ticked(Ok(Updates(numbers))) => ({ ..model, clock: Running(numbers.last() ?? 0) }, Tea.none())
	Ticked(_) => ({ ..model, clock: Ended }, Tea.none())
	Report => ({ ..model, report: Working }, Tea.send(report.ask(6_000_000), |answer| Reported(answer)))
	Reported(Ok(count)) => ({ ..model, report: Found(count) }, Tea.none())
	Reported(Err(_)) => ({ ..model, report: Lost }, Tea.none())
	Crash => (model, Tea.send(broken.ask(7), |answer| Crashed(answer)))
	Crashed(Err(Lost(AppCrash))) => ({ ..model, report: Lost }, Tea.none())
	Crashed(_) => (model, Tea.none())
}

reminders_up_to : U64 -> List(U64)
reminders_up_to = |count| {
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
	reminders = if model.rung + model.lost < model.due {
		"${model.due.to_str()} reminders wait"
	} else {
		"${model.rung.to_str()} reminders rang, ${model.lost.to_str()} were lost"
	}
	Ui.window(
		{ title: "Reminders", width: 520, height: 320, style: { bg: 0xf2efe6, fg: 0x1f1c17, padding: 32, gap: 20 } },
		[
			Ui.text(reminders, { style: { font_size: 24, font_weight: 600 } }),
			Ui.text(clock, {}),
			Ui.text(found, {}),
			Ui.row(
				{ label: "Reminders", style: { gap: 12 } },
				[
					Ui.button("16", { label: "Remind 16 times", on_press: Remind(16) }),
					Ui.button("256", { label: "Remind 256 times", on_press: Remind(256) }),
					Ui.button("10,000", { label: "Remind 10,000 times", on_press: Remind(10_000) }),
					Ui.button("Forget", { on_press: Forget }),
				],
			),
			Ui.row(
				{ label: "Work", style: { gap: 12 } },
				[
					Ui.button("Start clock", { on_press: StartClock }),
					Ui.button("Stop clock", { on_press: StopClock }),
					Ui.button("Report", { on_press: Report }),
					Ui.button("Broken report", { on_press: Crash }),
				],
			),
		],
	)
}
