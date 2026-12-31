app [grants, main] { pf: platform "../../platform/main.roc" }

import pf.Cmd
import pf.Grants
import pf.Tcp
import pf.Tea
import pf.TeaUi as Ui
import pf.Worker

## Whether a service answers on this machine, and which system it runs on. A
## worker job opens the connection and another runs a program, so the page never
## waits for either.
Model : { service : Str, system : Str }

Msg : [
	CheckService,
	ServiceChecked(Try(Str, Worker.Error(Worker.Never))),
	AskSystem,
	SystemAsked(Try(Str, Worker.Error(Worker.Never))),
]

## The port of the discard service, which few machines run.
service_port : U16
service_port = 9

uname : Str
uname = "/bin/uname"

grants : Grants.Config
grants = Grants.use([
	Grants.workers,
	Grants.tcp({ endpoints: [Exact("localhost", service_port)] }),
	Grants.cmd({ programs: [uname] }),
])

main : Tea.Program(Model, Msg)
main = Tea.program({ init, update, view }).with_workers([check.registration(), ask.registration()])

check : Worker.Task({}, Str, Worker.Never)
check = Worker.task({
	name: "roc-gui/service-check/check",
	run!: |{}| Ok(
		match Tcp.connect!({ host: "localhost", port: service_port }) {
			Ok(connection) => {
				_ = connection.close!()
				"The service answers"
			}
			Err(Refused) => "Nothing listens on the port"
			Err(problem) => "The check failed: ${Str.inspect(problem)}"
		},
	),
})

ask : Worker.Task({}, Str, Worker.Never)
ask = Worker.task({
	name: "roc-gui/service-check/ask",
	run!: |{}| Ok(
		match Cmd.new(uname).args(["-s"]).output!() {
			Ok({ exit: Exited(0), stdout, .. }) => Str.from_utf8_lossy(stdout).trim()
			Ok(_) => "The program failed"
			Err(problem) => "The program did not run: ${Str.inspect(problem)}"
		},
	),
})

init : () -> (Model, Tea.Cmd(Msg))
init = || ({ service: "Not checked", system: "Not asked" }, Tea.none())

update : Model, Msg -> (Model, Tea.Cmd(Msg))
update = |model, msg| match msg {
	CheckService => ({ ..model, service: "Checking" }, Tea.latest("service", check.ask({}), |answer| ServiceChecked(answer)))
	ServiceChecked(answer) => ({ ..model, service: answer ?? "The check broke" }, Tea.none())
	AskSystem => ({ ..model, system: "Asking" }, Tea.latest("system", ask.ask({}), |answer| SystemAsked(answer)))
	SystemAsked(answer) => ({ ..model, system: answer ?? "The question broke" }, Tea.none())
}

view : Model -> Tea.View(Msg)
view = |model|
	Ui.window(
		{ title: "Service check", width: 460, height: 240, style: { bg: 0xf2efe6, fg: 0x1f1c17, padding: 32, gap: 20 } },
		[
			Ui.text(model.service, { style: { font_size: 20 } }),
			Ui.text(model.system, { style: { font_size: 20 } }),
			Ui.row(
				{ label: "Checks", style: { gap: 12 } },
				[
					Ui.button("Check the service", { on_press: CheckService }),
					Ui.button("Ask the system", { on_press: AskSystem }),
				],
			),
		],
	)
