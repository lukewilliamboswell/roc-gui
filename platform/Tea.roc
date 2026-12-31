import App
import Effect
import Program as HostProgram
import TeaRuntime
import Wire

## The Elm Architecture (TEA) for native macOS apps.
##
## A TEA program holds an immutable `model`, handles events in `update`, returns
## a declarative `View(msg)` tree built with `TeaUi`, and declares side effects
## as `Cmd(msg)` values and ongoing streams as `Sub(msg)` values. It compiles
## to the same `Program.Program` and Protocol 28 host stream as `Signals`, so
## both frontends share `libhost.a`, `Look`, `Effect`, and all platform services.
Tea := [].{

	## A macOS program driven by the TEA runtime.
	Program(model, msg) : HostProgram.Program(TeaRuntime.State(model, msg))

	## A declarative virtual view tree producing messages of type `msg`.
	View(msg) : TeaRuntime.VNode(msg)

	## A side-effect command returned by `init` or `update`.
	Cmd(msg) : TeaRuntime.Cmd(msg)

	## An ongoing subscription or leave guard returned by `subscriptions`.
	Sub(msg) : TeaRuntime.Sub(msg)

	## Non-final transfer progress delivered by `send_with_progress` / `latest_with_progress`.
	ProgressInfo : TeaRuntime.ProgressInfo

	## A typed Signals-inside-TEA island whose props and emitted messages use `Wire.Sendable`.
	Island(props, emit) : TeaRuntime.Island(props, emit)

	## Low-level raw-byte island mount function.
	IslandMount : TeaRuntime.IslandMount

	## A type-erased live Signals-inside-TEA island runner.
	IslandRunner : TeaRuntime.IslandRunner

	## Optional progress interval and callbacks for `send_with_progress` and `latest_with_progress`.
	ProgressProps(a, e, msg) := {
		every_ms : U32 ?? 100,
		on_progress : ProgressInfo -> msg,
		on_result : Try(a, e) -> msg,
	}

	## Build a basic TEA program with no boot declarations and no subscriptions.
	program : {
		init : () -> (model, Cmd(msg)),
		update : model, msg -> (model, Cmd(msg)),
		view : model -> View(msg),
	} -> Program(model, msg)
	program = |spec| TeaRuntime.program({
		props: {},
		init: |_| (spec.init)(),
		update: spec.update,
		view: spec.view,
		subscriptions: |_| TeaRuntime.no_sub(),
	})

	## Build a TEA program with ongoing subscriptions.
	program_with : {
		init : () -> (model, Cmd(msg)),
		update : model, msg -> (model, Cmd(msg)),
		view : model -> View(msg),
		subscriptions : model -> Sub(msg),
	} -> Program(model, msg)
	program_with = |spec| TeaRuntime.program({
		props: {},
		init: |_| (spec.init)(),
		update: spec.update,
		view: spec.view,
		subscriptions: spec.subscriptions,
	})

	## Build a TEA program with declared boot facts, environment snapshot validation,
	## and ongoing subscriptions.
	program_boot : App.ProgramProps,
	{
		init : App.Boot -> (model, Cmd(msg)),
		update : model, msg -> (model, Cmd(msg)),
		view : model -> View(msg),
		subscriptions : model -> Sub(msg),
	} -> Program(model, msg)
	program_boot = |props, spec| TeaRuntime.program({
		props,
		init: spec.init,
		update: spec.update,
		view: spec.view,
		subscriptions: spec.subscriptions,
	})

	# --- Commands ---

	## A command that performs no work.
	none : () -> Cmd(msg)
	none = TeaRuntime.none

	## Combine multiple commands to execute in order.
	batch : List(Cmd(msg)) -> Cmd(msg)
	batch = TeaRuntime.batch

	## Send a typed platform request and deliver its answer to `to_msg`.
	send : Effect.Ask(a, e), (Try(a, e) -> msg) -> Cmd(msg)
	send = TeaRuntime.send

	## Send a typed platform request with non-final transfer progress reporting.
	send_with_progress : Effect.Ask(a, e), ProgressProps(a, e, msg) -> Cmd(msg)
	send_with_progress = |ask, ProgressProps.({ every_ms, on_progress, on_result })|
		TeaRuntime.send_with_progress(ask, { every_ms, on_progress, on_result })

	## Send a keyed request, cancelling any previous in-flight request with the same key.
	latest : Str, Effect.Ask(a, e), (Try(a, e) -> msg) -> Cmd(msg)
	latest = TeaRuntime.latest

	## Send a keyed request with progress reporting, cancelling any prior request with the same key.
	latest_with_progress : Str, Effect.Ask(a, e), ProgressProps(a, e, msg) -> Cmd(msg)
	latest_with_progress = |key, ask, ProgressProps.({ every_ms, on_progress, on_result })|
		TeaRuntime.latest_with_progress(key, ask, { every_ms, on_progress, on_result })

	## Cancel any live request issued with `latest` or `latest_with_progress` under `key`.
	cancel : Str -> Cmd(msg)
	cancel = TeaRuntime.cancel

	## Execute a fire-and-forget platform or focus/scroll command.
	exec : Effect.Command -> Cmd(msg)
	exec = TeaRuntime.exec

	## Move keyboard focus to the element whose `ref` is `name`. The names inside an
	## [island] are its own, so this doesn't reach them, and neither do `blur`
	## and `select_text`. Let the island do it: give it a prop that changes, and
	## run `Focus` inside when it does.
	focus : Str -> Cmd(msg)
	focus = |name| TeaRuntime.exec(Focus(name))

	## Remove keyboard focus from the element carrying `focus_name = Named(name)`.
	blur : Str -> Cmd(msg)
	blur = |name| TeaRuntime.exec(Blur(name))

	## Select all text in the element carrying `focus_name = Named(name)`.
	select_text : Str -> Cmd(msg)
	select_text = |name| TeaRuntime.exec(SelectText(name))

	## Transform the message type produced by a command.
	map_cmd : Cmd(a), (a -> b) -> Cmd(b)
	map_cmd = TeaRuntime.map_cmd

	# --- Subscriptions ---

	## An empty subscription.
	no_sub : () -> Sub(msg)
	no_sub = TeaRuntime.no_sub

	## Combine multiple subscriptions.
	subs : List(Sub(msg)) -> Sub(msg)
	subs = TeaRuntime.subs

	## Subscribe to a keyed platform request stream (`Clock.interval`, `App.events`, `App.media_changes`).
	##
	## The request is made once, when `subscriptions` first returns the key. If it
	## ends, fails or is refused, `to_msg` hears so once and nothing is asked for
	## again while the program returns the same key and request. To try again,
	## change the request, or leave the key out for a turn.
	sub : Str, Effect.Ask(a, e), (Try(a, e) -> msg) -> Sub(msg)
	sub = TeaRuntime.listen

	## Alias for [subs].
	sub_many : List(Sub(msg)) -> Sub(msg)
	sub_many = TeaRuntime.subs

	## Guard against leaving the app or closing the window while `True`.
	guard_leave : Bool -> Sub(msg)
	guard_leave = TeaRuntime.guard_leave

	## Transform the message type produced by a subscription.
	map_sub : Sub(a), (a -> b) -> Sub(b)
	map_sub = TeaRuntime.map_sub

	# --- Views & Signals-inside-TEA islands ---

	## Splice zero or more sibling views directly into their parent element without a wrapper view.
	fragment : List(View(msg)) -> View(msg)
	fragment = TeaRuntime.fragment

	## Give a view a key among its siblings, so that it stays the same one when they
	## move, come or go. It works for every view, `lazy` too. A `fragment` of
	## several views gets a column to move in.
	keyed : Str, View(msg) -> View(msg)
	keyed = TeaRuntime.keyed

	## Memoize a subtree under `key`. When the previous mounted node at the same
	## slot is `lazy` with an equal key, the thunk is skipped and 0 bytes are emitted.
	## This key says when to make the view again. What it is among its siblings is
	## said by `keyed`: `Tea.keyed(id, Tea.lazy(content, || row))`.
	lazy : Str, (() -> View(msg)) -> View(msg)
	lazy = TeaRuntime.lazy

	## Transform the message type carried by a view tree.
	map_view : View(a), (a -> b) -> View(b)
	map_view = TeaRuntime.map_view

	## The options of [island]. `grow` makes it take the space that is left. Without
	## it, an island is as large as what it shows.
	IslandProps(props, emit, msg) : TeaRuntime.IslandProps(props, emit, msg)

	## Embed a live Signals-inside-TEA island mounted inside a container node.
	## Props and emitted messages are encoded and decoded automatically via `Wire.Sendable`.
	island : IslandProps(props, emit, msg) -> View(msg)
		where [props.Wire.Sendable, emit.Wire.Sendable]
	island = TeaRuntime.island

	## Build an ingress-enabled [Island] from a Signals `Store`, `Elem` view,
	## and props handler without exposing `engine.EngineHost`.
	island_store = TeaRuntime.island_store

	## Wrap a standard `Program.Program` (such as `Signals.program_store`) as a zero-prop [Island].
	island_from_program = TeaRuntime.island_from_program

	## Service command kind intercepted by `StreamRemap` for Signals-to-TEA island messages.
	island_emit_kind : U16
	island_emit_kind = TeaRuntime.island_emit_kind

	## Emit a typed `Wire.Sendable` message from inside a Signals island back to its parent TEA program's `on_emit` handler.
	emit_to_tea : emit -> Effect.Command
		where [emit.Wire.Sendable]
	emit_to_tea = TeaRuntime.emit_to_tea
}
