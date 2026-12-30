import engine.Engine as Upstream
import engine.EngineHost
import Boot as HostBoot
import Effect
import Environment
import GivenInternal
import Program as HostProgram
import ProgramCore
import ServiceWire

## What macOS asks of the running app, and commands that end it.
App := [].{

	## A macOS program bound to a runtime driver and its worker catalogue.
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

	## A link or files that a person opened with this app.
	##
	## - `UrlOpened(url)`: a link with one of the `url_schemes` in `macos.json`. Any
	##   website or app can send one with any text. Parse it strictly, and ask the
	##   person before a link deletes, sends or changes something.
	## - `FilesOpened(received)`: files from Finder, the Dock or another app, as a
	##   drop gives them. `refused` counts the folders, the files that cannot be read
	##   or that there was no room for, and every file if the app lacks
	##   `Grants.files`. All of them can be refused, so tell the person.
	## - `NotificationClicked({ tag, button })`: the person clicked a notification of
	##   `Notifications`, or pressed the button of it with this `id`. It can be from an
	##   earlier run or version of the app, so what the tag names can be gone. A press
	##   leaves the person in the app that they use, so say there what they must know.
	## - `Reopened`: the person clicked the app's icon in the Dock or opened the app
	##   again while none of its windows was on the screen or in the Dock. Show one.
	##
	## A link, files and a notification reach an app that hides its windows too. macOS
	## brings the app forward, except for a button, but shows no hidden window. To show one, write `Visible`
	## and send `Focus` with its name in the same turn, and load what it shows after that.
	Event : [UrlOpened(Str), FilesOpened(GivenInternal.Received), NotificationClicked({ tag : Str, button : [Body, Button(Str)] }), Reopened]

	## Subscribe to what macOS asks the app to open. Each request arrives once, in a
	## turn of its own and in the order in which it was made. Only files on a volume
	## that does not answer let later requests pass. Once the app is certain to end,
	## those that still wait are lost. One that started the
	## app comes first, right after the first turn, so the app can still be
	## loading its data. Keep such a request until the data is there.
	##
	## Put one subscription at the root of the app. If there are several, the newest
	## gets each request. Without one, requests wait for the next subscription. The
	## same is true after `Refused`: this subscription was not made, and no request
	## is lost.
	events : () -> Effect.Ask(Event, [Refused])
	events = || EngineHost.make_ask(
		EngineHost.service_request({
			kind: events_kind,
			payload: [],
			handles: [],
			policy: { dispose: Cancel, supersede: Cancel, keep_current: Allow, delivery: Subscription, exclusive: 0 },
			local_refusal: None,
		}),
		read_events_result,
	)

	## Request termination as Command-Q does. An edited window with a close handler
	## holds it, and so does a leave guard.
	quit : () -> Effect.Command
	quit = || ServiceWire.app_command(232)

	## Let a quit go on, or begin one. In the turn of what the person does in a window,
	## it is their answer for this window. Sent later, it answers for nothing. Every window
	## that is still edited and has no answer is asked first.
	continue_quit : () -> Effect.Command
	continue_quit = || ServiceWire.app_command(233)

	## Cancel a held quit. This has no effect when there is no pending quit.
	cancel_quit : () -> Effect.Command
	cancel_quit = || ServiceWire.app_command(231)
}

events_kind : U16
events_kind = 224

events_answer : U16
events_answer = 256

read_events_result : Upstream.Result -> Try(App.Event, [Refused])
read_events_result = |raw| match EngineHost.service_outcome(raw) {
	Ok(Answered({ tag, payload, handles })) if tag == events_answer =>
		match read_event(payload, handles) {
			Ok(event) => Ok(event)
			Err(_) => crash "contract: App.events received a malformed request"
		}
	Ok(Refused) => Err(Refused)
	Ok(_) => crash "contract: App.events received another service's answer"
	Err(_) => crash "contract: a platform request received an unrelated effect result"
}

## A byte for what was asked, then a link's text, the records of the files, or a tag
## with 0 for a click on the notification itself, or 1 and the button.
read_event : List(U8), List(EngineHost.HostHandle) -> Try(App.Event, [Malformed])
read_event = |bytes, handles|
	match bytes.get(0) {
		Ok(1) if handles.is_empty() => {
			(url, end) = ServiceWire.get_str(bytes, 1) ? |_| Malformed
			if (end == bytes.len()) Ok(UrlOpened(url)) else Err(Malformed)
		}
		Ok(2) => {
			received = GivenInternal.decode(bytes.drop_first(1), handles) ? |_| Malformed
			Ok(FilesOpened(received))
		}
		Ok(3) if handles.is_empty() => {
			(tag, end) = ServiceWire.get_str(bytes, 1) ? |_| Malformed
			match bytes.get(end) {
				Ok(0) if end + 1 == bytes.len() => Ok(NotificationClicked({ tag, button: Body }))
				Ok(1) => {
					(id, last) = ServiceWire.get_str(bytes, end + 1) ? |_| Malformed
					if (last == bytes.len()) Ok(NotificationClicked({ tag, button: Button(id) })) else Err(Malformed)
				}
				_ => Err(Malformed)
			}
		}
		Ok(4) if handles.is_empty() and bytes.len() == 1 => Ok(Reopened)
		_ => Err(Malformed)
	}

expect
	match read_event(ServiceWire.put_str([1], "roc-todos://task/42"), []) {
		Ok(UrlOpened(url)) => url == "roc-todos://task/42"
		_ => Bool.False
	}

expect
	match read_event(ServiceWire.put_str([3], "task-4").append(0), []) {
		Ok(NotificationClicked({ tag, button })) => tag == "task-4" and button == Body
		_ => Bool.False
	}

expect
	match read_event(ServiceWire.put_str(ServiceWire.put_str([3], "task-4").append(1), "done"), []) {
		Ok(NotificationClicked({ tag, button })) => tag == "task-4" and button == Button("done")
		_ => Bool.False
	}

expect
	match read_event([4], []) {
		Ok(Reopened) => Bool.True
		_ => Bool.False
	}

expect [[], [0], [3], [5], [4, 0], [1, 9, 0, 0, 0, 65], ServiceWire.put_str([1], "a").append(0), ServiceWire.put_str([3], "a"), ServiceWire.put_str([3], "a").append(1), ServiceWire.put_str([3], "a").concat([0, 0])].all(|bytes| read_event(bytes, []).is_err())

expect
	match read_event([2, 0, 0, 0, 0, 3, 0, 0, 0], []) {
		Ok(FilesOpened({ files: [], folders: [], refused })) => refused == 3
		_ => Bool.False
	}

## Each lifecycle command carries its own kind, an empty handle list and an empty body.
expect {
	[(App.cancel_quit(), 231.U8), (App.quit(), 232), (App.continue_quit(), 233)]
		.all(
			|(command, kind)| {
				view = || Upstream.watch(Upstream.const({}), |_| [Effect.command(command)], Upstream.ignore({}))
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
