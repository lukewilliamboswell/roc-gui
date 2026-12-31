import App
import Effect
import Program as HostProgram
import TeaRuntime
import Wire

## The Elm architecture, called Tea here, for apps on the desktop and in a browser.
##
## A Tea program holds an immutable `model`, handles events in `update`, returns
## a declarative `View(msg)` tree built with `TeaUi`, and declares side effects
## as `Cmd(msg)` values and ongoing streams as `Sub(msg)` values. It compiles
## to the same kind of program as `Signals`, so both have one vocabulary and the
## same services.
Tea := [].{

	## What an application gives as its `main`.
	Program(model, msg) : HostProgram.Program(TeaRuntime.State(model, msg))

	## What the window shows, made anew after each message and compared with what
	## was there. Its events are messages of type `msg`.
	View(msg) : TeaRuntime.VNode(msg)

	## What the program does besides changing its model: `init` and `update` return
	## one.
	Cmd(msg) : TeaRuntime.Cmd(msg)

	## What the program listens to while its model says so: `subscriptions` returns
	## it.
	Sub(msg) : TeaRuntime.Sub(msg)

	## Non-final transfer progress delivered by `send_with_progress` / `latest_with_progress`.
	ProgressInfo : TeaRuntime.ProgressInfo

	## A part of a view that is written with `Signals`. It is given `props`, and
	## tells the program around it `emit`.
	Island(props, emit) : TeaRuntime.Island(props, emit)

	## Optional progress interval and callbacks for `send_with_progress` and `latest_with_progress`.
	ProgressProps(a, e, msg) := {
		every_ms : U32 ?? 100,
		on_progress : ProgressInfo -> msg,
		on_result : Try(a, e) -> msg,
	}

	## Build a program of a model, messages and a view.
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

	## Build a program with subscriptions.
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

	## Build a program that declares what it reads at its start, such as keys of the
	## storage, and gets that in `init`.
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

	## Ask for something, and turn its answer into a message.
	send : Effect.Ask(a, e), (Try(a, e) -> msg) -> Cmd(msg)
	send = TeaRuntime.send

	## Ask for something that says how far it is, such as an HTTP request.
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

	## Run a command that has no answer.
	exec : Effect.Command -> Cmd(msg)
	exec = TeaRuntime.exec

	## Move keyboard focus to the element whose `ref` is `name`. The names inside an
	## [island] are its own, so this doesn't reach them, and neither do `blur`
	## and `select_text`. Let the island do it: give it a prop that changes, and
	## run `Focus` inside when it does.
	focus : Str -> Cmd(msg)
	focus = |name| TeaRuntime.exec(Focus(name))

	## Remove keyboard focus from the element whose `ref` is `name`.
	blur : Str -> Cmd(msg)
	blur = |name| TeaRuntime.exec(Blur(name))

	## Select all text in the element whose `ref` is `name`.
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
	## Starts when `subscriptions` first returns the key. If the stream ends,
	## fails, or is refused, `to_msg` receives the outcome once and the
	## subscription does not restart while the same key and request remain
	## active. Change the request or omit the key for one turn to retry.
	sub : Str, Effect.Ask(a, e), (Try(a, e) -> msg) -> Sub(msg)
	sub = TeaRuntime.listen

	## Guard against leaving the app or closing the window while `True`.
	guard_leave : Bool -> Sub(msg)
	guard_leave = TeaRuntime.guard_leave

	## Transform the message type produced by a subscription.
	map_sub : Sub(a), (a -> b) -> Sub(b)
	map_sub = TeaRuntime.map_sub

	# --- Views and islands ---

	## Several views, or none, that go into the view around them as they are.
	fragment : List(View(msg)) -> View(msg)
	fragment = TeaRuntime.fragment

	## Give a view a key among its siblings, so that it stays the same one when they
	## move, come or go. It works for every view, `lazy` too. A `fragment` of
	## several views gets a column to move in.
	keyed : Str, View(msg) -> View(msg)
	keyed = TeaRuntime.keyed

	## A part of the view that is made again only when `key` is another than before.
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

	## Put an island in the view. It is an element of its own, which stays the same one
	## while its `key` does.
	island : IslandProps(props, emit, msg) -> View(msg)
		where [props.Wire.Sendable, emit.Wire.Sendable]
	island = TeaRuntime.island

	## Build an island backed by a `Signals` store. `on_props` runs on mount and
	## whenever the parent passes updated props.
	island_store = TeaRuntime.island_store

	## Embed a standalone `Signals` program (such as `Signals.program_store`) as
	## a prop-free island.
	island_from_program = TeaRuntime.island_from_program

	## Emit a typed message from inside an island to the parent's `on_emit`
	## handler. Run this as a normal `Effect.Command`.
	emit_to_tea : emit -> Effect.Command
		where [emit.Wire.Sendable]
	emit_to_tea = TeaRuntime.emit_to_tea
}
