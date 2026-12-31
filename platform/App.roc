import engine.Engine as Upstream
import engine.EngineHost
import Boot as HostBoot
import Effect
import Environment
import GivenInternal
import Program as HostProgram
import ProgramCore
import ServiceWire

## Application program type, boot data queries, and lifecycle commands.
App := [].{

	## A program bound to a runtime driver and its worker task catalog.
	Program(state) : HostProgram.Program(state)

	## Facts decoded for a boot-based first render or an environment result.
	Boot : HostBoot.Facts

	## Values read at boot are declared here; worker tasks are added with `with_workers`.
	ProgramProps : HostBoot.ProgramProps

	## The user's UTC offsets over an inclusive millisecond span.
	Zone : HostBoot.Zone

	## UTC has no transitions and is valid for every I64 wall-clock timestamp.
	utc = HostBoot.utc

	## The boot value of a declared storage key, or `Missing` if it has none.
	boot_storage = HostBoot.boot_storage

	## The session draft read before mount, or `Missing` when that key was absent.
	boot_session = HostBoot.boot_session

	## The value of a declared environment variable at boot.
	boot_env = HostBoot.boot_env

	## The match state of a declared media query.
	boot_media = HostBoot.boot_media

	## A location supplied by the host, or `NoUrl` for the default location.
	boot_url = HostBoot.boot_url

	## Read a fresh sample of the declared boot facts.
	environment = Environment.snapshot

	## Why the host could not provide a fresh environment sample.
	EnvironmentError : Environment.Error

	## Subscribe to changes since boot. Read the initial match with `boot_media`.
	media_changes = Environment.media_changes

	## Check the default page with an empty boot sample at compile time.
	mounts = HostProgram.mounts

	## Request application shutdown, equivalent to closing the window. If a leave
	## guard (`Tea.guard_leave` or `Signals.guard_leave`) is active, the user is
	## prompted first.
	quit : () -> Effect.Command
	quit = || ServiceWire.app_command(232)

	## Exit the application immediately, bypassing any active leave guard.
	continue_quit : () -> Effect.Command
	continue_quit = || ServiceWire.app_command(233)
}

## Each lifecycle command carries its own kind, an empty handle list and an empty body.
expect {
	[(App.quit(), 232.U8), (App.continue_quit(), 233)]
		.all(
			|(command, kind)| {
				view = || Upstream.watch(Upstream.const({}), |_| [Upstream.command(command)], Upstream.ignore({}))
				(_, batch, _) = (HostProgram.driver(ProgramCore.program(view)).init)([])
				frame = [33, kind, 0, 0, 0, 0, 0, 0, 0, 0, 0]
				var $at = 0
				while $at < batch.len() {
					if batch.sublist({ start: $at, len: frame.len() }) == frame {
						return Bool.True
					}
					$at = $at + 1
				}
				Bool.False
			},
		)
}
