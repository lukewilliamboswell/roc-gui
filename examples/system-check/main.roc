app [grants, main] { pf: platform "../../platform/main.roc" }

import pf.Cmd
import pf.Grants
import pf.Tcp
import pf.Tea
import pf.TeaUi as Ui
import pf.Worker

## The services that Linux and macOS alone offer: connections and commands.
## Elsewhere this application stops at the start and says so.
Msg : [Said(Str), Connect, Run]

## The port of the discard service, which few machines run.
service_port : U16
service_port = 9

echo : Str
echo = "/bin/echo"

grants : Grants.Config
grants = Grants.use([
	Grants.workers,
	Grants.tcp({ endpoints: [Exact("localhost", service_port)] }),
	Grants.cmd({ programs: [echo] }),
])

main : Tea.Program(Str, Msg)
main = Tea.program({ init, update, view }).with_workers([connect.registration(), run.registration()])

connect : Worker.Task({}, Str, Worker.Never)
connect = Worker.task({
	name: "roc-gui/system-check/connect",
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

run : Worker.Task({}, Str, Worker.Never)
run = Worker.task({
	name: "roc-gui/system-check/run",
	run!: |{}| Ok(
		match Cmd.new(echo).args(["a", "word"]).output!() {
			Ok({ exit: Exited(0), stdout, .. }) => "It said ${Str.from_utf8_lossy(stdout).trim()}"
			Ok(_) => "The program failed"
			Err(problem) => "The program did not run: ${Str.inspect(problem)}"
		},
	),
})

init : () -> (Str, Tea.Cmd(Msg))
init = || ("Nothing yet", Tea.none())

update : Str, Msg -> (Str, Tea.Cmd(Msg))
update = |said, msg| {
	job = |request| (said, Tea.latest("job", request, |answer| Said(answer ?? "The job broke")))
	match msg {
		Said(now) => (now, Tea.none())
		Connect => job(connect.ask({}))
		Run => job(run.ask({}))
	}
}

view : Str -> Tea.View(Msg)
view = |said|
	Ui.window(
		{ title: "System check", width: 560, height: 200, style: { bg: 0xf2efe6, fg: 0x1f1c17, padding: 32, gap: 20 } },
		[
			Ui.text(said, { style: { font_size: 20 } }),
			Ui.row({ label: "Jobs", style: { gap: 12 } }, [Ui.button("Connect", { on_press: Connect }), Ui.button("Run a program", { on_press: Run })]),
		],
	)
