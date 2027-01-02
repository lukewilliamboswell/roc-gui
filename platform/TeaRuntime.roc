import engine.Engine
import engine.EngineHost
import engine.EngineMarkup
import Boot
import Clock
import Effect
import Environment
import FileInternal
import FileWire
import Format
import GivenInternal
import IdIndex
import Input
import Layout
import Program
import ServiceWire
import StreamRemap
import Wire
import WorkerRuntime

## Elm-Architecture (TEA) runtime and wire VDOM differ.
## Produces the same command stream as the Signals engine, so the host treats
## both frontends identically.
# Originated from roc-native-macos `e8f4e650cf00` and maintained here.
TeaRuntime := [].{

	protocol_version : U32
	protocol_version = 28

	## Service command kind intercepted by `StreamRemap` for Signals-to-TEA island messages.
	island_emit_kind : U16
	island_emit_kind = 65000

	## One element attribute.
	Attr : { name : Str, value : Str }

	## One Protocol 28 dynamic property (`PROP` opcode 21).
	Prop : { id : U8, value : Str }

	## Transfer progress delivered on non-final tag-26 frames.
	ProgressInfo : { done : U64, total : [Known(U64), Unknown] }

	## Typed event handler attached to a TEA element listener.
	Handler(msg) : [
		Tap(msg),
		Click(Input.Click -> msg),
		Text(Str -> msg),
		Bool(Bool -> msg),
		Key(Input.Key -> msg),
		Size(Layout.Size -> msg),
		Files(GivenInternal.Received -> msg),
		Pointer(Input.Pointer -> msg),
	]

	## One event listener declaration on an element node.
	Listener(msg) : {
		event : Str,
		kind : U8,
		policies : U32,
		handler : Handler(msg),
	}

	## Optional focus/scroll reference name tracked in `focus_map` for `REF` commands.
	FocusName : [Unnamed, Named(Str)]

	## One step of a mounted Signals-inside-TEA island.
	IslandStep : {
		next : IslandRunner,
		bytes : List(U8),
		emitted : List(List(U8)),
	}

	## Type-erased runner for a live embedded `roc-signals` island.
	IslandRunner :: {
		push_props : List(U8) -> IslandStep,
		event : U32, U32, List(U8) -> IslandStep,
		handles : U32, U32, List(U8), List(Box(U64)) -> IslandStep,
		answer : U64, List(U8), List(Box(U64)) -> IslandStep,
		close : () -> List(U8),
		guards : Bool,
	}

	## Mount function for an embedded Signals-inside-TEA island.
	IslandMount : StreamRemap.Offsets, List(U8) -> IslandStep

	## Phantom-typed handle to a Signals-inside-TEA island whose props and emitted
	## messages are encoded automatically via `Wire.Sendable` (`encoder_for` / `parser_for`).
	Island(props, emit) :: IslandMount

	## Element properties passed to [elem].
	ElemProps(msg) : {
		tag : Str,
		key : [NoKey, Key(Str)],
		attrs : List(Attr),
		props : List(Prop),
		listeners : List(Listener(msg)),
		focus_name : FocusName,
		children : List(VNode(msg)),
	}

	## When a subtree is made again: each time, or when the word changes.
	Memo : [Always, While(Str)]

	## Declarative virtual node tree produced by a TEA `view`.
	VNode(msg) :: [
		Elem(ElemProps(msg)),
		Text(Str),
		Empty,
		Fragment(List(VNode(msg))),
		Lazy({ key : [NoKey, Key(Str)], memo : Memo, thunk : () -> VNode(msg) }),
		Island({ key : Str, grow : Bool, props : List(U8), mount : IslandMount, on_emit : List(U8) -> msg }),
	]

	## Side-effect command returned from `init` or `update`.
	Cmd(msg) :: [
		None,
		Batch(List(Cmd(msg))),
		Send(SendReq(msg)),
		Cancel(Str),
		Exec(Effect.Command),

		## Tell the host to stop a request that the runtime has forgotten already.
		Stop(U64),
	]

	## Ongoing subscription declared by `subscriptions`.
	Sub(msg) :: [
		NoSub,
		Subs(List(Sub(msg))),
		Listen(SubReq(msg)),
		GuardLeave(Bool),
	]

	## Opaque-friendly runtime state owned by the host between turns.
	## `model` sits behind `Box` so Roc 0.1.0 `--specialize=no` does not copy
	## lists/dicts/tables inside `model` during `update` (`UPSTREAM_COMPILER_BUGS.md`).
	State(model, msg) : {
		model : Box(model),
		mounted : Mounted,
		node_ids : NodeIds,
		next_handler_id : U32,
		next_req_id : U64,
		island_ids : IslandIds,
		handlers : IdIndex(Handler(msg)),
		focus_map : FocusNames,
		islands : IdIndex(LiveIsland(msg)),
		pending_island_bytes : List(U8),
		active_subs : List(ActiveSub(msg)),
		pending_fx : Requests(msg),
		queued_cmds : List(Cmd(msg)),
		guard : Guard,
		guarding : U64,
		dirty : Bool,
		counters : Counters,
	}

	## Internal specification passed to [runner].
	ProgramSpec(model, msg) : {
		props : Boot.ProgramProps,
		init : Boot.Facts -> (model, Cmd(msg)),
		update : model, msg -> (model, Cmd(msg)),
		view : model -> VNode(msg),
		subscriptions : model -> Sub(msg),
	}

	## Build an element virtual node.
	elem : ElemProps(msg) -> VNode(msg)
	elem = |props| VNode.Elem(props)

	## Build a text virtual node.
	text : Str -> VNode(msg)
	text = |content| VNode.Text(content)

	## Build an empty placeholder node (Protocol 28 `COMMENT` node).
	empty : () -> VNode(msg)
	empty = || VNode.Empty

	## Splice zero or more sibling nodes directly into their parent element without a wrapper view.
	fragment : List(VNode(msg)) -> VNode(msg)
	fragment = |items| VNode.Fragment(items)

	## Attach a stable sibling diff key to any node, without adding a wrapper view.
	## Only a fragment of several nodes gets one, a column, to move as one node.
	keyed : Str, VNode(msg) -> VNode(msg)
	keyed = |key, vnode| match vnode {
		VNode.Elem(props) => VNode.Elem({ ..props, key: Key(key) })
		VNode.Island(cfg) => VNode.Island({ ..cfg, key })
		VNode.Lazy(cfg) => VNode.Lazy({ ..cfg, key: Key(key) })
		other => VNode.Lazy({ key: Key(key), memo: Always, thunk: || other })
	}

	## Build a memoized subtree keyed by `key`. When the previous mounted node at
	## the same slot is `Lazy` with an equal key, the thunk is skipped and 0 bytes are emitted.
	lazy : Str, (() -> VNode(msg)) -> VNode(msg)
	lazy = |key, thunk| VNode.Lazy({ key: NoKey, memo: While(key), thunk })

	## Embed a live Signals-inside-TEA island with typed `Wire.Sendable` props and emitted messages.
	IslandProps(props, emit, msg) := {
		key : Str,
		props : props,
		mount : Island(props, emit),
		on_emit : emit -> msg,

		## Take the space that is left along the container's layout axis. Without
		## it the island is as large as what it shows.
		grow : Bool ?? Bool.False,
	}
	island : IslandProps(props, emit, msg) -> VNode(msg)
		where [props.Wire.Sendable, emit.Wire.Sendable]
	island = |{ key, props, mount: Island.(raw_mount), on_emit, grow }| {
		encoded = encode_island_value("Tea.island", props, AsGiven)
		VNode.Island({
			key,
			grow,
			props: encoded,
			mount: raw_mount,
			on_emit: |bytes| on_emit(decode_island_emit(bytes)),
		})
	}

	## Low-level raw-byte island embedder (prefer typed [island] with [island_store]).
	island_raw : { key : Str, props : List(U8), mount : IslandMount, on_emit : List(U8) -> msg } -> VNode(msg)
	island_raw = |{ key, props, mount, on_emit }| VNode.Island({ key, grow: Bool.False, props, mount, on_emit })

	## Emit a typed `Wire.Sendable` message from inside a Signals island back to its parent TEA program.
	emit_to_tea : emit -> Effect.Command
		where [emit.Wire.Sendable]
	emit_to_tea = |value| {
		payload = encode_island_value("Tea.emit_to_tea", value, AsGiven)
		EngineHost.service_command({ kind: TeaRuntime.island_emit_kind, payload, handles: [] })
	}

	## Build an ingress-enabled typed [Island] from a Signals `Store`, `Elem` view,
	## and props handler. Props and emitted messages use `Wire.Sendable` (`encoder_for` / `parser_for`).
	island_store : {
		start : () -> Engine.Store(Engine.Stored(tag, st), h),
		view : () -> Engine.Elem(Engine.StoreRoot(Engine.Stored(tag, st))),
		on_props : Engine.HandlerOf(Engine.StoreRoot(Engine.Stored(tag, st)), props),
	} -> Island(props, emit)
		where [props.Wire.Sendable, emit.Wire.Sendable]
	island_store = |{ start, view, on_props }| {
		raw = EngineHost.program_raw_store({}, |_| { start: start(), view: view() })
		prog = EngineHost.with_root_ingress(
			raw,
			{
				expect_initial: Bool.False,
				decode: |_, bytes, _handles|
					FileWire.decode_with_held(bytes, [])
						.map_err(|err| "Tea.island_store: failed to decode props: ${Str.inspect(err)}"),
				handler: on_props,
			},
		)
		Island.(TeaRuntime.island_from_engine(prog))
	}

	## Wrap an `Engine.Program` (with or without `EngineHost.with_root_ingress`) as an [IslandMount].
	island_from_engine : Engine.Program(st) -> IslandMount
	island_from_engine = |prog| {
		driver = EngineHost.driver(prog)
		|offsets, initial_props| {
			(s0, raw0, _) = (driver.init)([])
			r0 = unwrap_remap(StreamRemap.remap(StreamRemap.empty(), offsets, raw0))
			if initial_props.is_empty() {
				{
					next: wrap_engine_island(driver, s0, offsets, r0.state),
					bytes: r0.bytes,
					emitted: r0.emitted,
				}
			} else {
				(s1, raw1, _) = (driver.ingress)(s0, [], [], 1, initial_props, [])
				r1 = unwrap_remap(StreamRemap.remap(r0.state, offsets, raw1))
				{
					next: wrap_engine_island(driver, s1, offsets, r1.state),
					bytes: merge_batches(r0.bytes, r1.bytes),
					emitted: r0.emitted.concat(r1.emitted),
				}
			}
		}
	}

	## Wrap a standard `Program.Program` (such as `Signals.program_store`) as a zero-prop [Island].
	## Standard `Program.Driver` values do not carry an ingress entry point, so prop pushes are no-ops.
	island_from_program : Program.Program(st) -> Island({}, {})
	island_from_program = |prog| {
		driver = Program.driver(prog)
		Island.(
			|offsets, _initial_props| {
				(s0, raw0, _) = (driver.init)([])
				r0 = unwrap_remap(StreamRemap.remap(StreamRemap.empty(), offsets, raw0))
				{
					next: wrap_host_island(driver, s0, offsets, r0.state),
					bytes: r0.bytes,
					emitted: r0.emitted,
				}
			},
		)
	}

	## Transform the message type carried by a virtual node tree.
	map_view : VNode(a), (a -> b) -> VNode(b)
	map_view = |vnode, f| match vnode {
		VNode.Text(s) => VNode.Text(s)
		VNode.Empty => VNode.Empty
		VNode.Fragment(items) => VNode.Fragment(items.map(|child| map_view(child, f)))
		VNode.Lazy({ key, memo, thunk }) => VNode.Lazy({ key, memo, thunk: || map_view(thunk(), f) })
		VNode.Island({ key, grow, props, mount, on_emit }) => VNode.Island({ key, grow, props, mount, on_emit: |bytes| f(on_emit(bytes)) })
		VNode.Elem({ tag, key, attrs, props, listeners, focus_name, children }) =>
			VNode.Elem({
				tag,
				key,
				attrs,
				props,
				listeners: listeners.map(|l| { event: l.event, kind: l.kind, policies: l.policies, handler: map_handler(l.handler, f) }),
				focus_name,
				children: children.map(|child| map_view(child, f)),
			})
	}

	## No-op command.
	none : () -> Cmd(msg)
	none = || Cmd.None

	## Batch multiple commands in order.
	batch : List(Cmd(msg)) -> Cmd(msg)
	batch = |cmds| match cmds {
		[] => Cmd.None
		[single] => single
		_ => Cmd.Batch(cmds)
	}

	## Send a typed platform request and map its result to a message.
	send : Effect.Ask(a, e), (Try(a, e) -> msg) -> Cmd(msg)
	send = |ask, to_msg| make_send_cmd(NoKey, ask, 0, NoProgress, to_msg)

	## Send a typed platform request with non-final transfer progress callbacks.
	send_with_progress : Effect.Ask(a, e), { every_ms : U32, on_progress : ProgressInfo -> msg, on_result : Try(a, e) -> msg } -> Cmd(msg)
	send_with_progress = |ask, cfg| make_send_cmd(NoKey, ask, clamp_progress_ms(cfg.every_ms), OnProgress(cfg.on_progress), cfg.on_result)

	## Send a keyed request, cancelling any previous in-flight request with the same key.
	latest : Str, Effect.Ask(a, e), (Try(a, e) -> msg) -> Cmd(msg)
	latest = |key, ask, to_msg| make_send_cmd(Key(key), ask, 0, NoProgress, to_msg)

	## Send a keyed request with non-final transfer progress callbacks, cancelling any prior request with the same key.
	latest_with_progress : Str, Effect.Ask(a, e), { every_ms : U32, on_progress : ProgressInfo -> msg, on_result : Try(a, e) -> msg } -> Cmd(msg)
	latest_with_progress = |key, ask, cfg| make_send_cmd(Key(key), ask, clamp_progress_ms(cfg.every_ms), OnProgress(cfg.on_progress), cfg.on_result)

	## Cancel any live request started with [latest] / [latest_with_progress] under `key`.
	cancel : Str -> Cmd(msg)
	cancel = |key| Cmd.Cancel(key)

	## Execute a fire-and-forget platform or focus/scroll command.
	exec : Effect.Command -> Cmd(msg)
	exec = |cmd| Cmd.Exec(cmd)

	## Transform the message type carried by a command.
	map_cmd : Cmd(a), (a -> b) -> Cmd(b)
	map_cmd = |cmd, f| match cmd {
		Cmd.None => Cmd.None
		Cmd.Batch(items) => Cmd.Batch(items.map(|c| map_cmd(c, f)))
		Cmd.Cancel(key) => Cmd.Cancel(key)
		Cmd.Exec(c) => Cmd.Exec(c)
		Cmd.Stop(req_id) => Cmd.Stop(req_id)
		Cmd.Send(req) => Cmd.Send({
			key: req.key,
			kind: req.kind,
			data: req.data,
			progress_ms: req.progress_ms,
			on_progress: match req.on_progress {
				NoProgress => NoProgress
				OnProgress(g) => OnProgress(|info| f(g(info)))
			},
			on_result: |outcome| (req.on_result)(outcome).map_ok(f),
			local_again: match req.local_again {
				NoAgain => NoAgain
				RunAgain(run) => RunAgain(|| run().map_ok(f))
			},
		})
	}

	## Empty subscription set.
	no_sub : () -> Sub(msg)
	no_sub = || Sub.NoSub

	## Combine multiple subscriptions.
	subs : List(Sub(msg)) -> Sub(msg)
	subs = |items| match items {
		[] => Sub.NoSub
		[single] => single
		_ => Sub.Subs(items)
	}

	## Subscribe to a keyed platform request stream (`Clock.interval`, `App.events`, `App.media_changes`, etc.).
	listen : Str, Effect.Ask(a, e), (Try(a, e) -> msg) -> Sub(msg)
	listen = |key, ask, to_msg| {
		{ request, read } = EngineHost.unwrap_ask(ask)
		match request {
			ServiceRequest(req) =>
				Sub.Listen({
					key,
					data: EngineHost.service_request_data(req),
					on_result: |outcome| Ok(to_msg(read(EngineHost.service_result(outcome)))),
					local_again: NoAgain,
				})
			Self =>
				Sub.Listen({
					key,
					data: {
						kind: 0,
						payload: [],
						handles: [],
						policy: { dispose: Cancel, supersede: Cancel, keep_current: Allow, delivery: Subscription, exclusive: 0 },
						local_refusal: None,
					},
					on_result: |_| Err(Ignore),
					local_again: RunAgain(|| Ok(to_msg(read(Now)))),
				})
			_ => crash "contract: Tea subscription requires a request Ask, not a Command"
		}
	}

	## Guard against leaving the app/window while `True`.
	guard_leave : Bool -> Sub(msg)
	guard_leave = |on| Sub.GuardLeave(on)

	## Transform the message type carried by a subscription.
	map_sub : Sub(a), (a -> b) -> Sub(b)
	map_sub = |sub, f| match sub {
		Sub.NoSub => Sub.NoSub
		Sub.GuardLeave(on) => Sub.GuardLeave(on)
		Sub.Subs(items) => Sub.Subs(items.map(|s| map_sub(s, f)))
		Sub.Listen(req) => Sub.Listen({
			key: req.key,
			data: req.data,
			on_result: |outcome| (req.on_result)(outcome).map_ok(f),
			local_again: match req.local_again {
				NoAgain => NoAgain
				RunAgain(run) => RunAgain(|| run().map_ok(f))
			},
		})
	}

	## Construct a host-ready `Program.Program` from a TEA specification.
	program : ProgramSpec(model, msg) -> Program.Program(State(model, msg))
	program = |spec| {
		checked = validate_props(spec.props)
		Program.with_driver_builder(
			build_drivers(spec, checked, []),
			|worker_names| build_drivers(spec, checked, worker_names),
		)
	}

	## Construct a Protocol 28 declaration byte block for sections `[2, 6, 10, 11, 12, 14]`.
	encode_declarations : Boot.ProgramProps -> List(U8)
	encode_declarations = |props| {
		checked = validate_props(props)
		checked.decl_bytes
	}
}

# --- Internal types ---

SendReq(msg) : {
	key : [NoKey, Key(Str)],
	kind : [ReqKind, CmdKind(Effect.Command), AgainKind],
	data : EngineHost.ServiceRequestData,
	progress_ms : U32,
	on_progress : [NoProgress, OnProgress(TeaRuntime.ProgressInfo -> msg)],
	on_result : EngineHost.ServiceOutcome -> Try(msg, [Ignore]),
	local_again : [NoAgain, RunAgain(() -> Try(msg, [Ignore]))],
}

SubReq(msg) : {
	key : Str,
	data : EngineHost.ServiceRequestData,
	on_result : EngineHost.ServiceOutcome -> Try(msg, [Ignore]),
	local_again : [NoAgain, RunAgain(() -> Try(msg, [Ignore]))],
}

MountedListener : {
	event : Str,
	kind : U8,
	policies : U32,
	handler_id : U32,
}

Mounted :: [
	MElem(
		{
			id : U32,
			tag : Str,
			key : [NoKey, Key(Str)],
			attrs : List(TeaRuntime.Attr),
			props : List(TeaRuntime.Prop),
			listeners : List(MountedListener),
			focus_name : TeaRuntime.FocusName,
			children : List(Mounted),
		},
	),
	MText({ id : U32, text : Str }),
	MEmpty({ id : U32 }),
	MLazy({ key : [NoKey, Key(Str)], memo : TeaRuntime.Memo, inner : Mounted }),
	MIsland({ id : U32, slot : U32, key : Str, grow : Bool, props : List(U8) }),
]

LiveIsland(msg) : {
	number : U64,
	offsets : StreamRemap.Offsets,
	runner : TeaRuntime.IslandRunner,
	on_emit : List(U8) -> msg,
}

## A subscription that the program declares. It is asked for once, when the
## program starts to declare it, and again only when it declares another kind or
## input under the key, or stops and declares it anew. One that has ended, that
## the host refused or that failed is `Settled`: it stays quiet for as long as it
## is declared, as a `watch_latest` of an equal value does in `Signals`.
ActiveSub(msg) : {
	key : Str,
	request : [Open(U64), Settled],
	kind : U16,
	handles : List(U64),
	payload : List(U8),
	on_result : EngineHost.ServiceOutcome -> Try(msg, [Ignore]),
}

PendingFx(msg) : {
	latest_key : [NoKey, Key(Str)],
	delivery : [OneShot, Parts, Subscription, OneShotWithProgress],
	on_progress : [NoProgress, OnProgress(TeaRuntime.ProgressInfo -> msg)],
	on_result : EngineHost.ServiceOutcome -> Try(msg, [Ignore]),
}

## The requests that wait for an answer, by their ids, and the ids of those that
## `latest` started, by a hash of their keys. Keys that share a hash share a list.
Requests(msg) : {
	open : IdIndex(Box(PendingFx(msg))),
	keyed : IdIndex(List({ key : Str, req_id : U64 })),
}

Counters : {
	moves : U64,
	removes : U64,
	elems : U64,
	attrs : U64,
	textnodes : U64,
	listens : U64,
	settexts : U64,
	turns : U64,
	fx_issued : U64,
	fx_delivered : U64,
	fx_cancelled : U64,
	fx_progress : U64,
	service_cmds : U64,
	props : U64,
	guards : U64,
	comments : U64,
}

CheckedProps : {
	media : List(Str),
	max_inflight : U64,
	decl_bytes : List(U8),
	snapshot_declarations : List(U8),
}

Encoder : {
	bytes : List(U8),
	counters : Counters,
}

## Monomorphic diff/mount metadata kept separate from both `msg`-typed state and
## the growing command `List(U8)`. Passing the command `List(U8)` directly as its
## own argument/return keeps Roc 0.1.0's borrow inference from borrowing the record
## and copying the command buffer at every mounted node.
DiffTx : {
	counters : Counters,
	node_ids : NodeIds,
	next_handler_id : U32,
	island_ids : IslandIds,
	focus_map : FocusNames,
	island_bytes : List(U8),
	has_emitted : Bool,
	media : List(Str),
	worker_names : List(Str),
}

## The handlers in a turn. A view gives a new handler to each listener that it
## has, changed or not. Those are kept in a list, and go into the index together
## when the turn is done.
Handlers(msg) : {
	index : IdIndex(TeaRuntime.Handler(msg)),
	renewed : List({ key : U64, value : TeaRuntime.Handler(msg) }),
}

MsgCtx(msg) : {
	handlers : Handlers(msg),
	islands : IdIndex(LiveIsland(msg)),
	emitted_msgs : List(msg),

	## How many islands want the window's guard.
	guarding : U64,
}

# TODO(generic-record-write)
spare_box : Box(U8)
spare_box = Box.box(0)

TurnMsgs(msg) : [One(msg), Many(List(msg))]

# --- Namespace constants for embedded islands ---
# TEA owns node IDs [1, island_node_stride) and req IDs [1, island_req_stride).
# Each island slot s >= 1 owns [s * stride, (s + 1) * stride).

island_node_stride : U32
island_node_stride = 1_048_576

island_tpl_stride : U32
island_tpl_stride = 65_536

island_ref_stride : U32
island_ref_stride = 1_048_576

island_req_stride : U64
island_req_stride = 1_000_000_000

## The ids for nodes. One that was removed gives its id to a later one, so an
## application can go on for as long as it likes. An event that comes late for the
## removed one finds no handler, because the ids of handlers are not given again.
NodeIds : { next : U32, free : List(U32) }

take_node_id : NodeIds -> (U32, NodeIds)
take_node_id = |{ next, free }| match free.last() {
	Ok(id) => (id, { next, free: free.drop_last(1) })
	Err(ListWasEmpty) =>
		if next < island_node_stride {
			(next, { next: next + 1, free })
		} else {
			crash "resource_limit: the view has more than ${(island_node_stride - 1).to_str()} nodes"
		}
}

## The numbers of islands. The rest of a number over `island_slots` is the
## island's slot, which says what ids its nodes, templates and names have. Its
## requests and deferred tasks have ids after the whole number. An island that is
## removed gives its slot to a later one under another number, so an answer that
## comes late finds no request. The slot that was free for longest is used first.
IslandIds : { next : U64, free : List(U64) }

## The last slot has the node that the host's own records come to.
island_slots : U64
island_slots = 4096

island_slot : U64 -> U64
island_slot = |number| number % island_slots

take_island_id : IslandIds -> (U64, IslandIds)
take_island_id = |{ next, free }|
	if next < island_slots - 1 {
		(next, { next: next + 1, free })
	} else match free.first() {
		Ok(number) => (number, { next, free: free.drop_first(1) })
		Err(ListWasEmpty) => crash "resource_limit: the view has more than ${(island_slots - 2).to_str()} islands"
	}

# --- Driver construction & Boot/Environment declarations ---

validate_props : Boot.ProgramProps -> CheckedProps
validate_props = |props| {
	if props.zone_days > 7305 {
		crash "contract: ProgramProps.zone_days must be at most 7305"
	}
	media = match Boot.media_catalogue(props.media) {
		Ok(queries) => queries
		Err(err) => crash Boot.format_media_catalogue_error(err)
	}
	decl_bytes = []
		|> put_decl_section(2, encode_str_list(props.storage_keys))
		|> put_decl_section(6, encode_str_list(media))
		|> put_decl_section(10, [props.zone_days.to_u8_wrap(), props.zone_days.shr_zf_wrap(8).to_u8_wrap()])
		|> put_decl_section(11, encode_str_list(props.session_keys))
		|> put_decl_section(12, encode_str_list(props.env_vars))
		|> put_decl_section(14, [0])
	{
		media,
		max_inflight: props.max_inflight,
		decl_bytes,
		snapshot_declarations: Environment.snapshot_declarations(props),
	}
}

build_drivers : TeaRuntime.ProgramSpec(model, msg), CheckedProps, List(Str) -> (Program.Driver(TeaRuntime.State(model, msg)), Program.HostDriver(TeaRuntime.State(model, msg)))
build_drivers = |spec, checked, worker_names| {
	driver : Program.Driver(TeaRuntime.State(model, msg))
	driver = {
		version: TeaRuntime.protocol_version,
		keys: || checked.decl_bytes,
		init: |boot_bytes| run_init(spec, checked, worker_names, boot_bytes),
		event: |state, buf, wbuf, node_id, handler_id, payload| run_event(spec, checked, worker_names, state, buf, wbuf, node_id, handler_id, payload),
		handles: |state, buf, wbuf, node_id, handler_id, record, blobs| run_handles(spec, checked, worker_names, state, buf, wbuf, node_id, handler_id, record, blobs),
		collect: |state, req_id, record, handles| run_collect(spec, checked, state, req_id, record, handles),
		settle: |state, buf, wbuf| run_settle(spec, checked, worker_names, state, buf, wbuf),
	}
	host : Program.HostDriver(TeaRuntime.State(model, msg))
	host = {
		init: |boot_bytes| {
			(state, cmds, work) = run_init(spec, checked, worker_names, boot_bytes)
			{ cmds, state: Box.box(state), work }
		},
		event: |boxed, buf, wbuf, node_id, handler_id, payload| {
			(next, cmds, work) = run_event(spec, checked, worker_names, Box.unbox(boxed), buf, wbuf, node_id, handler_id, payload)
			{ cmds, state: Box.box(next), work }
		},
		handles: |boxed, buf, wbuf, node_id, handler_id, record, blobs| {
			(next, cmds, work) = run_handles(spec, checked, worker_names, Box.unbox(boxed), buf, wbuf, node_id, handler_id, record, blobs)
			{ cmds, state: Box.box(next), work }
		},
		collect: |boxed, req_id, record, handles| Box.box(run_collect(spec, checked, Box.unbox(boxed), req_id, record, handles)),
		settle: |boxed, buf, wbuf| {
			(next, cmds, work) = run_settle(spec, checked, worker_names, Box.unbox(boxed), buf, wbuf)
			{ cmds, state: Box.box(next), work }
		},
	}
	(driver, host)
}

check_service : List(Str), List(Str), U16, List(U8) -> {}
check_service = |media, worker_names, kind, payload| {
	if kind == Environment.media_kind {
		query = match Environment.media_query(payload) {
			Ok(q) => q
			Err(err) => crash "contract: ${Environment.format_media_query_error(err)}"
		}
		if !media.contains(query) {
			crash "contract: media query ${Str.inspect(query)} is not declared"
		}
	}
	match WorkerRuntime.check(worker_names, kind, payload) {
		Ok(_) => {}
		Err(err) => crash "contract: ${WorkerRuntime.format_check_error(err)}"
	}
}

strip_boot_framing : List(U8) -> List(U8)
strip_boot_framing = |bytes| {
	var $at = 0.U64
	var $env_end = 0.U64
	var $in_framing = Bool.False
	while $at < bytes.len() {
		tag = match bytes.get($at) {
			Ok(t) => t
			Err(_) => return bytes
		}
		len = match ServiceWire.get_u32(bytes, $at + 1) {
			Ok(n) => n.to_u64()
			Err(_) => return bytes
		}
		next = $at + 5 + len
		if next > bytes.len() {
			return bytes
		}
		if !$in_framing and tag <= 12 {
			$env_end = next
			$at = next
		} else if tag == 13 or tag == 14 {
			$in_framing = Bool.True
			$at = next
		} else {
			return bytes
		}
	}
	bytes.take_first($env_end)
}

read_boot_facts : Boot.ProgramProps, List(U8) -> Boot.Facts
read_boot_facts = |props, bytes| {
	if bytes.first() == Ok(13) {
		crash "contract: boot section 1 (location) missing section"
	}
	env_bytes = strip_boot_framing(bytes)
	facts = match Boot.read_environment(env_bytes, props.media) {
		Ok(boot) => boot
		Err(err) => crash Boot.format_environment_error(err)
	}
	match Boot.check_keys(facts, { local_keys: props.storage_keys, session_keys: props.session_keys, env_vars: props.env_vars }) {
		Ok(_) => facts
		Err(err) => crash Boot.format_key_check_error(err)
	}
}

# --- Island runner wrappers ---

unwrap_remap : Try(StreamRemap.RemapResult, StreamRemap.RemapError) -> StreamRemap.RemapResult
unwrap_remap = |res| match res {
	Ok(r) => r
	Err(err) => crash "contract: island stream remap failed: ${Str.inspect(err)}"
}

encode_island_value : Str, a, [AsGiven, ForLookup] -> List(U8)
	where [a.Wire.Sendable]
encode_island_value = |who, value, order| match FileWire.encode_with_handles(who, value, order) {
	Ok({ bytes, handles }) =>
		if handles.is_empty() {
			bytes
		} else {
			crash "${who}: island props and emitted values cannot carry resource handles (Files.File, Sqlite.Db, Folder)"
		}
	Err(TooDeep) => crash "${who}: value is nested past the wire depth bound"
	Err(NanKeys) => crash "${who}: value holds two NaN keys in one dictionary"
}

decode_island_emit : List(U8) -> emit
	where [emit.Wire.Sendable]
decode_island_emit = |bytes| match FileWire.decode_with_held(bytes, []) {
	Ok(value) => value
	Err(err) => crash "contract: Tea.island failed to decode emitted message: ${Str.inspect(err)}"
}

wrap_engine_island : EngineHost.Driver(st), EngineHost.App(st), StreamRemap.Offsets, StreamRemap.State -> TeaRuntime.IslandRunner
wrap_engine_island = |driver, state, offsets, remap_state| TeaRuntime.IslandRunner.{
	push_props: |props| {
		(s1, raw, _) = (driver.ingress)(state, [], [], 1, props, [])
		r = unwrap_remap(StreamRemap.remap(remap_state, offsets, raw))
		{ next: wrap_engine_island(driver, s1, offsets, r.state), bytes: r.bytes, emitted: r.emitted }
	},
	event: |node_id, handler_id, payload| {
		known = if (node_id == StreamRemap.private_node) StreamRemap.ran_deferred(remap_state) else remap_state
		(s1, raw, _) = (driver.event)(state, [], [], node_id, handler_id, payload)
		r = unwrap_remap(StreamRemap.remap(known, offsets, raw))
		{ next: wrap_engine_island(driver, s1, offsets, r.state), bytes: r.bytes, emitted: r.emitted }
	},
	handles: |node_id, handler_id, record, blobs| {
		(s1, raw, _) = (driver.handles)(state, [], [], node_id, handler_id, record, blobs)
		r = unwrap_remap(StreamRemap.remap(remap_state, offsets, raw))
		{ next: wrap_engine_island(driver, s1, offsets, r.state), bytes: r.bytes, emitted: r.emitted }
	},
	answer: |req_id, record, handles| {
		(s1, raw, _) = (driver.answer)(state, [], [], req_id, record, handles)
		r = unwrap_remap(StreamRemap.remap(StreamRemap.answered(remap_state, req_id, record), offsets, raw))
		{ next: wrap_engine_island(driver, s1, offsets, r.state), bytes: r.bytes, emitted: r.emitted }
	},
	close: || StreamRemap.closing(remap_state, offsets),
	guards: StreamRemap.is_guarded(remap_state),
}

wrap_host_island : Program.Driver(st), st, StreamRemap.Offsets, StreamRemap.State -> TeaRuntime.IslandRunner
wrap_host_island = |driver, state, offsets, remap_state| TeaRuntime.IslandRunner.{
	push_props: |_| { next: wrap_host_island(driver, state, offsets, remap_state), bytes: [], emitted: [] },
	event: |node_id, handler_id, payload| {
		known = if (node_id == StreamRemap.private_node) StreamRemap.ran_deferred(remap_state) else remap_state
		(s1, raw, _) = (driver.event)(state, [], [], node_id, handler_id, payload)
		r = unwrap_remap(StreamRemap.remap(known, offsets, raw))
		{ next: wrap_host_island(driver, s1, offsets, r.state), bytes: r.bytes, emitted: r.emitted }
	},
	handles: |node_id, handler_id, record, blobs| {
		(s1, raw, _) = (driver.handles)(state, [], [], node_id, handler_id, record, blobs)
		r = unwrap_remap(StreamRemap.remap(remap_state, offsets, raw))
		{ next: wrap_host_island(driver, s1, offsets, r.state), bytes: r.bytes, emitted: r.emitted }
	},
	answer: |req_id, record, handles| {
		collected = (driver.collect)(state, req_id, record, handles)
		(s1, raw, _) = (driver.settle)(collected, [], [])
		r = unwrap_remap(StreamRemap.remap(StreamRemap.answered(remap_state, req_id, record), offsets, raw))
		{ next: wrap_host_island(driver, s1, offsets, r.state), bytes: r.bytes, emitted: r.emitted }
	},
	close: || StreamRemap.closing(remap_state, offsets),
	guards: StreamRemap.is_guarded(remap_state),
}

# --- Core lifecycle ---

zero_counters : Counters
zero_counters = {
	moves: 0,
	removes: 0,
	elems: 0,
	attrs: 0,
	textnodes: 0,
	listens: 0,
	settexts: 0,
	turns: 0,
	fx_issued: 0,
	fx_delivered: 0,
	fx_cancelled: 0,
	fx_progress: 0,
	service_cmds: 0,
	props: 0,
	guards: 0,
	comments: 0,
}

pack_handler_key : U32, U32 -> U64
pack_handler_key = |node_id, handler_id| node_id.to_u64().shl_wrap(32) + handler_id.to_u64()

clamp_progress_ms : U32 -> U32
clamp_progress_ms = |ms| if (ms < 16) 16 else ms

make_send_cmd : [NoKey, Key(Str)], Effect.Ask(a, e), U32, [NoProgress, OnProgress(TeaRuntime.ProgressInfo -> msg)], (Try(a, e) -> msg) -> TeaRuntime.Cmd(msg)
make_send_cmd = |key, ask, progress_ms, on_progress, to_msg| {
	{ request, read } = EngineHost.unwrap_ask(ask)
	match request {
		ServiceRequest(req) =>
			TeaRuntime.Cmd.Send({
				key,
				kind: ReqKind,
				data: EngineHost.service_request_data(req),
				progress_ms,
				on_progress,
				on_result: |outcome| Ok(to_msg(read(EngineHost.service_result(outcome)))),
				local_again: NoAgain,
			})
		ServiceCommand(cmd) => TeaRuntime.Cmd.Exec(ServiceCommand(cmd))
		Self =>
			TeaRuntime.Cmd.Send({
				key,
				kind: AgainKind,
				data: {
					kind: 0,
					payload: [],
					handles: [],
					policy: { dispose: Keep, supersede: Cancel, keep_current: Allow, delivery: OneShot, exclusive: 0 },
					local_refusal: None,
				},
				progress_ms: 0,
				on_progress: NoProgress,
				on_result: |_| Err(Ignore),
				local_again: RunAgain(|| Ok(to_msg(read(Now)))),
			})
		ViewTransition(names) => TeaRuntime.Cmd.Exec(ViewTransition(names))
		Focus(name) => TeaRuntime.Cmd.Exec(Focus(name))
		Blur(name) => TeaRuntime.Cmd.Exec(Blur(name))
		SelectText(name) => TeaRuntime.Cmd.Exec(SelectText(name))
		ApplyValue(name) => TeaRuntime.Cmd.Exec(ApplyValue(name))
		FocusInPlace(name) => TeaRuntime.Cmd.Exec(FocusInPlace(name))
		ScrollIntoView(name, props) => TeaRuntime.Cmd.Exec(ScrollIntoView(name, props))
		ScrollTo(name, props) => TeaRuntime.Cmd.Exec(ScrollTo(name, props))
	}
}

map_handler : TeaRuntime.Handler(a), (a -> b) -> TeaRuntime.Handler(b)
map_handler = |handler, f| match handler {
	Tap(m) => Tap(f(m))
	Click(g) => Click(|c| f(g(c)))
	Text(g) => Text(|s| f(g(s)))
	Bool(g) => Bool(|b| f(g(b)))
	Key(g) => Key(|k| f(g(k)))
	Size(g) => Size(|sz| f(g(sz)))
	Files(g) => Files(|r| f(g(r)))
	Pointer(g) => Pointer(|p| f(g(p)))
}

run_init : TeaRuntime.ProgramSpec(model, msg), CheckedProps, List(Str), List(U8) -> (TeaRuntime.State(model, msg), List(U8), List(U8))
run_init = |spec, checked, worker_names, boot_bytes| {
	facts = read_boot_facts(spec.props, boot_bytes)
	(model0, init_cmd) = (spec.init)(facts)
	vnode0 = (spec.view)(model0)
	start_bytes = List.with_capacity(2048).append(0)
	start_tx : DiffTx
	start_tx = {
		counters: zero_counters,
		node_ids: { next: 1, free: [] },
		next_handler_id: 1,
		island_ids: { next: 1, free: [] },
		focus_map: IdIndex.empty(),
		island_bytes: [],
		has_emitted: Bool.False,
		media: checked.media,
		worker_names,
	}
	start_mctx : MsgCtx(msg)
	start_mctx = {
		handlers: { index: IdIndex.empty(), renewed: [] },
		islands: IdIndex.empty(),
		emitted_msgs: [],
		guarding: 0,
	}
	(mounted0, bytes1, tx1, mctx1) = mount_node(start_bytes, start_tx, start_mctx, 0, 0, vnode0)
	(final_model, final_mounted, final_bytes, final_tx, final_mctx, asks) =
		complete_turn(spec, checked, worker_names, model0, mounted0, bytes1, tx1, mctx1, { next_req_id: 1, pending: no_requests({}), subs: [], guard: { own: Bool.False, told: Bool.False } }, [init_cmd])
	{ handlers: final_handlers, islands: final_islands, .. } = final_mctx
	out_bytes = merge_batches(finish_batch(final_bytes), final_tx.island_bytes)
	state : TeaRuntime.State(model, msg)
	state = {
		model: Box.box(final_model),
		mounted: final_mounted,
		node_ids: final_tx.node_ids,
		next_handler_id: final_tx.next_handler_id,
		next_req_id: asks.next_req_id,
		island_ids: final_tx.island_ids,
		handlers: final_handlers.index.replace_all(final_handlers.renewed),
		focus_map: final_tx.focus_map,
		islands: final_islands,
		pending_island_bytes: [],
		active_subs: asks.subs,
		pending_fx: asks.pending,
		queued_cmds: [],
		guard: asks.guard,
		guarding: final_mctx.guarding,
		dirty: Bool.False,
		counters: final_tx.counters,
	}
	(state, seal_batch(out_bytes), write_work_record(init_work_buf(), final_tx.counters))
}

run_event : TeaRuntime.ProgramSpec(model, msg), CheckedProps, List(Str), TeaRuntime.State(model, msg), List(U8), List(U8), U32, U32, List(U8) -> (TeaRuntime.State(model, msg), List(U8), List(U8))
run_event = |spec, checked, worker_names, state, buf, wbuf, node_id, handler_id, payload| {
	counters_with_turn = { ..state.counters, turns: state.counters.turns + 1 }
	if node_id >= island_node_stride {
		return route_island_event(spec, checked, worker_names, { ..state, counters: counters_with_turn }, buf, wbuf, node_id, handler_id, payload)
	}
	key = pack_handler_key(node_id, handler_id)
	match state.handlers.get(key) {
		Err(Missing) => {
			next_state = { ..state, counters: counters_with_turn }
			(next_state, buf.take_first(0), write_work_record(wbuf, counters_with_turn))
		}
		Ok(handler) => match decode_event_payload(handler, payload) {
			Err(Ignore) => {
				next_state = { ..state, counters: counters_with_turn }
				(next_state, buf.take_first(0), write_work_record(wbuf, counters_with_turn))
			}
			Ok(msg) => apply_turn(spec, checked, worker_names, state, counters_with_turn, buf, wbuf, One(msg), [])
		}
	}
}

run_handles : TeaRuntime.ProgramSpec(model, msg), CheckedProps, List(Str), TeaRuntime.State(model, msg), List(U8), List(U8), U32, U32, List(U8), List(Box(U64)) -> (TeaRuntime.State(model, msg), List(U8), List(U8))
run_handles = |spec, checked, worker_names, state, buf, wbuf, node_id, handler_id, record, blobs| {
	counters_with_turn = { ..state.counters, turns: state.counters.turns + 1 }
	if node_id >= island_node_stride {
		return route_island_handles(spec, checked, worker_names, { ..state, counters: counters_with_turn }, buf, wbuf, node_id, handler_id, record, blobs)
	}
	key = pack_handler_key(node_id, handler_id)
	match state.handlers.get(key) {
		Err(Missing) => {
			next_state = { ..state, counters: counters_with_turn }
			(next_state, buf.take_first(0), write_work_record(wbuf, counters_with_turn))
		}
		Ok(handler) => match decode_handles_payload(handler, record, blobs) {
			Err(Ignore) => {
				next_state = { ..state, counters: counters_with_turn }
				(next_state, buf.take_first(0), write_work_record(wbuf, counters_with_turn))
			}
			Ok(msg) => apply_turn(spec, checked, worker_names, state, counters_with_turn, buf, wbuf, One(msg), [])
		}
	}
}

route_island_event : TeaRuntime.ProgramSpec(model, msg), CheckedProps, List(Str), TeaRuntime.State(model, msg), List(U8), List(U8), U32, U32, List(U8) -> (TeaRuntime.State(model, msg), List(U8), List(U8))
route_island_event = |spec, checked, worker_names, state, buf, wbuf, host_node, handler_id, payload|
	match find_island(state.islands, host_node, payload) {
		Err(OutsideIsland) => (state, buf.take_first(0), write_work_record(wbuf, state.counters))
		Ok({ slot, isl, node, body }) => {
			step = (isl.runner.event)(node, handler_id, body)
			next_islands = state.islands.insert({ key: slot, value: { ..isl, runner: step.next } })
			guarding = guarding_after(state.guarding, isl, step)
			emitted = step.emitted.map(isl.on_emit)
			if emitted.is_empty() {
				(bytes, counters, guard) = settle_guard_after(step.bytes, state.counters, state.guard, guarding)
				({ ..state, islands: next_islands, counters, guard, guarding }, seal_batch(bytes), write_work_record(wbuf, counters))
			} else {
				apply_turn(spec, checked, worker_names, { ..state, islands: next_islands, guarding }, state.counters, buf, wbuf, Many(emitted), step.bytes)
			}
		}
	}

## The island that an event is for, with the event as the island knows it. A
## deferred task that the host runs comes to a node that all islands share, and
## its generation tells whose it is. The island may be gone by then.
find_island : IdIndex(LiveIsland(msg)), U32, List(U8) -> Try({ slot : U64, isl : LiveIsland(msg), node : U32, body : List(U8) }, [OutsideIsland])
find_island = |islands, host_node, payload| {
	deferred = host_node == StreamRemap.private_node
	slot = if deferred {
		island_slot((ServiceWire.get_u64(payload, 1) ?? 0) // island_req_stride)
	} else {
		(host_node // island_node_stride).to_u64()
	}
	isl = islands.get(slot) ? |_| OutsideIsland
	if deferred {
		if (ServiceWire.get_u64(payload, 1) ?? 0) // island_req_stride != isl.number {
			return Err(OutsideIsland)
		}
		body = StreamRemap.route_opportunity(isl.offsets, payload) ? |_| OutsideIsland
		Ok({ slot, isl, node: host_node, body })
	} else {
		node = StreamRemap.route_event_node(isl.offsets, host_node)?
		Ok({ slot, isl, node, body: payload })
	}
}

route_island_handles : TeaRuntime.ProgramSpec(model, msg), CheckedProps, List(Str), TeaRuntime.State(model, msg), List(U8), List(U8), U32, U32, List(U8), List(Box(U64)) -> (TeaRuntime.State(model, msg), List(U8), List(U8))
route_island_handles = |spec, checked, worker_names, state, buf, wbuf, host_node, handler_id, record, blobs| {
	slot = (host_node // island_node_stride).to_u64()
	match state.islands.get(slot) {
		Err(Missing) => (state, buf.take_first(0), write_work_record(wbuf, state.counters))
		Ok(isl) => {
			child_node = match StreamRemap.route_event_node(isl.offsets, host_node) {
				Ok(n) => n
				Err(OutsideIsland) => return (state, buf.take_first(0), write_work_record(wbuf, state.counters))
			}
			step = (isl.runner.handles)(child_node, handler_id, record, blobs)
			next_islands = state.islands.insert({ key: slot, value: { ..isl, runner: step.next } })
			guarding = guarding_after(state.guarding, isl, step)
			emitted = step.emitted.map(isl.on_emit)
			if emitted.is_empty() {
				(bytes, counters, guard) = settle_guard_after(step.bytes, state.counters, state.guard, guarding)
				({ ..state, islands: next_islands, counters, guard, guarding }, seal_batch(bytes), write_work_record(wbuf, counters))
			} else {
				apply_turn(spec, checked, worker_names, { ..state, islands: next_islands, guarding }, state.counters, buf, wbuf, Many(emitted), step.bytes)
			}
		}
	}
}

apply_turn : TeaRuntime.ProgramSpec(model, msg), CheckedProps, List(Str), TeaRuntime.State(model, msg), Counters, List(U8), List(U8), TurnMsgs(msg), List(U8) -> (TeaRuntime.State(model, msg), List(U8), List(U8))
apply_turn = |spec, checked, worker_names, state, st_counters, buf, wbuf, initial_msgs, prefix_bytes| {
	{ model: st_model, mounted: st_mounted, node_ids: st_node_ids, next_handler_id: st_hid, next_req_id: st_req_id, island_ids: st_island_ids, handlers: st_handlers, focus_map: st_focus_map, islands: st_islands, pending_island_bytes: st_pending_ib, active_subs: st_active_subs, pending_fx: st_pending_fx, queued_cmds: st_queued_cmds, guard: st_guard, guarding: st_guarding, .. } = state
	(model1, cmds1) = match (st_model, spare_box) {
		(first, _) => match initial_msgs {
			One(msg) => match (spec.update)(Box.unbox(first), msg) {
				(m1, TeaRuntime.Cmd.None) => (m1, [])
				(m1, c1) => (m1, [c1])
			}
			Many(msgs) => apply_msgs(spec, Box.unbox(first), msgs)
		}
	}
	vnode = (spec.view)(model1)
	pre_island_bytes = merge_batches(st_pending_ib, prefix_bytes)
	diff_bytes = buf.take_first(0).append(0)
	diff_tx : DiffTx
	diff_tx = {
		counters: st_counters,
		node_ids: st_node_ids,
		next_handler_id: st_hid,
		island_ids: st_island_ids,
		focus_map: st_focus_map,
		island_bytes: [],
		has_emitted: Bool.False,
		media: checked.media,
		worker_names,
	}
	diff_mctx : MsgCtx(msg)
	diff_mctx = {
		handlers: { index: st_handlers, renewed: [] },
		islands: st_islands,
		emitted_msgs: [],
		guarding: st_guarding,
	}
	(mounted1, bytes1, tx1, mctx1) = diff_node(diff_bytes, diff_tx, diff_mctx, 0, 0, st_mounted, vnode)
	(model2, mounted2, bytes2, tx2, mctx2, asks) =
		complete_turn(spec, checked, worker_names, model1, mounted1, bytes1, tx1, mctx1, { next_req_id: st_req_id, pending: st_pending_fx, subs: st_active_subs, guard: st_guard }, cmds1)
	{ handlers: next_handlers, islands: next_islands, .. } = mctx2
	out_bytes = merge_batches(merge_batches(pre_island_bytes, finish_batch(bytes2)), tx2.island_bytes)
	next_state = {
		model: Box.box(model2),
		mounted: mounted2,
		node_ids: tx2.node_ids,
		next_handler_id: tx2.next_handler_id,
		next_req_id: asks.next_req_id,
		island_ids: tx2.island_ids,
		handlers: next_handlers.index.replace_all(next_handlers.renewed),
		focus_map: tx2.focus_map,
		islands: next_islands,
		pending_island_bytes: [],
		active_subs: asks.subs,
		pending_fx: asks.pending,
		queued_cmds: st_queued_cmds,
		guard: asks.guard,
		guarding: mctx2.guarding,
		dirty: Bool.False,
		counters: tx2.counters,
	}
	(next_state, seal_batch(out_bytes), write_work_record(wbuf, tx2.counters))
}

## Collect one service answer without diffing the view yet.
## `settle` flushes all accumulated commands, view diff, and subscriptions once.
run_collect : TeaRuntime.ProgramSpec(model, msg), CheckedProps, TeaRuntime.State(model, msg), U64, List(U8), List(Box(U64)) -> TeaRuntime.State(model, msg)
run_collect = |spec, checked, state, req_id, raw_record, boxes| {
	if req_id >= island_req_stride {
		number = req_id // island_req_stride
		slot = island_slot(number)
		match state.islands.get(slot) {
			Err(Missing) => return state
			Ok(isl) => {
				if isl.number != number {
					return state
				}
				child_req = match StreamRemap.route_answer_id(isl.offsets, req_id) {
					Ok(r) => r
					Err(OutsideIsland) => return state
				}
				step = (isl.runner.answer)(child_req, raw_record, boxes)
				{ model: st_model, mounted, node_ids, next_handler_id, next_req_id, island_ids, handlers, focus_map, islands, pending_island_bytes, active_subs, pending_fx, queued_cmds, guard, guarding, dirty, counters } = state
				next_islands = islands.insert({ key: slot, value: { ..isl, runner: step.next } })
				emitted = step.emitted.map(isl.on_emit)
				(next_model, new_cmds) = match (st_model, spare_box) {
					(first, _) => apply_msgs(spec, Box.unbox(first), emitted)
				}
				(queued, still_open) = queue_cmds(queued_cmds, pending_fx, new_cmds)
				return {
					model: Box.box(next_model),
					mounted,
					node_ids,
					next_handler_id,
					next_req_id,
					island_ids,
					handlers,
					focus_map,
					islands: next_islands,
					pending_island_bytes: merge_batches(pending_island_bytes, step.bytes),
					active_subs,
					pending_fx: still_open,
					queued_cmds: queued,
					guard,
					guarding: guarding_after(guarding, isl, step),
					dirty: dirty or !emitted.is_empty(),
					counters: { ..counters, fx_delivered: counters.fx_delivered + 1 },
				}
			}
		}
	}
	record = Environment.prepare_result(checked.snapshot_declarations, raw_record)
	(ended, frame) = match parse_service_answer(record, boxes) {
		Ok(parsed) => parsed
		Err(MalformedAnswer) => crash "contract: malformed service answer for request ${req_id.to_str()}"
	}
	{ model: st_model, mounted, node_ids, next_handler_id, next_req_id, island_ids, handlers, focus_map, islands, pending_island_bytes, active_subs, pending_fx, queued_cmds, guard, guarding, dirty, counters } = state
	match pending_fx.open.get(req_id) {
		Ok(held) => {
			entry = Box.unbox(held)
			remaining_fx = if (ended) drop_request(pending_fx, req_id, entry.latest_key) else pending_fx
			(is_progress, res_msg) = match (ended, entry.delivery, entry.on_progress) {
				(Bool.False, OneShot, OnProgress(on_p)) | (Bool.False, OneShotWithProgress, OnProgress(on_p)) =>
					match decode_transfer_progress(frame) {
						Ok(info) => (Bool.True, Ok(on_p(info)))
						Err(NotProgress) => (Bool.False, (entry.on_result)(Update(frame)))
					}
				(Bool.False, OneShot, NoProgress) | (Bool.False, OneShotWithProgress, NoProgress) =>
					(Bool.False, (entry.on_result)(Update(frame)))
				_ => (Bool.False, (entry.on_result)(Answered(frame)))
			}
			counters1 =
				if is_progress {
					{ ..counters, fx_progress: counters.fx_progress + 1 }
				} else {
					{ ..counters, fx_delivered: counters.fx_delivered + 1 }
				}
			match res_msg {
				Ok(msg) => {
					(next_model, cmd) = match (st_model, spare_box) {
						(first, _) => (spec.update)(Box.unbox(first), msg)
					}
					(next_cmds, still_open) = queue_cmds(queued_cmds, remaining_fx, [cmd])
					{ model: Box.box(next_model), mounted, node_ids, next_handler_id, next_req_id, island_ids, handlers, focus_map, islands, pending_island_bytes, active_subs, pending_fx: still_open, queued_cmds: next_cmds, guard, guarding, dirty: Bool.True, counters: counters1 }
				}
				Err(Ignore) => { model: st_model, mounted, node_ids, next_handler_id, next_req_id, island_ids, handlers, focus_map, islands, pending_island_bytes, active_subs, pending_fx: remaining_fx, queued_cmds, guard, guarding, dirty, counters: counters1 }
			}
		}
		Err(Missing) => {
			counters1 = { ..counters, fx_delivered: counters.fx_delivered + 1 }
			match take_active_sub(active_subs, req_id, ended) {
				Found(entry, remaining_subs) =>
					match (entry.on_result)(Answered(frame)) {
						Ok(msg) => {
							(next_model, cmd) = match (st_model, spare_box) {
								(first, _) => (spec.update)(Box.unbox(first), msg)
							}
							(next_cmds, still_open) = queue_cmds(queued_cmds, pending_fx, [cmd])
							{ model: Box.box(next_model), mounted, node_ids, next_handler_id, next_req_id, island_ids, handlers, focus_map, islands, pending_island_bytes, active_subs: remaining_subs, pending_fx: still_open, queued_cmds: next_cmds, guard, guarding, dirty: Bool.True, counters: counters1 }
						}
						Err(Ignore) => { model: st_model, mounted, node_ids, next_handler_id, next_req_id, island_ids, handlers, focus_map, islands, pending_island_bytes, active_subs: remaining_subs, pending_fx, queued_cmds, guard, guarding, dirty, counters: counters1 }
					}
				Missing => { model: st_model, mounted, node_ids, next_handler_id, next_req_id, island_ids, handlers, focus_map, islands, pending_island_bytes, active_subs, pending_fx, queued_cmds, guard, guarding, dirty, counters: counters1 }
			}
		}
	}
}

## Queue commands for `settle`. The answers of one turn come one after another
## before any command runs, so a request that a command cancels is forgotten here:
## the program must not hear its answer after it cancelled it.
queue_cmds : List(TeaRuntime.Cmd(msg)), Requests(msg), List(TeaRuntime.Cmd(msg)) -> (List(TeaRuntime.Cmd(msg)), Requests(msg))
queue_cmds = |queued, pending, cmds| {
	var $queued = queued
	var $pending = pending
	for cmd in cmds {
		match cmd {
			TeaRuntime.Cmd.None => {}
			_ => {
				for key in cancelled_keys([], cmd) {
					match find_keyed($pending, key) {
						Ok(req_id) => {
							$pending = drop_request($pending, req_id, Key(key))
							$queued = $queued.append(TeaRuntime.Cmd.Stop(req_id))
						}
						Err(NotFound) => {}
					}
				}
				$queued = $queued.append(cmd)
			}
		}
	}
	($queued, $pending)
}

## The keys whose request before a command ends.
cancelled_keys : List(Str), TeaRuntime.Cmd(msg) -> List(Str)
cancelled_keys = |keys, cmd| match cmd {
	TeaRuntime.Cmd.Batch(items) => items.fold(keys, cancelled_keys)
	TeaRuntime.Cmd.Cancel(key) => keys.append(key)
	TeaRuntime.Cmd.Send({ key: Key(key), .. }) => keys.append(key)
	_ => keys
}

run_settle : TeaRuntime.ProgramSpec(model, msg), CheckedProps, List(Str), TeaRuntime.State(model, msg), List(U8), List(U8) -> (TeaRuntime.State(model, msg), List(U8), List(U8))
run_settle = |spec, checked, worker_names, state, buf, wbuf| {
	counters_with_turn = { ..state.counters, turns: state.counters.turns + 1 }
	if !state.dirty {
		{ model: st_model, mounted, node_ids, next_handler_id, next_req_id, island_ids, handlers, focus_map, islands, pending_island_bytes, active_subs, pending_fx, queued_cmds, guard, guarding, dirty, .. } = state
		# Only a message queues a command, and a message makes the state dirty.
		if !queued_cmds.is_empty() {
			crash "internal: commands wait in a turn without a message"
		}
		(out_bytes, next_counters, next_guard) = settle_guard_after(pending_island_bytes, counters_with_turn, guard, guarding)
		next_state = { model: st_model, mounted, node_ids, next_handler_id, next_req_id, island_ids, handlers, focus_map, islands, pending_island_bytes: [], active_subs, pending_fx, queued_cmds, guard: next_guard, guarding, dirty, counters: next_counters }
		return (next_state, seal_batch(out_bytes), write_work_record(wbuf, next_counters))
	}
	{ model: st_model_box, mounted: st_mounted, node_ids: st_node_ids, next_handler_id: st_hid, next_req_id: st_req_id, island_ids: st_island_ids, handlers: st_handlers, focus_map: st_focus_map, islands: st_islands, pending_island_bytes: st_pending_ib, active_subs: st_active_subs, pending_fx: st_pending_fx, queued_cmds: st_queued_cmds, guard: st_guard, guarding: st_guarding, .. } = state
	st_model = match (st_model_box, spare_box) {
		(first, _) => Box.unbox(first)
	}
	vnode = (spec.view)(st_model)
	diff_bytes = buf.take_first(0).append(0)
	diff_tx : DiffTx
	diff_tx = {
		counters: counters_with_turn,
		node_ids: st_node_ids,
		next_handler_id: st_hid,
		island_ids: st_island_ids,
		focus_map: st_focus_map,
		island_bytes: [],
		has_emitted: Bool.False,
		media: checked.media,
		worker_names,
	}
	diff_mctx : MsgCtx(msg)
	diff_mctx = {
		handlers: { index: st_handlers, renewed: [] },
		islands: st_islands,
		emitted_msgs: [],
		guarding: st_guarding,
	}
	(mounted1, bytes1, tx1, mctx1) = diff_node(diff_bytes, diff_tx, diff_mctx, 0, 0, st_mounted, vnode)
	(model2, mounted2, bytes2, tx2, mctx2, asks) =
		complete_turn(spec, checked, worker_names, st_model, mounted1, bytes1, tx1, mctx1, { next_req_id: st_req_id, pending: st_pending_fx, subs: st_active_subs, guard: st_guard }, st_queued_cmds)
	{ handlers: next_handlers, islands: next_islands, .. } = mctx2
	out_bytes = merge_batches(merge_batches(st_pending_ib, finish_batch(bytes2)), tx2.island_bytes)
	next_state = {
		model: Box.box(model2),
		mounted: mounted2,
		node_ids: tx2.node_ids,
		next_handler_id: tx2.next_handler_id,
		next_req_id: asks.next_req_id,
		island_ids: tx2.island_ids,
		handlers: next_handlers.index.replace_all(next_handlers.renewed),
		focus_map: tx2.focus_map,
		islands: next_islands,
		pending_island_bytes: [],
		active_subs: asks.subs,
		pending_fx: asks.pending,
		queued_cmds: [],
		guard: asks.guard,
		guarding: mctx2.guarding,
		dirty: Bool.False,
		counters: tx2.counters,
	}
	(next_state, seal_batch(out_bytes), write_work_record(wbuf, tx2.counters))
}

## The window has one guard. The program and each of its islands can want it.
Guard : {
	## Whether `subscriptions` asks for it.
	own : Bool,

	## Whether the host was told to guard.
	told : Bool,
}

## Tell the host when the guard that is wanted, by the program or by `guarding`
## islands, is another than it has.
settle_guard : Encoder, Guard, U64 -> (Encoder, Guard)
settle_guard = |enc, { own, told }, guarding| {
	wanted = own or guarding > 0
	(if (wanted == told) enc else emit_guard(enc, wanted), { own, told: wanted })
}

## The same for a batch that is only an island's.
settle_guard_after : List(U8), Counters, Guard, U64 -> (List(U8), Counters, Guard)
settle_guard_after = |bytes, counters, guard, guarding| {
	(enc, next) = settle_guard({ bytes: if (bytes.is_empty()) [0] else bytes, counters }, guard, guarding)
	(finish_batch(enc.bytes), enc.counters, next)
}

## How many islands want the guard, after one was at a step.
guarding_after : U64, LiveIsland(msg), TeaRuntime.IslandStep -> U64
guarding_after = |guarding, before, step| guarding - count_guard(before.runner) + count_guard(step.next)

count_guard : TeaRuntime.IslandRunner -> U64
count_guard = |runner| if (runner.guards) 1 else 0

## What a program waits for, and what the host was told of it.
Asks(msg) : {
	next_req_id : U64,
	pending : Requests(msg),
	subs : List(ActiveSub(msg)),
	guard : Guard,
}

## End a turn whose view was compared once: run the commands, compare the
## subscriptions, and deliver what islands, commands and subscriptions said
## meanwhile, until nothing is left to say.
##
## The commands run after the comparison, so a `Focus` finds what it mounted.
complete_turn : TeaRuntime.ProgramSpec(model, msg), CheckedProps, List(Str), model, Mounted, List(U8), DiffTx, MsgCtx(msg), Asks(msg), List(TeaRuntime.Cmd(msg)) -> (model, Mounted, List(U8), DiffTx, MsgCtx(msg), Asks(msg))
complete_turn = |spec, checked, worker_names, model, mounted, bytes, tx, mctx, asks, cmds| {
	if tx.has_emitted {
		{ handlers, islands, emitted_msgs, guarding } = mctx
		(next_model, more) = apply_msgs(spec, model, emitted_msgs)
		(mounted1, bytes1, tx1, mctx1) = diff_again(bytes, { ..tx, has_emitted: Bool.False }, { handlers, islands, emitted_msgs: [], guarding }, mounted, (spec.view)(next_model))
		return complete_turn(spec, checked, worker_names, next_model, mounted1, bytes1, tx1, mctx1, asks, cmds.concat(more))
	}
	{ next_req_id, pending, subs, guard } = asks
	if !cmds.is_empty() {
		(next_model, enc, req1, pending1, changed) = run_cmds(spec, checked, worker_names, model, { bytes, counters: tx.counters }, tx.focus_map, next_req_id, pending, cmds)
		tx1 = { ..tx, counters: enc.counters }
		asks1 = { next_req_id: req1, pending: pending1, subs, guard }
		if changed {
			(mounted2, bytes2, tx2, mctx2) = diff_again(enc.bytes, tx1, mctx, mounted, (spec.view)(next_model))
			return complete_turn(spec, checked, worker_names, next_model, mounted2, bytes2, tx2, mctx2, asks1, [])
		}
		return complete_turn(spec, checked, worker_names, next_model, mounted, enc.bytes, tx1, mctx, asks1, [])
	}
	(enc, req1, subs1, own, msgs) = reconcile_subs(checked, worker_names, { bytes, counters: tx.counters }, next_req_id, subs, (spec.subscriptions)(model))
	tx1 = { ..tx, counters: enc.counters }
	if msgs.is_empty() {
		(guarded, next_guard) = settle_guard(enc, { ..guard, own }, mctx.guarding)
		return (model, mounted, guarded.bytes, { ..tx1, counters: guarded.counters }, mctx, { next_req_id: req1, pending, subs: subs1, guard: next_guard })
	}
	asks1 = { next_req_id: req1, pending, subs: subs1, guard: { ..guard, own } }
	(next_model, more) = apply_msgs(spec, model, msgs)
	(mounted2, bytes2, tx2, mctx2) = diff_again(enc.bytes, tx1, mctx, mounted, (spec.view)(next_model))
	complete_turn(spec, checked, worker_names, next_model, mounted2, bytes2, tx2, mctx2, asks1, more)
}

## Compare the view again in the same turn. What islands said so far goes first,
## because this comparison may remove one of them.
diff_again : List(U8), DiffTx, MsgCtx(msg), Mounted, TeaRuntime.VNode(msg) -> (Mounted, List(U8), DiffTx, MsgCtx(msg))
diff_again = |bytes, tx, mctx, mounted, vnode|
	diff_node(merge_batches(bytes, tx.island_bytes), { ..tx, island_bytes: [] }, mctx, 0, 0, mounted, vnode)

apply_msgs : TeaRuntime.ProgramSpec(model, msg), model, List(msg) -> (model, List(TeaRuntime.Cmd(msg)))
apply_msgs = |spec, start_model, msgs| {
	var $model = start_model
	var $cmds = []
	for msg in msgs {
		(next_m, cmd) = (spec.update)($model, msg)
		$model = next_m
		match cmd {
			TeaRuntime.Cmd.None => {}
			_ => {
				$cmds = $cmds.append(cmd)
			}
		}
	}
	($model, $cmds)
}

# --- Mounting, Diffing & Removal ---

mounted_id : Mounted -> U32
mounted_id = |m| match m {
	MElem({ id, .. }) => id
	MText({ id, .. }) => id
	MEmpty({ id }) => id
	MLazy({ inner, .. }) => mounted_id(inner)
	MIsland({ id, .. }) => id
}

mounted_key : Mounted -> [NoKey, Key(Str)]
mounted_key = |m| match m {
	MElem({ key, .. }) => key
	MIsland({ key, .. }) => Key(key)
	MLazy({ key, .. }) => key
	MText(_) | MEmpty(_) => NoKey
}

vnode_key : TeaRuntime.VNode(msg) -> [NoKey, Key(Str)]
vnode_key = |v| match v {
	TeaRuntime.VNode.Elem({ key, .. }) => key
	TeaRuntime.VNode.Island({ key, .. }) => Key(key)
	TeaRuntime.VNode.Lazy({ key, .. }) => key
	TeaRuntime.VNode.Text(_) | TeaRuntime.VNode.Empty | TeaRuntime.VNode.Fragment(_) => NoKey
}

flatten_children : List(TeaRuntime.VNode(msg)) -> List(TeaRuntime.VNode(msg))
flatten_children = |items| {
	if !has_fragment(items) {
		return items
	}
	var $out = List.with_capacity(items.len())
	for item in items {
		match item {
			TeaRuntime.VNode.Fragment(inner) => {
				$out = $out.concat(flatten_children(inner))
			}
			other => {
				$out = $out.append(other)
			}
		}
	}
	$out
}

## A fragment with no parent to go into, such as the whole view: nothing, its
## one node, or a column of several.
one_node : List(TeaRuntime.VNode(msg)) -> TeaRuntime.VNode(msg)
one_node = |items| match flatten_children(items) {
	[] => TeaRuntime.VNode.Empty
	[single] => single
	many => TeaRuntime.VNode.Elem({ tag: "gui-column", key: NoKey, attrs: [], props: [], listeners: [], focus_name: Unnamed, children: many })
}

has_fragment : List(TeaRuntime.VNode(msg)) -> Bool
has_fragment = |items| {
	var $i = 0.U64
	while $i < items.len() {
		match items.get($i) {
			Ok(TeaRuntime.VNode.Fragment(_)) => return Bool.True
			_ => {}
		}
		$i = $i + 1
	}
	Bool.False
}

same_node_kind : Mounted, TeaRuntime.VNode(msg) -> Bool
same_node_kind = |m, v| match (m, v) {
	(MText(_), TeaRuntime.VNode.Text(_)) => Bool.True
	(MEmpty(_), TeaRuntime.VNode.Empty) => Bool.True
	(MElem(o), TeaRuntime.VNode.Elem(n)) => o.tag == n.tag
	(MLazy(_), TeaRuntime.VNode.Lazy(_)) => Bool.True
	(MIsland(o), TeaRuntime.VNode.Island(n)) => o.key == n.key
	_ => Bool.False
}

mount_elem_wire : List(U8), Counters, U32, U32, U32, Str, List(TeaRuntime.Attr), List(TeaRuntime.Prop) -> (List(U8), Counters)
mount_elem_wire = |bytes, counters, id, parent_id, before_id, tag, attrs, props| {
	var $bytes = emit_elem_bytes(bytes, id, parent_id, before_id, tag)
	var $ai = 0.U64
	while $ai < attrs.len() {
		attr = attrs.get($ai) ?? crash "internal: mount_elem_wire attr"
		$bytes = emit_attr_set_bytes($bytes, id, attr.name, attr.value)
		$ai = $ai + 1
	}
	var $pi = 0.U64
	while $pi < props.len() {
		prop = props.get($pi) ?? crash "internal: mount_elem_wire prop"
		$bytes = emit_prop_bytes($bytes, id, prop.id, prop.value)
		$pi = $pi + 1
	}
	(
		$bytes,
		{
			..counters,
			elems: counters.elems + 1,
			attrs: counters.attrs + attrs.len(),
			props: counters.props + props.len(),
		},
	)
}

mount_listeners_wire : List(U8), Counters, U32, U32, List(ListenerShape) -> (List(U8), Counters, U32, List(MountedListener))
mount_listeners_wire = |bytes, counters, id, next_hid, shapes| {
	var $bytes = bytes
	var $hid = next_hid
	var $mounted = List.with_capacity(shapes.len())
	var $si = 0.U64
	while $si < shapes.len() {
		s = shapes.get($si) ?? crash "internal: mount_listeners_wire shape"
		hid = $hid
		$hid = hid + 1
		$bytes = emit_listen_bytes($bytes, id, hid, s.event, s.kind, s.policies)
		$mounted = $mounted.append({ event: s.event, kind: s.kind, policies: s.policies, handler_id: hid })
		$si = $si + 1
	}
	($bytes, { ..counters, listens: counters.listens + shapes.len() }, $hid, $mounted)
}

ListenerShape : {
	event : Str,
	kind : U8,
	policies : U32,
}

listener_shapes : List(TeaRuntime.Listener(msg)) -> List(ListenerShape)
listener_shapes = |listeners| listeners.map(|l| { event: l.event, kind: l.kind, policies: l.policies })

insert_mounted_handlers : MsgCtx(msg), U32, List(MountedListener), List(TeaRuntime.Listener(msg)) -> MsgCtx(msg)
insert_mounted_handlers = |mctx, id, mounted_listeners, listeners| {
	{ handlers, islands, emitted_msgs, guarding } = mctx
	var $h = handlers.index
	var $i = 0.U64
	while $i < mounted_listeners.len() {
		ml = mounted_listeners.get($i) ?? crash "internal: insert_mounted_handlers ml"
		l = listeners.get($i) ?? crash "internal: insert_mounted_handlers l"
		$h = $h.insert({ key: pack_handler_key(id, ml.handler_id), value: l.handler })
		$i = $i + 1
	}
	{ handlers: { index: $h, renewed: handlers.renewed }, islands, emitted_msgs, guarding }
}

# TODO(dict-remove-retains-values)
## The node that has each focus name, by a hash of the name. Names that share a
## hash share a list.
FocusNames : IdIndex(List({ name : Str, node_id : U32 }))

named_node : FocusNames, Str -> Try(U32, [Missing])
named_node = |focus_map, name|
	(focus_map.get(hash_key(name)) ?? []).find_first(|one| one.name == name).map_ok(|one| one.node_id).map_err(|_| Missing)

name_node : FocusNames, Str, [Is(U32), Gone] -> FocusNames
name_node = |focus_map, name, node| {
	key = hash_key(name)
	others = (focus_map.get(key) ?? []).keep_if(|one| one.name != name)
	match node {
		Is(node_id) => focus_map.insert({ key, value: others.append({ name, node_id }) })
		Gone => if (others.is_empty()) focus_map.remove(key) else focus_map.insert({ key, value: others })
	}
}

## The new handlers of listeners that stay.
renew_handlers : MsgCtx(msg), U32, List(MountedListener), List(TeaRuntime.Listener(msg)) -> MsgCtx(msg)
renew_handlers = |mctx, id, mounted_listeners, listeners| {
	{ handlers: { index, renewed }, islands, emitted_msgs, guarding } = mctx
	var $renewed = renewed
	var $i = 0.U64
	while $i < mounted_listeners.len() {
		ml = mounted_listeners.get($i) ?? crash "internal: renew_handlers ml"
		l = listeners.get($i) ?? crash "internal: renew_handlers l"
		$renewed = $renewed.append({ key: pack_handler_key(id, ml.handler_id), value: l.handler })
		$i = $i + 1
	}
	{ handlers: { index, renewed: $renewed }, islands, emitted_msgs, guarding }
}

remove_mounted_handlers : MsgCtx(msg), U32, List(MountedListener) -> MsgCtx(msg)
remove_mounted_handlers = |mctx, id, listeners| {
	{ handlers, islands, emitted_msgs, guarding } = mctx
	var $h = handlers.index
	var $i = 0.U64
	while $i < listeners.len() {
		l = listeners.get($i) ?? crash "internal: remove_mounted_handlers l"
		$h = $h.remove(pack_handler_key(id, l.handler_id))
		$i = $i + 1
	}
	{ handlers: { index: $h, renewed: handlers.renewed }, islands, emitted_msgs, guarding }
}

replace_mounted_handlers : MsgCtx(msg), U32, List(MountedListener), List(MountedListener), List(TeaRuntime.Listener(msg)) -> MsgCtx(msg)
replace_mounted_handlers = |mctx, id, old_listeners, new_mounted, new_listeners| {
	{ handlers, islands, emitted_msgs, guarding } = mctx
	var $h = handlers.index
	var $renewed = handlers.renewed
	var $oi = 0.U64
	while $oi < old_listeners.len() {
		old_l = old_listeners.get($oi) ?? crash "internal: replace_mounted_handlers old"
		$h = if (!has_listener_exact(new_listeners, old_l.event, old_l.kind, old_l.policies)) $h.remove(pack_handler_key(id, old_l.handler_id)) else $h
		$oi = $oi + 1
	}
	var $i = 0.U64
	while $i < new_mounted.len() {
		ml = new_mounted.get($i) ?? crash "internal: replace_mounted_handlers ml"
		nl = new_listeners.get($i) ?? crash "internal: replace_mounted_handlers nl"
		entry = { key: pack_handler_key(id, ml.handler_id), value: nl.handler }
		if old_listeners.any(|old_l| old_l.handler_id == ml.handler_id) {
			$renewed = $renewed.append(entry)
		} else {
			$h = $h.insert(entry)
		}
		$i = $i + 1
	}
	{ handlers: { index: $h, renewed: $renewed }, islands, emitted_msgs, guarding }
}

## Monomorphic `DiffTx` operations (zero open type parameters) with direct
## `List(U8)` threading so Roc keeps the command buffer uniquely owned in both
## specialized LLVM builds and unspecialized/dev builds.

tx_mount_text : List(U8), DiffTx, U32, U32, Str -> (Mounted, List(U8), DiffTx)
tx_mount_text = |bytes, { counters, node_ids, next_handler_id, island_ids, focus_map, island_bytes, has_emitted, media, worker_names }, parent_id, before_id, content| {
	(id, node_ids1) = take_node_id(node_ids)
	b1 = emit_textnode_bytes(bytes, id, parent_id, before_id, content)
	(MText({ id, text: content }), b1, { counters: { ..counters, textnodes: counters.textnodes + 1 }, node_ids: node_ids1, next_handler_id, island_ids, focus_map, island_bytes, has_emitted, media, worker_names })
}

tx_mount_empty : List(U8), DiffTx, U32, U32 -> (Mounted, List(U8), DiffTx)
tx_mount_empty = |bytes, { counters, node_ids, next_handler_id, island_ids, focus_map, island_bytes, has_emitted, media, worker_names }, parent_id, before_id| {
	(id, node_ids1) = take_node_id(node_ids)
	b1 = emit_comment_bytes(bytes, id, parent_id, before_id)
	(MEmpty({ id: id }), b1, { counters: { ..counters, comments: counters.comments + 1 }, node_ids: node_ids1, next_handler_id, island_ids, focus_map, island_bytes, has_emitted, media, worker_names })
}

tx_mount_elem_head : List(U8), DiffTx, U32, U32, Str, List(TeaRuntime.Attr), List(TeaRuntime.Prop), List(ListenerShape), TeaRuntime.FocusName -> (U32, List(MountedListener), List(U8), DiffTx)
tx_mount_elem_head = |bytes, { counters, node_ids, next_handler_id, island_ids, focus_map, island_bytes, has_emitted, media, worker_names }, parent_id, before_id, tag, attrs, props, shapes, focus_name| {
	(id, node_ids1) = take_node_id(node_ids)
	(b0, c0) = mount_elem_wire(bytes, counters, id, parent_id, before_id, tag, attrs, props)
	(b1, c1, next_hid, mounted_listeners) =
		if shapes.is_empty() {
			(b0, c0, next_handler_id, [])
		} else {
			mount_listeners_wire(b0, c0, id, next_handler_id, shapes)
		}
	focus_map1 = set_focus_name(focus_map, id, Unnamed, focus_name)
	(
		id,
		mounted_listeners,
		b1,
		{
			counters: c1,
			node_ids: node_ids1,
			next_handler_id: next_hid,
			island_ids,
			focus_map: focus_map1,
			island_bytes,
			has_emitted,
			media,
			worker_names,
		},
	)
}

## An island is in a column of its own, which is as large as any other.
tx_mount_island_head : List(U8), DiffTx, U32, U32, Bool -> (U32, U64, List(U8), DiffTx)
tx_mount_island_head = |bytes, { counters, node_ids, next_handler_id, island_ids, focus_map, island_bytes, has_emitted, media, worker_names }, parent_id, before_id, grow| {
	(id, node_ids1) = take_node_id(node_ids)
	(turn, island_ids1) = take_island_id(island_ids)
	b0 = emit_elem_bytes(bytes, id, parent_id, before_id, "gui-column")
	b1 = if (grow) emit_attr_set_bytes(b0, id, "grow", "true") else b0
	(id, turn, b1, { counters: { ..counters, elems: counters.elems + 1, attrs: counters.attrs + (if (grow) 1 else 0) }, node_ids: node_ids1, next_handler_id, island_ids: island_ids1, focus_map, island_bytes, has_emitted, media, worker_names })
}

tx_island_grow : List(U8), DiffTx, U32, Bool -> (List(U8), DiffTx)
tx_island_grow = |bytes, { counters, node_ids, next_handler_id, island_ids, focus_map, island_bytes, has_emitted, media, worker_names }, id, grow| (
	emit_attr_set_bytes(bytes, id, "grow", if (grow) "true" else "false"),
	{ counters: { ..counters, attrs: counters.attrs + 1 }, node_ids, next_handler_id, island_ids, focus_map, island_bytes, has_emitted, media, worker_names },
)

tx_merge_island_bytes : DiffTx, List(U8), Bool -> DiffTx
tx_merge_island_bytes = |{ counters, node_ids, next_handler_id, island_ids, focus_map, island_bytes, has_emitted, media, worker_names }, step_bytes, emitted_any| {
	counters,
	node_ids,
	next_handler_id,
	island_ids,
	focus_map,
	island_bytes: merge_batches(island_bytes, step_bytes),
	has_emitted: has_emitted or emitted_any,
	media,
	worker_names,
}

tx_emit_remove : List(U8), DiffTx, U32 -> (List(U8), DiffTx)
tx_emit_remove = |bytes, { counters, node_ids, next_handler_id, island_ids, focus_map, island_bytes, has_emitted, media, worker_names }, node_id| (
	emit_remove_bytes(bytes, node_id),
	{
		counters: { ..counters, removes: counters.removes + 1 },
		node_ids,
		next_handler_id,
		island_ids,
		focus_map,
		island_bytes,
		has_emitted,
		media,
		worker_names,
	},
)

tx_emit_move : List(U8), DiffTx, U32, U32 -> (List(U8), DiffTx)
tx_emit_move = |bytes, { counters, node_ids, next_handler_id, island_ids, focus_map, island_bytes, has_emitted, media, worker_names }, node_id, anchor| (
	emit_move_bytes(bytes, node_id, anchor),
	{
		counters: { ..counters, moves: counters.moves + 1 },
		node_ids,
		next_handler_id,
		island_ids,
		focus_map,
		island_bytes,
		has_emitted,
		media,
		worker_names,
	},
)

tx_emit_settext : List(U8), DiffTx, U32, Str -> (List(U8), DiffTx)
tx_emit_settext = |bytes, { counters, node_ids, next_handler_id, island_ids, focus_map, island_bytes, has_emitted, media, worker_names }, node_id, new_text| (
	emit_settext_bytes(bytes, node_id, new_text),
	{
		counters: { ..counters, settexts: counters.settexts + 1 },
		node_ids,
		next_handler_id,
		island_ids,
		focus_map,
		island_bytes,
		has_emitted,
		media,
		worker_names,
	},
)

## Forget the focus name of a node that is removed, and let its id be used again.
tx_drop_node : DiffTx, U32, TeaRuntime.FocusName -> DiffTx
tx_drop_node = |{ counters, node_ids, next_handler_id, island_ids, focus_map, island_bytes, has_emitted, media, worker_names }, node_id, focus_name| {
	counters,
	node_ids: { next: node_ids.next, free: node_ids.free.append(node_id) },
	next_handler_id,
	island_ids,
	focus_map: set_focus_name(focus_map, node_id, focus_name, Unnamed),
	island_bytes,
	has_emitted,
	media,
	worker_names,
}

tx_drop_island : DiffTx, U32, U64 -> DiffTx
tx_drop_island = |tx, node_id, number| {
	{ counters, node_ids, next_handler_id, island_ids, focus_map, island_bytes, has_emitted, media, worker_names } = tx_drop_node(tx, node_id, Unnamed)
	{ counters, node_ids, next_handler_id, island_ids: { next: island_ids.next, free: island_ids.free.append(number + island_slots) }, focus_map, island_bytes, has_emitted, media, worker_names }
}

tx_diff_elem_head : List(U8), DiffTx, U32, List(TeaRuntime.Attr), List(TeaRuntime.Attr), List(TeaRuntime.Prop), List(TeaRuntime.Prop), TeaRuntime.FocusName, TeaRuntime.FocusName, List(MountedListener), [SameShape, Changed(List(ListenerShape))] -> (List(MountedListener), List(U8), DiffTx)
tx_diff_elem_head = |bytes, { counters, node_ids, next_handler_id, island_ids, focus_map, island_bytes, has_emitted, media, worker_names }, id, old_attrs, new_attrs, old_props, new_props, old_focus, new_focus, old_listeners, listener_diff| {
	(b1, c1) = diff_attrs(bytes, counters, id, old_attrs, new_attrs)
	(b2, c2) = diff_props(b1, c1, id, old_props, new_props)
	(b3, c3, next_hid, mounted_listeners) = match listener_diff {
		SameShape => (b2, c2, next_handler_id, old_listeners)
		Changed(shapes) => diff_listeners_wire(b2, c2, id, next_handler_id, old_listeners, shapes)
	}
	focus_map1 = set_focus_name(focus_map, id, old_focus, new_focus)
	(
		mounted_listeners,
		b3,
		{
			counters: c3,
			node_ids,
			next_handler_id: next_hid,
			island_ids,
			focus_map: focus_map1,
			island_bytes,
			has_emitted,
			media,
			worker_names,
		},
	)
}

## Direct `List(U8)` threading with `Elem` inlined avoids both specialized
## borrow-induced command-buffer copies and unspecialized helper-call copies.
mount_node : List(U8), DiffTx, MsgCtx(msg), U32, U32, TeaRuntime.VNode(msg) -> (Mounted, List(U8), DiffTx, MsgCtx(msg))
mount_node = |bytes, tx, mctx, parent_id, before_id, vnode| match vnode {
	TeaRuntime.VNode.Text(content) => {
		(node, b1, tx1) = tx_mount_text(bytes, tx, parent_id, before_id, content)
		(node, b1, tx1, mctx)
	}
	TeaRuntime.VNode.Empty => {
		(node, b1, tx1) = tx_mount_empty(bytes, tx, parent_id, before_id)
		(node, b1, tx1, mctx)
	}
	TeaRuntime.VNode.Fragment(items) => mount_node(bytes, tx, mctx, parent_id, before_id, one_node(items))
	TeaRuntime.VNode.Lazy({ key, memo, thunk }) => {
		(inner, b1, tx1, mctx1) = mount_node(bytes, tx, mctx, parent_id, before_id, thunk())
		(MLazy({ key, memo, inner }), b1, tx1, mctx1)
	}
	TeaRuntime.VNode.Island(cfg) => mount_island(bytes, tx, mctx, parent_id, before_id, cfg)
	TeaRuntime.VNode.Elem({ tag, key, attrs, props, listeners, focus_name, children }) => {
		shapes = if (listeners.is_empty()) [] else listener_shapes(listeners)
		(id, mounted_listeners, b1, tx1) = tx_mount_elem_head(bytes, tx, parent_id, before_id, tag, attrs, props, shapes, focus_name)
		mctx1 = if (listeners.is_empty()) mctx else insert_mounted_handlers(mctx, id, mounted_listeners, listeners)
		var $cur_bytes = b1
		var $cur_tx = tx1
		var $cur_mctx = mctx1
		flat_children = flatten_children(children)
		var $mounted_children = List.with_capacity(flat_children.len())
		var $ci = 0.U64
		while $ci < flat_children.len() {
			child = flat_children.get($ci) ?? crash "internal: mount_node child"
			(mchild, next_b, next_tx, next_mc) = mount_node($cur_bytes, $cur_tx, $cur_mctx, id, 0, child)
			$mounted_children = $mounted_children.append(mchild)
			$cur_bytes = next_b
			$cur_tx = next_tx
			$cur_mctx = next_mc
			$ci = $ci + 1
		}
		(
			MElem({
				id,
				tag,
				key,
				attrs,
				props,
				listeners: mounted_listeners,
				focus_name,
				children: $mounted_children,
			}),
			$cur_bytes,
			$cur_tx,
			$cur_mctx,
		)
	}
}

mount_island : List(U8), DiffTx, MsgCtx(msg), U32, U32, { key : Str, grow : Bool, props : List(U8), mount : TeaRuntime.IslandMount, on_emit : List(U8) -> msg } -> (Mounted, List(U8), DiffTx, MsgCtx(msg))
mount_island = |bytes, tx, mctx, parent_id, before_id, { key, grow, props, mount, on_emit }| {
	(id, number, b1, tx1) = tx_mount_island_head(bytes, tx, parent_id, before_id, grow)
	slot = island_slot(number).to_u32_wrap()
	offsets : StreamRemap.Offsets
	offsets = {
		parent_node_id: id,
		node_offset: slot * island_node_stride,
		template_offset: slot * island_tpl_stride,
		ref_offset: slot * island_ref_stride,
		req_offset: number * island_req_stride,
		emit_cmd_kind: Intercept(TeaRuntime.island_emit_kind),
	}
	step = mount(offsets, props)
	live : LiveIsland(msg)
	live = { number, offsets, runner: step.next, on_emit }
	new_msgs = step.emitted.map(on_emit)
	{ handlers, islands, emitted_msgs, guarding } = mctx
	next_mctx = {
		handlers,
		islands: islands.insert({ key: slot.to_u64(), value: live }),
		emitted_msgs: if (new_msgs.is_empty()) emitted_msgs else emitted_msgs.concat(new_msgs),
		guarding: guarding + count_guard(step.next),
	}
	(
		MIsland({ id, slot, key, grow, props }),
		b1,
		tx_merge_island_bytes(tx1, step.bytes, !new_msgs.is_empty()),
		next_mctx,
	)
}

remove_mounted : List(U8), DiffTx, MsgCtx(msg), Mounted -> (List(U8), DiffTx, MsgCtx(msg))
remove_mounted = |bytes, tx, mctx, node| {
	# The batch itself stays out of the walk, where a dev build would copy it.
	(ends, tx1, mctx1) = drop_mounted_state([], tx, mctx, node)
	b1 = if (ends.is_empty()) bytes else bytes.concat(ends)
	(b2, tx2) = tx_emit_remove(b1, tx1, mounted_id(node))
	(b2, tx2, mctx1)
}

## Forget what a node and those inside it had. An island ends what the host does
## for it, before its nodes go. What it said until then is still delivered.
drop_mounted_state : List(U8), DiffTx, MsgCtx(msg), Mounted -> (List(U8), DiffTx, MsgCtx(msg))
drop_mounted_state = |bytes, tx, mctx, node| match node {
	MText({ id, .. }) | MEmpty({ id }) => (bytes, tx_drop_node(tx, id, Unnamed), mctx)
	MLazy({ inner, .. }) => drop_mounted_state(bytes, tx, mctx, inner)
	MIsland({ id, slot, .. }) => {
		{ handlers, islands, emitted_msgs, guarding } = mctx
		match islands.get(slot.to_u64()) {
			Err(Missing) => (bytes, tx, { handlers, islands, emitted_msgs, guarding })
			Ok(isl) => (
				bytes.concat((isl.runner.close)()),
				tx_drop_island(tx, id, isl.number),
				{ handlers, islands: islands.remove(slot.to_u64()), emitted_msgs, guarding: guarding - count_guard(isl.runner) },
			)
		}
	}
	MElem({ id, listeners, focus_name, children, .. }) => {
		mctx1 = if (listeners.is_empty()) mctx else remove_mounted_handlers(mctx, id, listeners)
		var $cur_bytes = bytes
		var $cur_tx = tx_drop_node(tx, id, focus_name)
		var $cur_mctx = mctx1
		var $ci = 0.U64
		while $ci < children.len() {
			child = children.get($ci) ?? crash "internal: drop_mounted_state child"
			(next_b, next_tx, next_mc) = drop_mounted_state($cur_bytes, $cur_tx, $cur_mctx, child)
			$cur_bytes = next_b
			$cur_tx = next_tx
			$cur_mctx = next_mc
			$ci = $ci + 1
		}
		($cur_bytes, $cur_tx, $cur_mctx)
	}
}

set_focus_name : FocusNames, U32, TeaRuntime.FocusName, TeaRuntime.FocusName -> FocusNames
set_focus_name = |focus_map, node_id, old_name, new_name| {
	if old_name == new_name {
		return focus_map
	}
	removed = match old_name {
		Unnamed => focus_map
		Named(name) =>
			if named_node(focus_map, name) == Ok(node_id) {
				name_node(focus_map, name, Gone)
			} else {
				focus_map
			}
	}
	match new_name {
		Unnamed | Named("") => removed
		Named(name) => name_node(removed, name, Is(node_id))
	}
}

diff_node : List(U8), DiffTx, MsgCtx(msg), U32, U32, Mounted, TeaRuntime.VNode(msg) -> (Mounted, List(U8), DiffTx, MsgCtx(msg))
diff_node = |bytes, tx, mctx, parent_id, next_sibling_id, old_node, new_node| match (old_node, new_node) {
	(MText({ id, text: old_text }), TeaRuntime.VNode.Text(new_text)) =>
		if old_text == new_text {
			(old_node, bytes, tx, mctx)
		} else {
			(b1, tx1) = tx_emit_settext(bytes, tx, id, new_text)
			(MText({ id, text: new_text }), b1, tx1, mctx)
		}
	(MEmpty(_), TeaRuntime.VNode.Empty) => (old_node, bytes, tx, mctx)
	(_, TeaRuntime.VNode.Fragment(items)) => diff_node(bytes, tx, mctx, parent_id, next_sibling_id, old_node, one_node(items))
	(MLazy({ memo: old_memo, inner: old_inner, .. }), TeaRuntime.VNode.Lazy({ key, memo, thunk })) =>
		if memo != Always and old_memo == memo {
			# O(1) memoized skip: thunk is NOT called and 0 bytes are emitted.
			(old_node, bytes, tx, mctx)
		} else {
			(next_inner, b1, tx1, mctx1) = diff_node(bytes, tx, mctx, parent_id, next_sibling_id, old_inner, thunk())
			(MLazy({ key, memo, inner: next_inner }), b1, tx1, mctx1)
		}
	(MIsland(old), TeaRuntime.VNode.Island(new)) if old.key == new.key => {
		{ handlers, islands, emitted_msgs, guarding } = mctx
		match islands.get(old.slot.to_u64()) {
			Err(Missing) => {
				(b1, tx1, mctx1) = remove_mounted(bytes, tx, { handlers, islands, emitted_msgs, guarding }, old_node)
				mount_node(b1, tx1, mctx1, parent_id, next_sibling_id, new_node)
			}
			Ok(isl) => {
				(b1, tx1) = if (old.grow == new.grow) (bytes, tx) else tx_island_grow(bytes, tx, old.id, new.grow)
				if old.props == new.props {
					(MIsland({ ..old, grow: new.grow }), b1, tx1, { handlers, islands: islands.insert({ key: old.slot.to_u64(), value: { ..isl, on_emit: new.on_emit } }), emitted_msgs, guarding })
				} else {
					step = (isl.runner.push_props)(new.props)
					new_msgs = step.emitted.map(new.on_emit)
					(
						MIsland({ ..old, grow: new.grow, props: new.props }),
						b1,
						tx_merge_island_bytes(tx1, step.bytes, !new_msgs.is_empty()),
						{
							handlers,
							islands: islands.insert({ key: old.slot.to_u64(), value: { ..isl, runner: step.next, on_emit: new.on_emit } }),
							emitted_msgs: if (new_msgs.is_empty()) emitted_msgs else emitted_msgs.concat(new_msgs),
							guarding: guarding_after(guarding, isl, step),
						},
					)
				}
			}
		}
	}
	(MElem(old), TeaRuntime.VNode.Elem(new)) if old.tag == new.tag => {
		id = old.id
		(mounted_listeners, b1, tx1, mctx1) =
			if old.listeners.is_empty() and new.listeners.is_empty() {
				(ml, b0, t1) = tx_diff_elem_head(bytes, tx, id, old.attrs, new.attrs, old.props, new.props, old.focus_name, new.focus_name, old.listeners, SameShape)
				(ml, b0, t1, mctx)
			} else if listeners_same_shape(old.listeners, new.listeners) {
				(ml, b0, t1) = tx_diff_elem_head(bytes, tx, id, old.attrs, new.attrs, old.props, new.props, old.focus_name, new.focus_name, old.listeners, SameShape)
				(ml, b0, t1, renew_handlers(mctx, id, old.listeners, new.listeners))
			} else {
				(ml, b0, t1) = tx_diff_elem_head(bytes, tx, id, old.attrs, new.attrs, old.props, new.props, old.focus_name, new.focus_name, old.listeners, Changed(listener_shapes(new.listeners)))
				(ml, b0, t1, replace_mounted_handlers(mctx, id, old.listeners, ml, new.listeners))
			}
		(mounted_children, b2, tx2, mctx2) = diff_children(b1, tx1, mctx1, id, old.children, flatten_children(new.children))
		(
			MElem({
				id,
				tag: new.tag,
				key: new.key,
				attrs: new.attrs,
				props: new.props,
				listeners: mounted_listeners,
				focus_name: new.focus_name,
				children: mounted_children,
			}),
			b2,
			tx2,
			mctx2,
		)
	}
	_ => {
		# Emit REMOVE before mounting the replacement at `next_sibling_id` so the host's
		# `FocusSuccession` sees `leavesPlace` before `takesPlace` and preserves focus & IME edits.
		(b1, tx1, mctx1) = remove_mounted(bytes, tx, mctx, old_node)
		mount_node(b1, tx1, mctx1, parent_id, next_sibling_id, new_node)
	}
}

diff_attrs : List(U8), Counters, U32, List(TeaRuntime.Attr), List(TeaRuntime.Attr) -> (List(U8), Counters)
diff_attrs = |bytes, counters, node_id, old_attrs, new_attrs| {
	if attrs_identical(old_attrs, new_attrs) {
		return (bytes, counters)
	}
	var $bytes = bytes
	var $wrote = 0.U64
	var $ni = 0.U64
	while $ni < new_attrs.len() {
		attr = new_attrs.get($ni) ?? crash "internal: diff_attrs new"
		match find_attr(old_attrs, attr.name) {
			Ok(old_val) if old_val == attr.value => {}
			_ => {
				$bytes = emit_attr_set_bytes($bytes, node_id, attr.name, attr.value)
				$wrote = $wrote + 1
			}
		}
		$ni = $ni + 1
	}
	var $oi = 0.U64
	while $oi < old_attrs.len() {
		old_attr = old_attrs.get($oi) ?? crash "internal: diff_attrs old"
		if !has_attr(new_attrs, old_attr.name) {
			$bytes = emit_attr_remove_bytes($bytes, node_id, old_attr.name)
			$wrote = $wrote + 1
		}
		$oi = $oi + 1
	}
	($bytes, if ($wrote == 0) counters else { ..counters, attrs: counters.attrs + $wrote })
}

attrs_identical : List(TeaRuntime.Attr), List(TeaRuntime.Attr) -> Bool
attrs_identical = |a, b| {
	if a.len() != b.len() {
		return Bool.False
	}
	var $i = 0.U64
	while $i < a.len() {
		match (a.get($i), b.get($i)) {
			(Ok(x), Ok(y)) if x.name == y.name and x.value == y.value => {}
			_ => return Bool.False
		}
		$i = $i + 1
	}
	Bool.True
}

find_attr : List(TeaRuntime.Attr), Str -> Try(Str, [NotFound])
find_attr = |attrs, name| {
	var $i = 0.U64
	while $i < attrs.len() {
		match attrs.get($i) {
			Ok(a) if a.name == name => return Ok(a.value)
			_ => {}
		}
		$i = $i + 1
	}
	Err(NotFound)
}

has_attr : List(TeaRuntime.Attr), Str -> Bool
has_attr = |attrs, name| match find_attr(attrs, name) {
	Ok(_) => Bool.True
	Err(_) => Bool.False
}

diff_props : List(U8), Counters, U32, List(TeaRuntime.Prop), List(TeaRuntime.Prop) -> (List(U8), Counters)
diff_props = |bytes, counters, node_id, old_props, new_props| {
	if props_identical(old_props, new_props) {
		return (bytes, counters)
	}
	var $bytes = bytes
	var $wrote_props = 0.U64
	var $removed_attrs = 0.U64
	var $ni = 0.U64
	while $ni < new_props.len() {
		prop = new_props.get($ni) ?? crash "internal: diff_props new"
		match find_prop(old_props, prop.id) {
			Ok(old_val) if old_val == prop.value => {}
			_ => {
				$bytes = emit_prop_bytes($bytes, node_id, prop.id, prop.value)
				$wrote_props = $wrote_props + 1
			}
		}
		$ni = $ni + 1
	}
	var $oi = 0.U64
	while $oi < old_props.len() {
		old_prop = old_props.get($oi) ?? crash "internal: diff_props old"
		if !has_prop(new_props, old_prop.id) {
			$bytes = emit_attr_remove_bytes($bytes, node_id, prop_attr_name(old_prop.id))
			$removed_attrs = $removed_attrs + 1
		}
		$oi = $oi + 1
	}
	(
		$bytes,
		if ($wrote_props == 0 and $removed_attrs == 0)
			counters
		else
			{ ..counters, props: counters.props + $wrote_props, attrs: counters.attrs + $removed_attrs },
	)
}

props_identical : List(TeaRuntime.Prop), List(TeaRuntime.Prop) -> Bool
props_identical = |a, b| {
	if a.len() != b.len() {
		return Bool.False
	}
	var $i = 0.U64
	while $i < a.len() {
		match (a.get($i), b.get($i)) {
			(Ok(x), Ok(y)) if x.id == y.id and x.value == y.value => {}
			_ => return Bool.False
		}
		$i = $i + 1
	}
	Bool.True
}

find_prop : List(TeaRuntime.Prop), U8 -> Try(Str, [NotFound])
find_prop = |props, id| {
	var $i = 0.U64
	while $i < props.len() {
		match props.get($i) {
			Ok(p) if p.id == id => return Ok(p.value)
			_ => {}
		}
		$i = $i + 1
	}
	Err(NotFound)
}

has_prop : List(TeaRuntime.Prop), U8 -> Bool
has_prop = |props, id| match find_prop(props, id) {
	Ok(_) => Bool.True
	Err(_) => Bool.False
}

prop_attr_name : U8 -> Str
prop_attr_name = |prop_id| match prop_id {
	2 => "checked"
	4 => "keymap-down"
	5 => "keymap-up"
	_ => "value"
}

## Reconcile listener wire registrations on an existing element (monomorphic, no `msg` type):
## - Same `(event, kind, policies)` -> keep host `handler_id` (0 bytes emitted).
## - Removed `(event)` -> emit `UNLISTEN` (opcode 38).
## - New or changed `(kind, policies)` -> allocate `handler_id` and emit `LISTEN` (opcode 11).
diff_listeners_wire : List(U8), Counters, U32, U32, List(MountedListener), List(ListenerShape) -> (List(U8), Counters, U32, List(MountedListener))
diff_listeners_wire = |bytes, counters, node_id, next_hid, old_listeners, new_shapes| {
	var $bytes = bytes
	var $hid = next_hid
	var $added = 0.U64
	var $oi = 0.U64
	while $oi < old_listeners.len() {
		old_l = old_listeners.get($oi) ?? crash "internal: diff_listeners_wire old"
		if !has_shape_exact(new_shapes, old_l.event, old_l.kind, old_l.policies) and !has_shape_event(new_shapes, old_l.event) {
			$bytes = emit_unlisten_bytes($bytes, node_id, old_l.event)
		}
		$oi = $oi + 1
	}
	var $mounted = List.with_capacity(new_shapes.len())
	var $ni = 0.U64
	while $ni < new_shapes.len() {
		new_s = new_shapes.get($ni) ?? crash "internal: diff_listeners_wire new"
		match find_mounted_listener(old_listeners, new_s.event, new_s.kind, new_s.policies) {
			Ok(existing_hid) => {
				$mounted = $mounted.append({ event: new_s.event, kind: new_s.kind, policies: new_s.policies, handler_id: existing_hid })
			}
			Err(NotFound) => {
				id = $hid
				$hid = id + 1
				$bytes = emit_listen_bytes($bytes, node_id, id, new_s.event, new_s.kind, new_s.policies)
				$added = $added + 1
				$mounted = $mounted.append({ event: new_s.event, kind: new_s.kind, policies: new_s.policies, handler_id: id })
			}
		}
		$ni = $ni + 1
	}
	($bytes, if ($added == 0) counters else { ..counters, listens: counters.listens + $added }, $hid, $mounted)
}

has_shape_exact : List(ListenerShape), Str, U8, U32 -> Bool
has_shape_exact = |shapes, event, kind, policies| {
	var $i = 0.U64
	while $i < shapes.len() {
		match shapes.get($i) {
			Ok(s) if s.event == event and s.kind == kind and s.policies == policies => return Bool.True
			_ => {}
		}
		$i = $i + 1
	}
	Bool.False
}

has_shape_event : List(ListenerShape), Str -> Bool
has_shape_event = |shapes, event| {
	var $i = 0.U64
	while $i < shapes.len() {
		match shapes.get($i) {
			Ok(s) if s.event == event => return Bool.True
			_ => {}
		}
		$i = $i + 1
	}
	Bool.False
}

listeners_same_shape : List(MountedListener), List(TeaRuntime.Listener(msg)) -> Bool
listeners_same_shape = |old_ls, new_ls| {
	if old_ls.len() != new_ls.len() {
		return Bool.False
	}
	var $i = 0.U64
	while $i < old_ls.len() {
		match (old_ls.get($i), new_ls.get($i)) {
			(Ok(o), Ok(n)) if o.event == n.event and o.kind == n.kind and o.policies == n.policies => {}
			_ => return Bool.False
		}
		$i = $i + 1
	}
	Bool.True
}

has_listener_exact : List(TeaRuntime.Listener(msg)), Str, U8, U32 -> Bool
has_listener_exact = |listeners, event, kind, policies| {
	var $i = 0.U64
	while $i < listeners.len() {
		match listeners.get($i) {
			Ok(l) if l.event == event and l.kind == kind and l.policies == policies => return Bool.True
			_ => {}
		}
		$i = $i + 1
	}
	Bool.False
}

find_mounted_listener : List(MountedListener), Str, U8, U32 -> Try(U32, [NotFound])
find_mounted_listener = |listeners, event, kind, policies| {
	var $i = 0.U64
	while $i < listeners.len() {
		match listeners.get($i) {
			Ok(l) if l.event == event and l.kind == kind and l.policies == policies => return Ok(l.handler_id)
			_ => {}
		}
		$i = $i + 1
	}
	Err(NotFound)
}

# --- Sibling diffing (unkeyed fast path + keyed two-ended LIS algorithm) ---

diff_children : List(U8), DiffTx, MsgCtx(msg), U32, List(Mounted), List(TeaRuntime.VNode(msg)) -> (List(Mounted), List(U8), DiffTx, MsgCtx(msg))
diff_children = |bytes, tx, mctx, parent_id, old_children, new_children| {
	if old_children.is_empty() and new_children.is_empty() {
		return ([], bytes, tx, mctx)
	}
	if has_any_key_mounted(old_children) or has_any_key_vnode(new_children) {
		return diff_children_keyed(bytes, tx, mctx, parent_id, old_children, new_children)
	}
	old_len = old_children.len()
	new_len = new_children.len()
	common = if (old_len < new_len) old_len else new_len
	var $cur_bytes = bytes
	var $cur_tx = tx
	var $cur_mctx = mctx
	var $out = List.with_capacity(new_len)
	var $i = 0.U64
	while $i < common {
		old_c = old_children.get($i) ?? crash "internal: diff_children old"
		new_c = new_children.get($i) ?? crash "internal: diff_children new"
		next_sib = match old_children.get($i + 1) {
			Ok(next_c) => mounted_id(next_c)
			Err(_) => 0
		}
		(mchild, next_b, next_tx, next_mc) = diff_node($cur_bytes, $cur_tx, $cur_mctx, parent_id, next_sib, old_c, new_c)
		$out = $out.append(mchild)
		$cur_bytes = next_b
		$cur_tx = next_tx
		$cur_mctx = next_mc
		$i = $i + 1
	}
	while $i < new_len {
		new_c = new_children.get($i) ?? crash "internal: diff_children mount"
		(mchild, next_b, next_tx, next_mc) = mount_node($cur_bytes, $cur_tx, $cur_mctx, parent_id, 0, new_c)
		$out = $out.append(mchild)
		$cur_bytes = next_b
		$cur_tx = next_tx
		$cur_mctx = next_mc
		$i = $i + 1
	}
	var $r = common
	while $r < old_len {
		old_c = old_children.get($r) ?? crash "internal: diff_children remove"
		(next_b, next_tx, next_mc) = remove_mounted($cur_bytes, $cur_tx, $cur_mctx, old_c)
		$cur_bytes = next_b
		$cur_tx = next_tx
		$cur_mctx = next_mc
		$r = $r + 1
	}
	($out, $cur_bytes, $cur_tx, $cur_mctx)
}

## Two-ended prefix/suffix scan + Longest Increasing Subsequence (LIS) minimal MOVE algorithm
## (same approach popularized by Inferno and Joy).
diff_children_keyed : List(U8), DiffTx, MsgCtx(msg), U32, List(Mounted), List(TeaRuntime.VNode(msg)) -> (List(Mounted), List(U8), DiffTx, MsgCtx(msg))
diff_children_keyed = |bytes, tx, mctx, parent_id, old_children, new_children| {
	old_len = old_children.len()
	new_len = new_children.len()
	var $cur_bytes = bytes
	var $cur_tx = tx
	var $cur_mctx = mctx
	var $prefix = List.with_capacity(new_len)
	var $rev_suffix = []

	var $start = 0.U64
	var $old_end = old_len.to_i64_wrap() - 1
	var $new_end = new_len.to_i64_wrap() - 1

	# 1. Scan matching prefix.
	while $start.to_i64_wrap() <= $old_end and $start.to_i64_wrap() <= $new_end {
		old_c = old_children.get($start) ?? crash "internal: diff_children_keyed prefix old"
		new_c = new_children.get($start) ?? crash "internal: diff_children_keyed prefix new"
		if !can_match_keyed(old_c, new_c) {
			break
		}
		next_sib = match old_children.get($start + 1) {
			Ok(next_c) => mounted_id(next_c)
			Err(_) => 0
		}
		(mchild, next_b, next_tx, next_mc) = diff_node($cur_bytes, $cur_tx, $cur_mctx, parent_id, next_sib, old_c, new_c)
		$prefix = $prefix.append(mchild)
		$cur_bytes = next_b
		$cur_tx = next_tx
		$cur_mctx = next_mc
		$start = $start + 1
	}

	# 2. Scan matching suffix.
	while $old_end >= $start.to_i64_wrap() and $new_end >= $start.to_i64_wrap() {
		old_c = old_children.get($old_end.to_u64_wrap()) ?? crash "internal: diff_children_keyed suffix old"
		new_c = new_children.get($new_end.to_u64_wrap()) ?? crash "internal: diff_children_keyed suffix new"
		if !can_match_keyed(old_c, new_c) {
			break
		}
		next_sib = match $rev_suffix.last() {
			Ok(next_c) => mounted_id(next_c)
			Err(_) => 0
		}
		(mchild, next_b, next_tx, next_mc) = diff_node($cur_bytes, $cur_tx, $cur_mctx, parent_id, next_sib, old_c, new_c)
		$rev_suffix = $rev_suffix.append(mchild)
		$cur_bytes = next_b
		$cur_tx = next_tx
		$cur_mctx = next_mc
		$old_end = $old_end - 1
		$new_end = $new_end - 1
	}

	suffix = reverse_mounted($rev_suffix)
	suffix_anchor = match suffix.first() {
		Ok(first_s) => mounted_id(first_s)
		Err(_) => 0
	}

	# 3. Fast path: all old matched -> mount inserted new middle nodes before suffix_anchor.
	if $start.to_i64_wrap() > $old_end {
		var $mid = []
		var $ni = $start
		while $ni.to_i64_wrap() <= $new_end {
			new_c = new_children.get($ni) ?? crash "internal: diff_children_keyed insert"
			(mchild, next_b, next_tx, next_mc) = mount_node($cur_bytes, $cur_tx, $cur_mctx, parent_id, suffix_anchor, new_c)
			$mid = $mid.append(mchild)
			$cur_bytes = next_b
			$cur_tx = next_tx
			$cur_mctx = next_mc
			$ni = $ni + 1
		}
		return ($prefix.concat($mid).concat(suffix), $cur_bytes, $cur_tx, $cur_mctx)
	}

	# 4. Fast path: all new matched -> remove remaining old middle nodes.
	if $start.to_i64_wrap() > $new_end {
		var $oi = $start
		while $oi.to_i64_wrap() <= $old_end {
			old_c = old_children.get($oi) ?? crash "internal: diff_children_keyed remove"
			(next_b, next_tx, next_mc) = remove_mounted($cur_bytes, $cur_tx, $cur_mctx, old_c)
			$cur_bytes = next_b
			$cur_tx = next_tx
			$cur_mctx = next_mc
			$oi = $oi + 1
		}
		return ($prefix.concat(suffix), $cur_bytes, $cur_tx, $cur_mctx)
	}

	# 5. General middle slice with LIS minimal MOVEs.
	old_mid_len = ($old_end - $start.to_i64_wrap() + 1).to_u64_wrap()
	new_mid_len = ($new_end - $start.to_i64_wrap() + 1).to_u64_wrap()

	# Index keyed new middle items -> list of positions (handles duplicate keys gracefully).
	# Of those without a key, the first of each kind, and for each the next of its kind.
	empty_keys : Dict(Str, List(U64))
	empty_keys = Dict.with_capacity(new_mid_len)
	var $key_to_positions = empty_keys
	empty_kinds : Dict(Str, U64)
	empty_kinds = Dict.empty()
	var $first_of_kind = empty_kinds
	var $next_of_kind = List.repeat(new_mid_len, new_mid_len)
	var $j = new_mid_len
	while $j > 0 {
		$j = $j - 1
		new_c = new_children.get($start + $j) ?? crash "internal: diff_children_keyed index"
		match vnode_key(new_c) {
			Key(k) => {
				prev = $key_to_positions.get(k) ?? []
				$key_to_positions = $key_to_positions.insert(k, [$j].concat(prev))
			}
			NoKey => {
				kind = vnode_kind(new_c)
				$next_of_kind = set_u64($next_of_kind, $j, $first_of_kind.get(kind) ?? new_mid_len)
				$first_of_kind = $first_of_kind.insert(kind, $j)
			}
		}
	}

	# source[new_idx] = old_idx + 1 if matched, 0 if freshly mounted.
	var $source = List.repeat(0.U64, new_mid_len)
	var $new_claimed = List.repeat(Bool.False, new_mid_len)
	empty_patched : Dict(U64, Mounted)
	empty_patched = Dict.with_capacity(new_mid_len)
	var $patched = empty_patched
	var $moved = Bool.False
	var $max_new_pos = 0.U64

	var $oi = 0.U64
	while $oi < old_mid_len {
		old_c = old_children.get($start + $oi) ?? crash "internal: diff_children_keyed mid old"
		found_pos = match mounted_key(old_c) {
			Key(k) => find_unclaimed_by_key($key_to_positions, $new_claimed, new_children, $start, old_c, k)
			NoKey => match $first_of_kind.get(mounted_kind(old_c)) {
				Ok(first) if first < new_mid_len => {
					$first_of_kind = $first_of_kind.insert(mounted_kind(old_c), $next_of_kind.get(first) ?? new_mid_len)
					Ok(first)
				}
				_ => Err(NotFound)
			}
		}
		match found_pos {
			Ok(nj) => {
				$new_claimed = set_bool($new_claimed, nj, Bool.True)
				$source = set_u64($source, nj, $oi + 1)
				if nj >= $max_new_pos {
					$max_new_pos = nj
				} else {
					$moved = Bool.True
				}
				new_c = new_children.get($start + nj) ?? crash "internal: diff_children_keyed mid new"
				# The old node after the middle can have been made anew with the suffix.
				next_sib = if $oi + 1 == old_mid_len {
					suffix_anchor
				} else {
					mounted_id(old_children.get($start + $oi + 1) ?? crash "internal: diff_children_keyed next old")
				}
				(mchild, next_b, next_tx, next_mc) = diff_node($cur_bytes, $cur_tx, $cur_mctx, parent_id, next_sib, old_c, new_c)
				$patched = $patched.insert(nj, mchild)
				$cur_bytes = next_b
				$cur_tx = next_tx
				$cur_mctx = next_mc
			}
			Err(NotFound) => {
				(next_b, next_tx, next_mc) = remove_mounted($cur_bytes, $cur_tx, $cur_mctx, old_c)
				$cur_bytes = next_b
				$cur_tx = next_tx
				$cur_mctx = next_mc
			}
		}
		$oi = $oi + 1
	}

	# Compute LIS over the non-zero values of `source` only if reordering actually occurred.
	keep_in_place = if ($moved) lis_mask($source) else List.repeat(Bool.True, new_mid_len)

	# Walk backwards so `anchor` is always the already-placed right neighbor.
	var $anchor = suffix_anchor
	var $rev_mid = List.with_capacity(new_mid_len)
	var $idx_i = new_mid_len.to_i64_wrap() - 1
	while $idx_i >= 0 {
		nj = $idx_i.to_u64_wrap()
		src = $source.get(nj) ?? 0
		if src == 0 {
			new_c = new_children.get($start + nj) ?? crash "internal: diff_children_keyed mount mid"
			(mchild, next_b, next_tx, next_mc) = mount_node($cur_bytes, $cur_tx, $cur_mctx, parent_id, $anchor, new_c)
			$cur_bytes = next_b
			$cur_tx = next_tx
			$cur_mctx = next_mc
			$anchor = mounted_id(mchild)
			$rev_mid = $rev_mid.append(mchild)
		} else {
			mchild = $patched.get(nj) ?? crash "internal: diff_children_keyed patched mid"
			id = mounted_id(mchild)
			if $moved and !(keep_in_place.get(nj) ?? Bool.False) {
				(next_b, next_tx) = tx_emit_move($cur_bytes, $cur_tx, id, $anchor)
				$cur_bytes = next_b
				$cur_tx = next_tx
			}
			$anchor = id
			$rev_mid = $rev_mid.append(mchild)
		}
		$idx_i = $idx_i - 1
	}

	($prefix.concat(reverse_mounted($rev_mid)).concat(suffix), $cur_bytes, $cur_tx, $cur_mctx)
}

## O(n log n) patience-sorting LIS mask: returns a Bool per slot indicating whether
## that matched index belongs to the longest strictly increasing subsequence of `source`
## (ignoring zeros, which represent newly mounted nodes).
lis_mask : List(U64) -> List(Bool)
lis_mask = |source| {
	n = source.len()
	empty_tails : List(U64)
	empty_tails = []
	var $tails = empty_tails
	var $preds = List.repeat(n, n)
	var $k = 0.U64
	while $k < n {
		val = source.get($k) ?? 0
		if val > 0 {
			# Binary search first tail index whose source value >= val.
			var $lo = 0.U64
			var $hi = $tails.len()
			while $lo < $hi {
				mid = $lo + ($hi - $lo) // 2
				tail_pos = $tails.get(mid) ?? 0
				tail_val = source.get(tail_pos) ?? 0
				if tail_val < val {
					$lo = mid + 1
				} else {
					$hi = mid
				}
			}
			if $lo > 0 {
				$preds = set_u64($preds, $k, $tails.get($lo - 1) ?? n)
			}
			if $lo == $tails.len() {
				$tails = $tails.append($k)
			} else {
				$tails = set_u64($tails, $lo, $k)
			}
		}
		$k = $k + 1
	}
	var $mask = List.repeat(Bool.False, n)
	if !$tails.is_empty() {
		var $cur_pos = $tails.last() ?? n
		while $cur_pos < n {
			$mask = set_bool($mask, $cur_pos, Bool.True)
			next_pos = $preds.get($cur_pos) ?? n
			$cur_pos = next_pos
		}
	}
	$mask
}

can_match_keyed : Mounted, TeaRuntime.VNode(msg) -> Bool
can_match_keyed = |m, v| match (mounted_key(m), vnode_key(v)) {
	(Key(ok), Key(nk)) => ok == nk and same_node_kind(m, v)
	_ => Bool.False
}

find_unclaimed_by_key : Dict(Str, List(U64)), List(Bool), List(TeaRuntime.VNode(msg)), U64, Mounted, Str -> Try(U64, [NotFound])
find_unclaimed_by_key = |key_to_positions, claimed, new_children, start, old_c, k| {
	positions = key_to_positions.get(k) ?? []
	var $i = 0.U64
	while $i < positions.len() {
		pos = positions.get($i) ?? 0
		if !(claimed.get(pos) ?? Bool.True) {
			match new_children.get(start + pos) {
				Ok(new_c) if same_node_kind(old_c, new_c) => return Ok(pos)
				_ => {}
			}
		}
		$i = $i + 1
	}
	Err(NotFound)
}

## What two nodes without keys have in common when one can become the other. No
## tag starts with a space. A fragment is taken apart before this.
vnode_kind : TeaRuntime.VNode(msg) -> Str
vnode_kind = |v| match v {
	TeaRuntime.VNode.Elem({ tag, .. }) => tag
	TeaRuntime.VNode.Text(_) => " text"
	TeaRuntime.VNode.Lazy(_) => " lazy"
	TeaRuntime.VNode.Island(_) => " island"
	TeaRuntime.VNode.Empty | TeaRuntime.VNode.Fragment(_) => " empty"
}

mounted_kind : Mounted -> Str
mounted_kind = |m| match m {
	MElem({ tag, .. }) => tag
	MText(_) => " text"
	MLazy(_) => " lazy"
	MIsland(_) => " island"
	MEmpty(_) => " empty"
}

reverse_mounted : List(Mounted) -> List(Mounted)
reverse_mounted = |items| {
	var $out = List.with_capacity(items.len())
	var $i = items.len().to_i64_wrap() - 1
	while $i >= 0 {
		match items.get($i.to_u64_wrap()) {
			Ok(item) => {
				$out = $out.append(item)
			}
			_ => {}
		}
		$i = $i - 1
	}
	$out
}

set_bool : List(Bool), U64, Bool -> List(Bool)
set_bool = |items, idx, val| match items.set(idx, val) {
	Ok(next) => next
	Err(OutOfBounds) => crash "internal: diff_children_keyed bool index out of bounds"
}

set_u64 : List(U64), U64, U64 -> List(U64)
set_u64 = |items, idx, val| match items.set(idx, val) {
	Ok(next) => next
	Err(OutOfBounds) => crash "internal: diff_children_keyed u64 index out of bounds"
}

has_any_key_mounted : List(Mounted) -> Bool
has_any_key_mounted = |items| {
	var $i = 0.U64
	while $i < items.len() {
		match items.get($i) {
			Ok(m) if mounted_key(m) != NoKey => return Bool.True
			_ => {}
		}
		$i = $i + 1
	}
	Bool.False
}

has_any_key_vnode : List(TeaRuntime.VNode(msg)) -> Bool
has_any_key_vnode = |items| {
	var $i = 0.U64
	while $i < items.len() {
		match items.get($i) {
			Ok(v) if vnode_key(v) != NoKey => return Bool.True
			_ => {}
		}
		$i = $i + 1
	}
	Bool.False
}

# --- Commands, Subscriptions & Ref resolution ---

run_cmds : TeaRuntime.ProgramSpec(model, msg), CheckedProps, List(Str), model, Encoder, FocusNames, U64, Requests(msg), List(TeaRuntime.Cmd(msg)) -> (model, Encoder, U64, Requests(msg), Bool)
run_cmds = |spec, checked, worker_names, start_model, start_enc, focus_map, start_req, start_pending, cmds| {
	var $model = start_model
	var $enc = start_enc
	var $req = start_req
	var $pending = start_pending
	var $changed = Bool.False
	# Process commands in strict left-to-right DFS order using a LIFO stack.
	var $stack = push_cmds_reversed([], cmds)
	while !$stack.is_empty() {
		top_idx = $stack.len() - 1
		current = $stack.get(top_idx)
		$stack = $stack.take_first(top_idx)
		match current {
			Ok(TeaRuntime.Cmd.None) => {}
			Ok(TeaRuntime.Cmd.Batch(items)) => {
				$stack = push_cmds_reversed($stack, items)
			}
			Ok(TeaRuntime.Cmd.Cancel(key)) => {
				(e1, p1) = cancel_by_key($enc, $pending, key)
				$enc = e1
				$pending = p1
			}
			Ok(TeaRuntime.Cmd.Stop(req_id)) => {
				$enc = emit_cancel($enc, req_id)
			}
			Ok(TeaRuntime.Cmd.Exec(eff_cmd)) => {
				$enc = emit_effect_command($enc, checked.media, worker_names, focus_map, eff_cmd)
			}
			Ok(TeaRuntime.Cmd.Send(send_req)) => {
				# Latest cancels any previous live request sharing the same key.
				match send_req.key {
					Key(k) => {
						(e0, p0) = cancel_by_key($enc, $pending, k)
						$enc = e0
						$pending = p0
					}
					NoKey => {}
				}
				match send_req.local_again {
					RunAgain(run) => match run() {
						Ok(msg) => {
							(next_m, next_cmd) = (spec.update)($model, msg)
							$model = next_m
							$changed = Bool.True
							$stack = $stack.append(next_cmd)
						}
						Err(Ignore) => {}
					}
					NoAgain => match refused_here(send_req.data.local_refusal, $pending.open.len(), checked.max_inflight) {
						Refuse(outcome) => match (send_req.on_result)(outcome) {
							Ok(msg) => {
								(next_m, next_cmd) = (spec.update)($model, msg)
								$model = next_m
								$changed = Bool.True
								$stack = $stack.append(next_cmd)
							}
							Err(Ignore) => {}
						}
						AskHost => {
							check_service(checked.media, worker_names, send_req.data.kind, send_req.data.payload)
							req_id = $req
							$req = req_id + 1
							handle_tokens = send_req.data.handles.map(|h| h.token())
							$enc = emit_service_fx($enc, req_id, send_req.data.kind, send_req.progress_ms, handle_tokens, send_req.data.payload)
							$pending = add_request(
								$pending,
								req_id,
								{
									latest_key: send_req.key,
									delivery: send_req.data.policy.delivery,
									on_progress: send_req.on_progress,
									on_result: send_req.on_result,
								},
							)
						}
					}
				}
			}
			Err(_) => {}
		}
	}
	($model, $enc, $req, $pending, $changed)
}

## A request that is answered without the host: its own data is no good, or as
## many are open as `max_inflight` allows. Subscriptions are counted apart,
## because they stay open.
refused_here : [None, Refused(List(U8))], U64, U64 -> [Refuse(EngineHost.ServiceOutcome), AskHost]
refused_here = |local_refusal, open, max_inflight| match local_refusal {
	Refused(why) => Refuse(LocalRefused(why))
	None => if (open < max_inflight) AskHost else Refuse(Refused)
}

push_cmds_reversed : List(TeaRuntime.Cmd(msg)), List(TeaRuntime.Cmd(msg)) -> List(TeaRuntime.Cmd(msg))
push_cmds_reversed = |stack, items| {
	var $out = stack
	var $i = items.len().to_i64_wrap() - 1
	while $i >= 0 {
		match items.get($i.to_u64_wrap()) {
			Ok(cmd) => {
				$out = $out.append(cmd)
			}
			Err(_) => {}
		}
		$i = $i - 1
	}
	$out
}

no_requests : {} -> Requests(msg)
no_requests = |_| { open: IdIndex.empty(), keyed: IdIndex.empty() }

## Cancel the live request that `latest` started under this key.
cancel_by_key : Encoder, Requests(msg), Str -> (Encoder, Requests(msg))
cancel_by_key = |enc, pending, key| match find_keyed(pending, key) {
	Ok(req_id) => (emit_cancel(enc, req_id), drop_request(pending, req_id, Key(key)))
	Err(NotFound) => (enc, pending)
}

find_keyed : Requests(msg), Str -> Try(U64, [NotFound])
find_keyed = |{ keyed, .. }, key| {
	for entry in keyed.get(hash_key(key)) ?? [] {
		if entry.key == key {
			return Ok(entry.req_id)
		}
	}
	Err(NotFound)
}

## `run_cmds` cancels the request before with the same key first, so a key has
## at most one.
add_request : Requests(msg), U64, PendingFx(msg) -> Requests(msg)
add_request = |{ open, keyed }, req_id, entry| {
	open: open.insert({ key: req_id, value: Box.box(entry) }),
	keyed: match entry.latest_key {
		NoKey => keyed
		Key(key) => {
			hash = hash_key(key)
			keyed.insert({ key: hash, value: (keyed.get(hash) ?? []).append({ key, req_id }) })
		}
	},
}

drop_request : Requests(msg), U64, [NoKey, Key(Str)] -> Requests(msg)
drop_request = |{ open, keyed }, req_id, latest_key| {
	open: open.remove(req_id),
	keyed: match latest_key {
		NoKey => keyed
		Key(key) => {
			hash = hash_key(key)
			others = (keyed.get(hash) ?? []).keep_if(|entry| entry.req_id != req_id)
			if (others.is_empty()) keyed.remove(hash) else keyed.insert({ key: hash, value: others })
		}
	},
}

## FNV-1a. A tree index does well with any hash; equal ones only share a list.
hash_key : Str -> U64
hash_key = |key| key.to_utf8().fold(0xcbf29ce484222325, |hash, byte| hash.bitwise_xor(byte.to_u64()).times_wrap(0x100000001b3))

emit_effect_command : Encoder, List(Str), List(Str), FocusNames, Effect.Command -> Encoder
emit_effect_command = |enc, media, worker_names, focus_map, cmd| match cmd {
	ServiceCommand(sc) => {
		data = EngineHost.service_command_data(sc)
		check_service(media, worker_names, data.kind, data.payload)
		emit_service_cmd(enc, data.kind, data.handles.map(|h| h.token()), data.payload)
	}
	ViewTransition(names) => emit_transition(enc, names)
	Focus(name) => emit_named_ref(enc, focus_map, 1, name)
	Blur(name) => emit_named_ref(enc, focus_map, 2, name)
	SelectText(name) => emit_named_ref(enc, focus_map, 3, name)
	ApplyValue(name) => emit_named_ref(enc, focus_map, 4, name)
	FocusInPlace(name) => emit_named_ref(enc, focus_map, 5, name)
	ScrollIntoView(name, props) => match named_node(focus_map, name) {
		Ok(node_id) => emit_scroll_into_view(enc, node_id, props)
		Err(Missing) => enc
	}
	ScrollTo(name, props) => match named_node(focus_map, name) {
		Ok(node_id) => emit_scroll_to(enc, node_id, props)
		Err(Missing) => enc
	}
}

emit_named_ref : Encoder, FocusNames, U8, Str -> Encoder
emit_named_ref = |enc, focus_map, op, name| match named_node(focus_map, name) {
	Ok(node_id) => emit_ref(enc, op, node_id)
	Err(Missing) => enc
}

flatten_subs : TeaRuntime.Sub(msg) -> (List(SubReq(msg)), Bool)
flatten_subs = |root| {
	var $reqs = []
	var $guard = Bool.False
	var $stack = [root]
	var $idx = 0.U64
	while $idx < $stack.len() {
		match $stack.get($idx) {
			Ok(TeaRuntime.Sub.NoSub) => {}
			Ok(TeaRuntime.Sub.GuardLeave(on)) => {
				if on {
					$guard = Bool.True
				}
			}
			Ok(TeaRuntime.Sub.Subs(items)) => {
				$stack = $stack.concat(items)
			}
			Ok(TeaRuntime.Sub.Listen(req)) => {
				$reqs = $reqs.append(req)
			}
			Err(_) => {}
		}
		$idx = $idx + 1
	}
	($reqs, $guard)
}

reconcile_subs : CheckedProps, List(Str), Encoder, U64, List(ActiveSub(msg)), TeaRuntime.Sub(msg) -> (Encoder, U64, List(ActiveSub(msg)), Bool, List(msg))
reconcile_subs = |checked, worker_names, enc, next_req, old_subs, sub_tree| {
	(new_subs, new_guard) = flatten_subs(sub_tree)
	var $enc = enc
	if old_subs.is_empty() and new_subs.is_empty() {
		return ($enc, next_req, [], new_guard, [])
	}
	var $req = next_req
	var $open = old_subs.count_if(|old| old.request != Settled)
	var $next_active = List.with_capacity(new_subs.len())
	var $immediate_msgs = []
	for old in old_subs {
		match find_sub_req(new_subs, old.key) {
			Ok(ns) if ns.data.kind == old.kind and ns.data.payload == old.payload and ns.data.handles.map(|h| h.token()) == old.handles => {}
			_ => match old.request {
				Open(req_id) => {
					$enc = emit_cancel($enc, req_id)
					$open = $open - 1
				}
				Settled => {}
			}
		}
	}
	for ns in new_subs {
		handles = ns.data.handles.map(|h| h.token())
		match find_active_sub_by_key(old_subs, ns.key) {
			Ok(old) if ns.data.kind == old.kind and ns.data.payload == old.payload and handles == old.handles => {
				$next_active = $next_active.append({ ..old, on_result: ns.on_result })
			}
			_ => {
				here = match ns.local_again {
					RunAgain(run) => Here(run())
					NoAgain => match refused_here(ns.data.local_refusal, $open, checked.max_inflight) {
						Refuse(outcome) => Here((ns.on_result)(outcome))
						AskHost => AskHost
					}
				}
				match here {
					Here(said) => {
						match said {
							Ok(m) => {
								$immediate_msgs = $immediate_msgs.append(m)
							}
							Err(Ignore) => {}
						}
						$next_active = $next_active.append({ key: ns.key, request: Settled, kind: ns.data.kind, handles, payload: ns.data.payload, on_result: ns.on_result })
					}
					AskHost => {
						check_service(checked.media, worker_names, ns.data.kind, ns.data.payload)
						req_id = $req
						$req = req_id + 1
						$open = $open + 1
						$enc = emit_service_fx($enc, req_id, ns.data.kind, 0, handles, ns.data.payload)
						$next_active = $next_active.append({ key: ns.key, request: Open(req_id), kind: ns.data.kind, handles, payload: ns.data.payload, on_result: ns.on_result })
					}
				}
			}
		}
	}
	($enc, $req, $next_active, new_guard, $immediate_msgs)
}

find_sub_req : List(SubReq(msg)), Str -> Try(SubReq(msg), [NotFound])
find_sub_req = |subs, key| {
	var $i = 0.U64
	while $i < subs.len() {
		match subs.get($i) {
			Ok(s) if s.key == key => return Ok(s)
			_ => {}
		}
		$i = $i + 1
	}
	Err(NotFound)
}

find_active_sub_by_key : List(ActiveSub(msg)), Str -> Try(ActiveSub(msg), [NotFound])
find_active_sub_by_key = |subs, key| {
	var $i = 0.U64
	while $i < subs.len() {
		match subs.get($i) {
			Ok(s) if s.key == key => return Ok(s)
			_ => {}
		}
		$i = $i + 1
	}
	Err(NotFound)
}

## The subscription of a request. The last answer settles it.
take_active_sub : List(ActiveSub(msg)), U64, Bool -> [Found(ActiveSub(msg), List(ActiveSub(msg))), Missing]
take_active_sub = |subs, req_id, is_last|
	match subs.find_first(|entry| entry.request == Open(req_id)) {
		Err(_) => Missing
		Ok(entry) => Found(entry, if (is_last) subs.map(|one| if (one.request == Open(req_id)) { ..one, request: Settled } else one) else subs)
	}

# --- Inbound payload decoders (mirroring roc-signals Core.roc byte-for-byte) ---

parse_service_answer : List(U8), List(Box(U64)) -> Try((Bool, EngineHost.ServiceFrame), [MalformedAnswer])
parse_service_answer = |record, boxes| {
	(ended, tag_lo, tag_hi) = match record {
		[32, 0, low, high, ..] => (Bool.False, low, high)
		[32, 1, low, high, ..] => (Bool.True, low, high)
		_ => return Err(MalformedAnswer)
	}
	handle_count = (ServiceWire.get_u32(record, 4) ? |_| MalformedAnswer).to_u64()
	body_len = (ServiceWire.get_u32(record, 8) ? |_| MalformedAnswer).to_u64()
	if handle_count != boxes.len() or 12 + body_len != record.len() {
		return Err(MalformedAnswer)
	}
	Ok((
		ended,
		{
			tag: tag_lo.to_u16() + tag_hi.to_u16().shl_wrap(8),
			payload: record.sublist({ start: 12, len: body_len }),
			handles: boxes.map(EngineHost.handle_from_box),
		},
	))
}

decode_transfer_progress : EngineHost.ServiceFrame -> Try(TeaRuntime.ProgressInfo, [NotProgress])
decode_transfer_progress = |{ tag, payload, handles }| {
	if tag != 26 or !handles.is_empty() or payload.len() != 18 {
		return Err(NotProgress)
	}
	dir = payload.get(0) ?? 0
	if dir != 1 and dir != 2 {
		return Err(NotProgress)
	}
	done = ServiceWire.get_u64(payload, 1) ? |_| NotProgress
	total_bytes = ServiceWire.get_u64(payload, 10) ? |_| NotProgress
	total = match payload.get(9) {
		Ok(0) if total_bytes == 0 => Unknown
		Ok(1) => Known(total_bytes)
		_ => return Err(NotProgress)
	}
	Ok({ done, total })
}

decode_event_payload : TeaRuntime.Handler(msg), List(U8) -> Try(msg, [Ignore])
decode_event_payload = |handler, bytes| match handler {
	Tap(msg) => Ok(msg)
	Click(f) => Ok(f(read_click(bytes) ?? crash "contract: malformed click event payload"))
	Text(f) => Ok(f(Str.from_utf8(bytes) ?? crash "contract: text event payload is not UTF-8"))
	Bool(f) => match bytes {
		[0] => Ok(f(Bool.False))
		[1] => Ok(f(Bool.True))
		_ => crash "contract: malformed boolean event payload"
	}
	Key(f) => Ok(f(read_key(bytes) ?? crash "contract: malformed key event payload"))
	Size(f) => Ok(f(read_size(bytes) ?? crash "contract: malformed size event payload"))
	Pointer(f) => Ok(f(read_pointer(bytes) ?? crash "contract: malformed pointer event payload"))
	Files(_) => crash "contract: handle event arrived through non-handle entry point"
}

decode_handles_payload : TeaRuntime.Handler(msg), List(U8), List(Box(U64)) -> Try(msg, [Ignore])
decode_handles_payload = |handler, record, blobs| {
	handles = blobs.map(EngineHost.handle_from_box)
	match handler {
		Files(f) => match GivenInternal.decode(record, handles) {
			Ok(received) => Ok(f(received))
			Err(err) => crash "contract: malformed files event payload: ${FileInternal.format_wire_error(err)}"
		}
		_ => decode_event_payload(handler, record)
	}
}

read_click : List(U8) -> Try(Input.Click, [InvalidClick])
read_click = |bytes| {
	flags = bytes.first() ? |_| InvalidClick
	if flags > 15 {
		return Err(InvalidClick)
	}
	link = match bytes.get(1) ? |_| InvalidClick {
		0 if bytes.len() == 2 => NoLink
		1 => {
			(href, after_href) = ServiceWire.get_str(bytes, 2) ? |_| InvalidClick
			(target, after_target) = ServiceWire.get_str(bytes, after_href) ? |_| InvalidClick
			download = bytes.get(after_target) ? |_| InvalidClick
			if download > 1 or after_target + 1 != bytes.len() {
				return Err(InvalidClick)
			}
			Link({ href, target, download: download == 1 })
		}
		_ => return Err(InvalidClick)
	}
	Ok({
		ctrl: flags.bitwise_and(1) != 0,
		alt: flags.bitwise_and(2) != 0,
		shift: flags.bitwise_and(4) != 0,
		meta: flags.bitwise_and(8) != 0,
		link,
	})
}

read_key : List(U8) -> Try(Input.Key, [InvalidKey])
read_key = |bytes| {
	flags = bytes.first() ? |_| InvalidKey
	if flags.bitwise_and(192) != 0 {
		return Err(InvalidKey)
	}
	(key, next) = ServiceWire.get_str(bytes, 1) ? |_| InvalidKey
	if key.is_empty() {
		return Err(InvalidKey)
	}
	(code, after) = ServiceWire.get_str(bytes, next) ? |_| InvalidKey
	heard = bytes.get(after) ? |_| InvalidKey
	if heard.bitwise_and(224) != 0 {
		return Err(InvalidKey)
	}
	(heard_key, end) = ServiceWire.get_str(bytes, after + 1) ? |_| InvalidKey
	if heard_key.is_empty() or end != bytes.len() {
		return Err(InvalidKey)
	}
	var $chord = Input.Chord.plain(heard_key)
	if heard.bitwise_and(1) != 0 {
		$chord = $chord.with_ctrl()
	}
	if heard.bitwise_and(2) != 0 {
		$chord = $chord.with_alt()
	}
	if heard.bitwise_and(4) != 0 {
		$chord = $chord.with_shift()
	}
	if heard.bitwise_and(8) != 0 {
		$chord = $chord.with_meta()
	}
	if heard.bitwise_and(16) != 0 {
		$chord = $chord.primary()
	}
	Ok({
		key,
		code,
		ctrl: flags.bitwise_and(1) != 0,
		alt: flags.bitwise_and(2) != 0,
		shift: flags.bitwise_and(4) != 0,
		meta: flags.bitwise_and(8) != 0,
		repeat: flags.bitwise_and(16) != 0,
		composing: flags.bitwise_and(32) != 0,
		heard: $chord,
	})
}

read_size : List(U8) -> Try(Layout.Size, [InvalidSize])
read_size = |bytes| {
	if bytes.len() != 8 {
		return Err(InvalidSize)
	}
	width = ServiceWire.get_u32(bytes, 0) ? |_| InvalidSize
	height = ServiceWire.get_u32(bytes, 4) ? |_| InvalidSize
	Ok({ width, height })
}

read_pointer : List(U8) -> Try(Input.Pointer, [InvalidPointer])
read_pointer = |bytes| match bytes {
	[a, b, c, d, kind_byte, button_byte, buttons_low, buttons_high, mods, primary_byte, at_byte, .. as rest] => {
		id = a.to_u32() + b.to_u32().shl_wrap(8) + c.to_u32().shl_wrap(16) + d.to_u32().shl_wrap(24)
		kind = match kind_byte {
			0 => Mouse
			1 => Pen
			2 => Touch
			3 => Other
			_ => return Err(InvalidPointer)
		}
		button = match button_byte {
			0 => None
			1 => Main
			2 => Middle
			3 => Secondary
			4 => Back
			5 => Forward
			encoded => Other(encoded - 1)
		}
		if mods > 15 or primary_byte > 1 {
			return Err(InvalidPointer)
		}
		at = match (at_byte, rest) {
			(0, []) => Outside
			(1, [x_low, x_high, y_low, y_high, .. as text]) => {
				x = x_low.to_u16() + x_high.to_u16().shl_wrap(8)
				y = y_low.to_u16() + y_high.to_u16().shl_wrap(8)
				if x > 10000 or y > 10000 {
					return Err(InvalidPointer)
				}
				(zone, end) = ServiceWire.get_str(text, 0) ? |_| InvalidPointer
				if zone.is_empty() or end != text.len() {
					return Err(InvalidPointer)
				}
				In({ zone, x, y })
			}
			_ => return Err(InvalidPointer)
		}
		Ok({
			id,
			kind,
			button,
			buttons: buttons_low.to_u16() + buttons_high.to_u16().shl_wrap(8),
			modifiers: {
				shift: mods.bitwise_and(1) != 0,
				ctrl: mods.bitwise_and(2) != 0,
				alt: mods.bitwise_and(4) != 0,
				meta: mods.bitwise_and(8) != 0,
			},
			primary: primary_byte == 1,
			at,
		})
	}
	_ => Err(InvalidPointer)
}

# --- Protocol 28 binary wire encoding ---

finish_batch : List(U8) -> List(U8)
finish_batch = |bytes| if (bytes.len() <= 1) bytes.take_first(0) else bytes

## Join two unfinished batches. One that asked for a page transition holds the
## `TRANSITION` first, straight after its flags, where the join can find it.
merge_batches : List(U8), List(U8) -> List(U8)
merge_batches = |a, b| {
	if a.is_empty() {
		return b
	}
	if b.is_empty() {
		return a
	}
	if b.first() == Ok(1) {
		(names, at) = asked_transition(b)
		return ask_transition(a, names).concat(b.drop_first(at))
	}
	a.concat(b.drop_first(1))
}

## The transition types an unfinished batch asked for, and where the rest of its
## commands start.
asked_transition : List(U8) -> (List(Str), U64)
asked_transition = |bytes| {
	if bytes.first() != Ok(1) {
		return ([], 1)
	}
	count = ServiceWire.get_u32(bytes, 2) ?? crash "internal: marked batch without a transition"
	var $names = []
	var $at = 6.U64
	var $i = 0.U32
	while $i < count {
		(name, after) = ServiceWire.get_str(bytes, $at) ?? crash "internal: unreadable transition type"
		$names = $names.append(name)
		$at = after
		$i = $i + 1
	}
	($names, $at)
}

put_transition : List(U8), List(Str) -> List(U8)
put_transition = |bytes, names|
	names.fold(ServiceWire.put_u32(bytes.append(24), names.len().to_u32_wrap()), ServiceWire.put_str)

## Ask for a page transition: a batch holds one, with every type once, in the
## order they were first asked for.
ask_transition : List(U8), List(Str) -> List(U8)
ask_transition = |bytes, names| {
	(asked, at) = asked_transition(bytes)
	types = names.fold(asked, |held, name| if (held.contains(name)) held else held.append(name))
	put_transition([1], types).concat(bytes.drop_first(at))
}

## Finish a batch for the host, which reads the transition as its last command.
seal_batch : List(U8) -> List(U8)
seal_batch = |bytes| {
	if bytes.first() != Ok(1) {
		return bytes
	}
	(names, at) = asked_transition(bytes)
	put_transition([1].concat(bytes.drop_first(at)), names)
}

put_u16 : List(U8), U16 -> List(U8)
put_u16 = |bytes, value| bytes.append(value.to_u8_wrap()).append(value.shr_zf_wrap(8).to_u8_wrap())

put_expanded_name : List(U8), Str -> List(U8)
put_expanded_name = |bytes, local|
	ServiceWire.put_str(bytes.append(0).append(0).append(0).append(0).append(0), local)

put_decl_section : List(U8), U8, List(U8) -> List(U8)
put_decl_section = |bytes, tag, body|
	ServiceWire.put_u32(bytes.append(tag), body.len().to_u32_wrap()).concat(body)

encode_str_list : List(Str) -> List(U8)
encode_str_list = |items|
	items.fold(ServiceWire.put_u32([], items.len().to_u32_wrap()), ServiceWire.put_str)

put_service_envelope : List(U8), List(U64), List(U8) -> List(U8)
put_service_envelope = |bytes, handles, body| {
	with_handles = handles.fold(ServiceWire.put_u32(bytes, handles.len().to_u32_wrap()), ServiceWire.put_u64)
	ServiceWire.put_u32(with_handles, body.len().to_u32_wrap()).concat(body)
}

emit_elem_bytes : List(U8), U32, U32, U32, Str -> List(U8)
emit_elem_bytes = |bytes, id, parent, before, tag|
	bytes
		.append(8)
		|> ServiceWire.put_u32(id)
		|> ServiceWire.put_u32(parent)
		|> ServiceWire.put_u32(before)
		|> put_expanded_name(tag)
		.append(0)

emit_attr_set_bytes : List(U8), U32, Str, Str -> List(U8)
emit_attr_set_bytes = |bytes, id, name, value|
	bytes
		.append(9)
		|> ServiceWire.put_u32(id)
		|> put_expanded_name(name)
		.append(1)
		|> ServiceWire.put_str(value)

emit_attr_remove_bytes : List(U8), U32, Str -> List(U8)
emit_attr_remove_bytes = |bytes, id, name|
	bytes
		.append(9)
		|> ServiceWire.put_u32(id)
		|> put_expanded_name(name)
		.append(0)

emit_textnode_bytes : List(U8), U32, U32, U32, Str -> List(U8)
emit_textnode_bytes = |bytes, id, parent, before, text|
	bytes
		.append(10)
		|> ServiceWire.put_u32(id)
		|> ServiceWire.put_u32(parent)
		|> ServiceWire.put_u32(before)
		|> ServiceWire.put_str(text)

emit_comment_bytes : List(U8), U32, U32, U32 -> List(U8)
emit_comment_bytes = |bytes, id, parent, before|
	bytes
		.append(26)
		|> ServiceWire.put_u32(id)
		|> ServiceWire.put_u32(parent)
		|> ServiceWire.put_u32(before)
		|> ServiceWire.put_str("")

emit_listen_bytes : List(U8), U32, U32, Str, U8, U32 -> List(U8)
emit_listen_bytes = |bytes, id, handler_id, event_type, kind, policies|
	bytes
		.append(11)
		|> ServiceWire.put_u32(id)
		|> ServiceWire.put_u32(handler_id)
		|> ServiceWire.put_str(event_type)
		.append(kind)
		|> ServiceWire.put_u32(policies)

emit_unlisten_bytes : List(U8), U32, Str -> List(U8)
emit_unlisten_bytes = |bytes, id, event_type|
	bytes
		.append(38)
		|> ServiceWire.put_u32(id)
		|> ServiceWire.put_str(event_type)

emit_settext_bytes : List(U8), U32, Str -> List(U8)
emit_settext_bytes = |bytes, id, text|
	bytes
		.append(12)
		|> ServiceWire.put_u32(id)
		|> ServiceWire.put_str(text)

emit_remove_bytes : List(U8), U32 -> List(U8)
emit_remove_bytes = |bytes, id| bytes.append(5) |> ServiceWire.put_u32(id)

emit_move_bytes : List(U8), U32, U32 -> List(U8)
emit_move_bytes = |bytes, id, before| bytes.append(4) |> ServiceWire.put_u32(id) |> ServiceWire.put_u32(before)

emit_prop_bytes : List(U8), U32, U8, Str -> List(U8)
emit_prop_bytes = |bytes, id, prop_id, value|
	bytes
		.append(21)
		|> ServiceWire.put_u32(id)
		.append(prop_id)
		|> ServiceWire.put_str(value)

emit_cancel : Encoder, U64 -> Encoder
emit_cancel = |{ bytes, counters }, req_id| {
	b = bytes.append(14) |> ServiceWire.put_u64(req_id)
	{ bytes: b, counters: { ..counters, fx_cancelled: counters.fx_cancelled + 1 } }
}

emit_ref : Encoder, U8, U32 -> Encoder
emit_ref = |{ bytes, counters }, op, node_id| {
	b = bytes.append(18).append(op) |> ServiceWire.put_u32(node_id)
	{ bytes: b, counters }
}

emit_scroll_into_view : Encoder, U32, { block : Effect.Align, inline : Effect.Align, behavior : Effect.ScrollBehavior } -> Encoder
emit_scroll_into_view = |{ bytes, counters }, node_id, props| {
	b = bytes
		.append(18)
		.append(6)
		|> ServiceWire.put_u32(node_id)
		.append(align_byte(props.block))
		.append(align_byte(props.inline))
		.append(behavior_byte(props.behavior))
	{ bytes: b, counters }
}

emit_scroll_to : Encoder, U32, { top : Effect.Edge, left : Effect.Edge, behavior : Effect.ScrollBehavior } -> Encoder
emit_scroll_to = |{ bytes, counters }, node_id, props| {
	head = bytes.append(18).append(7) |> ServiceWire.put_u32(node_id)
	b = put_edge(put_edge(head, props.top), props.left).append(behavior_byte(props.behavior))
	{ bytes: b, counters }
}

align_byte : Effect.Align -> U8
align_byte = |alignment| match alignment {
	Start => 0
	Center => 1
	End => 2
	Nearest => 3
}

behavior_byte : Effect.ScrollBehavior -> U8
behavior_byte = |behavior| match behavior {
	Auto => 0
	Instant => 1
	Smooth => 2
}

put_edge : List(U8), Effect.Edge -> List(U8)
put_edge = |bytes, edge| match edge {
	Keep => bytes.append(0)
	Start => bytes.append(1)
	End => bytes.append(2)
	Px(offset) => ServiceWire.put_u32(bytes.append(3), offset)
}

emit_transition : Encoder, List(Str) -> Encoder
emit_transition = |{ bytes, counters }, names| { bytes: ask_transition(bytes, names), counters }

emit_guard : Encoder, Bool -> Encoder
emit_guard = |{ bytes, counters }, on| {
	b = bytes.append(25).append(if (on) 1 else 0)
	{ bytes: b, counters: { ..counters, guards: counters.guards + 1 } }
}

emit_service_fx : Encoder, U64, U16, U32, List(U64), List(U8) -> Encoder
emit_service_fx = |{ bytes, counters }, req_id, kind, progress_ms, handles, body| {
	b = bytes
		.append(32)
		|> ServiceWire.put_u64(req_id)
		|> put_u16(kind)
		|> ServiceWire.put_u32(progress_ms)
		|> put_service_envelope(handles, body)
	{ bytes: b, counters: { ..counters, fx_issued: counters.fx_issued + 1 } }
}

emit_service_cmd : Encoder, U16, List(U64), List(U8) -> Encoder
emit_service_cmd = |{ bytes, counters }, kind, handles, body| {
	b = bytes
		.append(33)
		|> put_u16(kind)
		|> put_service_envelope(handles, body)
	{ bytes: b, counters: { ..counters, service_cmds: counters.service_cmds + 1 } }
}

# --- Work record (59 counters, 476 bytes, mutated in place on host reuse) ---

work_counter_count : U64
work_counter_count = 59

work_buf_len : U64
work_buf_len = 4 + work_counter_count * 8

init_work_buf : () -> List(U8)
init_work_buf = || set_u8(List.repeat(0.U8, work_buf_len), 0, work_counter_count.to_u8_wrap())

write_work_record : List(U8), Counters -> List(U8)
write_work_record = |wbuf, c| {
	buf = if (wbuf.len() >= work_buf_len) wbuf else init_work_buf()
	buf
		|> set_counter(4, c.moves)
		|> set_counter(5, c.removes)
		|> set_counter(8, c.elems)
		|> set_counter(9, c.attrs)
		|> set_counter(10, c.textnodes)
		|> set_counter(11, c.listens)
		|> set_counter(12, c.settexts)
		|> set_counter(30, c.turns)
		|> set_counter(32, c.fx_issued)
		|> set_counter(33, c.fx_delivered)
		|> set_counter(36, c.fx_cancelled)
		|> set_counter(40, c.service_cmds)
		|> set_counter(42, c.props)
		|> set_counter(46, c.guards)
		|> set_counter(47, c.fx_progress)
		|> set_counter(48, c.comments)
}

set_u8 : List(U8), U64, U8 -> List(U8)
set_u8 = |buf, at, byte| match buf.set(at, byte) {
	Ok(next) => next
	Err(OutOfBounds) => crash "internal: work buffer index out of bounds"
}

set_counter : List(U8), U64, U64 -> List(U8)
set_counter = |buf, index, value| {
	at = 4 + 8 * index
	buf
		|> set_u8(at, value.to_u8_wrap())
		|> set_u8(at + 1, value.shr_zf_wrap(8).to_u8_wrap())
		|> set_u8(at + 2, value.shr_zf_wrap(16).to_u8_wrap())
		|> set_u8(at + 3, value.shr_zf_wrap(24).to_u8_wrap())
		|> set_u8(at + 4, value.shr_zf_wrap(32).to_u8_wrap())
		|> set_u8(at + 5, value.shr_zf_wrap(40).to_u8_wrap())
		|> set_u8(at + 6, value.shr_zf_wrap(48).to_u8_wrap())
		|> set_u8(at + 7, value.shr_zf_wrap(56).to_u8_wrap())
}

# --- Unit tests ---

## Helper to build a full element VNode concisely in tests.
t_elem = |tag, key, attrs, props, listeners, focus_name, children|
	TeaRuntime.elem({ tag, key, attrs, props, listeners, focus_name, children })

## Helper to count occurrences of an opcode in a simple batch (for unit assertions).
has_opcode_bytes : List(U8), List(U8) -> Bool
has_opcode_bytes = |haystack, needle| {
	if needle.is_empty() or needle.len() > haystack.len() {
		return Bool.False
	}
	var $i = 0.U64
	while $i + needle.len() <= haystack.len() {
		if haystack.sublist({ start: $i, len: needle.len() }) == needle {
			return Bool.True
		}
		$i = $i + 1
	}
	Bool.False
}

## Declarations emit exact sections [2, 6, 10, 11, 12, 14] in host order.
expect {
	bytes = TeaRuntime.encode_declarations({ storage_keys: ["k"], media: ["(color)"], zone_days: 7, session_keys: ["s"], env_vars: ["E"] })
	var $at = 0.U64
	var $tags = []
	while $at < bytes.len() {
		tag = bytes.get($at) ?? 255
		len = (ServiceWire.get_u32(bytes, $at + 1) ?? 0).to_u64()
		$tags = $tags.append(tag)
		$at = $at + 5 + len
	}
	$tags == [2, 6, 10, 11, 12, 14] and $at == bytes.len()
}

## Unkeyed diffing, attr/prop add+change+clear, stable LISTEN swap (0 bytes), and UNLISTEN (opcode 38).
expect {
	prog = TeaRuntime.program({
		props: {},
		init: |_| (0.U64, TeaRuntime.none()),
		update: |n, msg| match msg {
			Bump => (n + 1, TeaRuntime.none())
		},
		view: |n|
			t_elem(
				"gui-column",
				NoKey,
				[],
				[],
				[],
				Unnamed,
				[
					t_elem(
						"ui-status-text",
						NoKey,
						[{ name: "text", value: n.to_str() }],
						if (n < 2) [{ id: 1, value: n.to_str() }] else [],
						if (n == 0) [{ event: "hover", kind: 0, policies: 0, handler: Tap(Bump) }] else [],
						Unnamed,
						[],
					),
					t_elem(
						"ui-button",
						NoKey,
						if (n == 0) [{ name: "enabled", value: "false" }] else [],
						[],
						[{ event: "click", kind: 10, policies: 0, handler: Click(|_| Bump) }],
						Unnamed,
						[TeaRuntime.text("Bump")],
					),
				],
			),
		subscriptions: |_| TeaRuntime.no_sub(),
	})
	d = Program.driver(prog)
	(s0, b0, w0) = (d.init)([])
	# n: 0 -> 1: removes "hover" listener (UNLISTEN 38 on node 2), clears "enabled" attr, swaps "click" with 0 LISTENs!
	(s1, b1, w1) = (d.event)(s0, b0, w0, 3, 2, [0, 0])
	# n: 1 -> 2: removes prop 1 ("value"), emits ATTR presence 0 on node 2!
	(s2, b2, w2) = (d.event)(s1, b1, w1, 3, 2, [0, 0])
	# Removed "hover" listener must no longer fire!
	(s3, b3, _w3) = (d.event)(s2, b2, w2, 2, 1, [])
	unlisten_hover = ServiceWire.put_str(ServiceWire.put_u32([38], 2), "hover")
	s0.counters.elems == 3
		and s0.counters.listens == 2
		and has_opcode_bytes(b1, unlisten_hover)
		and s1.counters.listens == 2
		and s2.counters.listens == 2
		and Box.unbox(s2.model) == 2
		and has_opcode_bytes(b2, ServiceWire.put_str([0, 0, 0, 0, 0], "value").append(0))
		and b3.is_empty()
		and s3.counters.turns == 3
}

## Keyed sibling diffing uses LIS for minimal MOVEs:
## [a, b, c] -> [c, a, b] emits ONLY 1 MOVE (c before a), NOT 2!
## [a, b, c] -> [a, x, b, c] hits prefix+suffix fast path: 1 ELEM, 0 MOVEs!
expect {
	prog = TeaRuntime.program({
		props: {},
		init: |_| (["a", "b", "c"], TeaRuntime.none()),
		update: |_, Set(xs)| (xs, TeaRuntime.none()),
		view: |xs|
			t_elem(
				"gui-column",
				NoKey,
				[],
				[],
				[
					{
						event: "set",
						kind: 1,
						policies: 0,
						handler: Text(|raw| Set(if (raw.is_empty()) [] else raw.split_on(","))),
					},
				],
				Unnamed,
				xs.map(|k| t_elem("ui-text", Key(k), [], [], [], Unnamed, [TeaRuntime.text(k)])),
			),
		subscriptions: |_| TeaRuntime.no_sub(),
	})
	d = Program.driver(prog)
	(s0, b0, w0) = (d.init)([])
	# Rotate [a, b, c] -> [c, a, b]: LIS is [a, b], so moves == 1!
	(s1, b1, w1) = (d.event)(s0, b0, w0, 1, 1, "c,a,b".to_utf8())
	# Insert x in middle [c, a, b] -> [c, x, a, b]: prefix c, suffix [a, b], 0 MOVEs!
	(s2, b2, w2) = (d.event)(s1, b1, w1, 1, 1, "c,x,a,b".to_utf8())
	# Remove a and b -> [c, x]: 2 removes, 0 MOVEs!
	(s3, _b3, _w3) = (d.event)(s2, b2, w2, 1, 1, "c,x".to_utf8())
	ids_of = |st| match st.mounted {
		MElem({ children, .. }) => children.map(mounted_id)
		_ => []
	}
	ids_of(s0) == [2, 4, 6]
		and ids_of(s1) == [6, 2, 4]
		and s1.counters.moves == 1
		and s1.counters.removes == 0
		and ids_of(s2) == [6, 8, 2, 4]
		and s2.counters.elems == s1.counters.elems + 1
		and s2.counters.moves == 1
		and ids_of(s3) == [6, 8]
		and s3.counters.removes == 2
		and s3.counters.moves == 1
}

## LIS handles general middle reorder [a, b, c, d, e] -> [a, d, b, c, e] with 1 MOVE.
expect {
	prog = TeaRuntime.program({
		props: {},
		init: |_| (["a", "b", "c", "d", "e"], TeaRuntime.none()),
		update: |_, Set(xs)| (xs, TeaRuntime.none()),
		view: |xs|
			t_elem(
				"gui-column",
				NoKey,
				[],
				[],
				[{ event: "set", kind: 1, policies: 0, handler: Text(|raw| Set(raw.split_on(","))) }],
				Unnamed,
				xs.map(|k| t_elem("ui-row", Key(k), [], [], [], Unnamed, [])),
			),
		subscriptions: |_| TeaRuntime.no_sub(),
	})
	d = Program.driver(prog)
	(s0, b0, w0) = (d.init)([])
	(s1, _b1, _w1) = (d.event)(s0, b0, w0, 1, 1, "a,d,b,c,e".to_utf8())
	ids_of = |st| match st.mounted {
		MElem({ children, .. }) => children.map(mounted_id)
		_ => []
	}
	ids_of(s0) == [2, 3, 4, 5, 6]
		and ids_of(s1) == [2, 5, 3, 4, 6]
		and s1.counters.moves == 1
		and s1.counters.removes == 0
}

## `lazy` skips calling the thunk when the key matches, emits 0 bytes, and preserves live handlers!
expect {
	prog = TeaRuntime.program({
		props: {},
		init: |_| ({ count: 0.U64, label: "v1" }, TeaRuntime.none()),
		update: |m, msg| match msg {
			Bump => ({ ..m, count: m.count + 1 }, TeaRuntime.none())
			Relabel(l) => ({ ..m, label: l }, TeaRuntime.none())
		},
		view: |m|
			t_elem(
				"gui-column",
				NoKey,
				[],
				[],
				[{ event: "label", kind: 1, policies: 0, handler: Text(|l| Relabel(l)) }],
				Unnamed,
				[
					TeaRuntime.text(m.count.to_str()),
					TeaRuntime.lazy(
						m.label,
						|| {
							if m.count > 0 and m.label == "v1" {
								crash "lazy thunk must NOT run when key is unchanged"
							}
							t_elem(
								"ui-button",
								NoKey,
								[{ name: "title", value: m.label }],
								[],
								[{ event: "click", kind: 10, policies: 0, handler: Tap(Bump) }],
								Unnamed,
								[],
							)
						},
					),
				],
			),
		subscriptions: |_| TeaRuntime.no_sub(),
	})
	d = Program.driver(prog)
	(s0, b0, w0) = (d.init)([])
	# Bump count while key "v1" stays equal -> thunk MUST NOT run (would crash)!
	(s1, b1, w1) = (d.event)(s0, b0, w0, 3, 2, [0, 0])
	# Handler inside skipped lazy subtree STILL fires on the next click!
	(s2, b2, w2) = (d.event)(s1, b1, w1, 3, 2, [0, 0])
	# Changing key to "v2" DOES run the thunk and updates the title attr!
	(s3, b3, _w3) = (d.event)(s2, b2, w2, 1, 1, "v2".to_utf8())
	Box.unbox(s1.model).count == 1
		and Box.unbox(s2.model).count == 2
		and s1.counters.settexts == 1
		and s1.counters.attrs == s0.counters.attrs
		and s1.counters.listens == s0.counters.listens
		and s3.counters.attrs == s0.counters.attrs + 1
		and Str.from_utf8_lossy(b3).contains("v2")
}

## `empty` mounts a COMMENT node, patches to an element, and back cleanly.
expect {
	prog = TeaRuntime.program({
		props: {},
		init: |_| (Bool.False, TeaRuntime.none()),
		update: |on, _| (!on, TeaRuntime.none()),
		view: |on|
			t_elem(
				"gui-column",
				NoKey,
				[],
				[],
				[{ event: "toggle", kind: 0, policies: 0, handler: Tap(Toggle) }],
				Unnamed,
				[if (on) TeaRuntime.text("shown") else TeaRuntime.empty()],
			),
		subscriptions: |_| TeaRuntime.no_sub(),
	})
	d = Program.driver(prog)
	(s0, b0, w0) = (d.init)([])
	(s1, b1, w1) = (d.event)(s0, b0, w0, 1, 1, [])
	(s2, _b2, _w2) = (d.event)(s1, b1, w1, 1, 1, [])
	s0.counters.comments == 1
		and s1.counters.textnodes == 1
		and s1.counters.removes == 1
		and s2.counters.comments == 2
		and s2.counters.removes == 2
}

## `latest` cancels prior in-flight request with same key; `cancel` cancels explicitly;
## `focus_map` resolves `Focus`/`Blur`/`ScrollIntoView` AFTER tree diffing.
expect {
	make_ask = |tag| EngineHost.service_ask(
		{
			kind: 99,
			payload: [tag],
			handles: [],
			policy: { dispose: Cancel, supersede: Cancel, keep_current: Allow, delivery: OneShot, exclusive: 0 },
			local_refusal: None,
		},
		|outcome| match outcome {
			Answered({ payload, .. }) => Ok(Str.from_utf8_lossy(payload))
			_ => Err(Fail)
		},
	)
	prog = TeaRuntime.program({
		props: {},
		init: |_| (Bool.False, TeaRuntime.latest("search", make_ask(1), |_| Got("1"))),
		update: |_, msg| match msg {
			Refetch => (Bool.True, TeaRuntime.batch([TeaRuntime.latest("search", make_ask(2), |_| Got("2")), TeaRuntime.exec(Focus("input"))]))
			Drop => (Bool.False, TeaRuntime.cancel("search"))
			Got(_) => (Bool.True, TeaRuntime.none())
		},
		view: |show_input|
			t_elem(
				"gui-column",
				NoKey,
				[],
				[],
				[
					{ event: "refetch", kind: 0, policies: 0, handler: Tap(Refetch) },
					{ event: "drop", kind: 0, policies: 0, handler: Tap(Drop) },
				],
				Unnamed,
				if (show_input) [t_elem("ui-textfield", NoKey, [], [], [], Named("input"), [])] else [],
			),
		subscriptions: |_| TeaRuntime.no_sub(),
	})
	d = Program.driver(prog)
	(s0, b0, w0) = (d.init)([])
	# Refetch mounts textfield (node 2) with focus name "input", cancels req 1, starts req 2, and emits REF Focus(2)!
	(s1, b1, w1) = (d.event)(s0, b0, w0, 1, 1, [])
	# Drop cancels req 2!
	(s2, b2, _w2) = (d.event)(s1, b1, w1, 1, 2, [])
	has_opcode_bytes(b1, ServiceWire.put_u64([14], 1))
		and has_opcode_bytes(b1, ServiceWire.put_u32([18, 1], 2))
		and has_opcode_bytes(b2, ServiceWire.put_u64([14], 2))
		and s0.counters.fx_issued == 1
		and s1.counters.fx_cancelled == 1
		and s1.counters.fx_issued == 2
		and s2.counters.fx_cancelled == 2
		and s2.pending_fx.open.len() == 0
}

## `send_with_progress` decodes non-final tag-26 progress frames without retiring the request.
expect {
	dl_ask = EngineHost.service_ask(
		{
			kind: 88,
			payload: [],
			handles: [],
			policy: { dispose: Keep, supersede: Cancel, keep_current: Allow, delivery: OneShotWithProgress, exclusive: 0 },
			local_refusal: None,
		},
		|outcome| match outcome {
			Answered({ payload, .. }) => Ok(Str.from_utf8_lossy(payload))
			_ => Err(Fail)
		},
	)
	prog = TeaRuntime.program({
		props: {},
		init: |_| (
			"start",
			TeaRuntime.send_with_progress(
				dl_ask,
				{
					every_ms: 50,
					on_progress: |{ done, total }| match total {
						Known(t) => Prog("${done.to_str()}/${t.to_str()}")
						Unknown => Prog(done.to_str())
					},
					on_result: |res| match res {
						Ok(s) => Done(s)
						Err(_) => Done("err")
					},
				},
			),
		),
		update: |_, msg| match msg {
			Prog(s) => (s, TeaRuntime.none())
			Done(s) => ("done:${s}", TeaRuntime.none())
		},
		view: |s| TeaRuntime.text(s),
		subscriptions: |_| TeaRuntime.no_sub(),
	})
	d = Program.driver(prog)
	(s0, b0, w0) = (d.init)([])
	# Non-final tag-26 transfer progress record: 32, ended=0, tag=26, handles=0, len=18, dir=2, done=50, flag=1, total=100
	prog_body = ServiceWire.put_u64(ServiceWire.put_u64([2.U8], 50).append(1), 100)
	prog_record = ServiceWire.put_u32([32, 0, 26, 0, 0, 0, 0, 0], 18).concat(prog_body)
	c1 = (d.collect)(s0, 1, prog_record, [])
	(s1, b1, w1) = (d.settle)(c1, b0, w0)
	# Final answer retires the request!
	final_record = ServiceWire.put_u32([32, 1, 9, 0, 0, 0, 0, 0], 2).concat("ok".to_utf8())
	c2 = (d.collect)(s1, 1, final_record, [])
	(s2, _b2, _w2) = (d.settle)(c2, b1, w1)
	Box.unbox(s1.model) == "50/100"
		and s1.pending_fx.open.len() == 1
		and Box.unbox(s2.model) == "done:ok"
		and s2.pending_fx.open.len() == 0
}

## `Sub` diffing + `GuardLeave` (emits GUARD 25 only when effective Bool changes) +
## `collect` batching (multiple answers update model; `settle` diffs ONCE).
expect {
	interval_ask = |ms| EngineHost.service_ask(
		{
			kind: 4,
			payload: ServiceWire.put_u32([], ms),
			handles: [],
			policy: { dispose: Cancel, supersede: Cancel, keep_current: Allow, delivery: Subscription, exclusive: 0 },
			local_refusal: None,
		},
		|outcome| match outcome {
			Answered({ tag: 5, payload, .. }) => ServiceWire.get_i64(payload, 0)
			_ => Err(Fail)
		},
	)
	prog = TeaRuntime.program({
		props: {},
		init: |_| ({ ticks: 0.U64, running: Bool.True }, TeaRuntime.none()),
		update: |m, Tick| ({ ticks: m.ticks + 1, running: m.ticks + 1 < 2 }, TeaRuntime.none()),
		view: |m| TeaRuntime.text("ticks=${m.ticks.to_str()}"),
		subscriptions: |m|
			if m.running {
				TeaRuntime.subs([TeaRuntime.listen("clk", interval_ask(47), |_| Tick), TeaRuntime.guard_leave(Bool.True)])
			} else {
				TeaRuntime.no_sub()
			},
	})
	d = Program.driver(prog)
	(s0, b0, w0) = (d.init)([])
	tick_rec = |ms| ServiceWire.put_i64([32, 0, 5, 0, 0, 0, 0, 0, 8, 0, 0, 0], ms)
	c1 = (d.collect)(s0, 1, tick_rec(100), [])
	c2 = (d.collect)(c1, 1, tick_rec(147), [])
	(s1, b1, _w1) = (d.settle)(c2, b0, w0)
	s0.guard.told
		and s0.counters.guards == 1
		and Box.unbox(c1.model).ticks == 1
		and c1.counters.settexts == 0
		and Box.unbox(c2.model).ticks == 2
		and c2.counters.settexts == 0
		and s1.counters.settexts == 1
		and s1.counters.fx_cancelled == 1
		and s1.counters.guards == 2
		and !s1.guard.told
		and s1.active_subs.is_empty()
		and Str.from_utf8_lossy(b1).contains("ticks=2")
}

## `Environment.snapshot` declarations are attached in `collect` and validated identically to ProgramCore.
expect {
	props : Boot.ProgramProps
	props = { media: ["(color)"], storage_keys: ["theme"], session_keys: ["draft"] }
	prog = TeaRuntime.program({
		props,
		init: |_| (
			"waiting",
			TeaRuntime.send(
				Environment.snapshot({}),
				|res| match res {
					Ok(fresh) => Got(fresh.storage.fold("", |text, (k, v)| "${text}${k}=${v}"))
					Err(_) => Got("err")
				},
			),
		),
		update: |_, Got(s)| (s, TeaRuntime.none()),
		view: |s| TeaRuntime.text(s),
		subscriptions: |_| TeaRuntime.no_sub(),
	})
	facts : Boot.Facts
	facts = { url: "/", now_ms: 1, seed: 2, media: [("(color)", Bool.True)], storage: [("theme", "dark")], session: [] }
	body = Boot.write_snapshot(facts)
	answer = ServiceWire.put_u32([32, 1, 31, 0, 0, 0, 0, 0], body.len().to_u32_wrap()).concat(body)
	d = Program.driver(prog)
	(s0, b0, w0) = (d.init)([])
	c1 = (d.collect)(s0, 1, answer, [])
	(s1, _b1, _w1) = (d.settle)(c1, b0, w0)
	Box.unbox(s1.model) == "theme=dark"
}

## Inbound payload decoders match roc-signals Core.roc wire formats (Click, Key, Bool, Size, Pointer, Files).
expect {
	click_ok = match decode_event_payload(Click(|c| c), ServiceWire.put_str(ServiceWire.put_str([3, 1], "https://x"), "_blank").append(0)) {
		Ok({ ctrl: Bool.True, alt: Bool.True, shift: Bool.False, meta: Bool.False, link: Link({ href: "https://x", target: "_blank", download: Bool.False }) }) => Bool.True
		_ => Bool.False
	}
	bool_ok = decode_event_payload(Bool(|b| b), [1]) == Ok(Bool.True) and decode_event_payload(Bool(|b| b), [0]) == Ok(Bool.False)
	size_ok = decode_event_payload(Size(|s| s), ServiceWire.put_u32(ServiceWire.put_u32([], 800), 600)) == Ok({ width: 800, height: 600 })
	# Build valid key payload: flags=1(ctrl), key="a", code="KeyA", heard=17(ctrl|primary), heard_key="a"
	real_key_bytes = ServiceWire.put_str(ServiceWire.put_str(ServiceWire.put_str([1], "a"), "KeyA").append(17), "a")
	key_ok = match decode_event_payload(Key(|k| k), real_key_bytes) {
		Ok({ key: "a", code: "KeyA", ctrl: Bool.True, alt: Bool.False, shift: Bool.False, meta: Bool.False, repeat: Bool.False, composing: Bool.False, .. }) => Bool.True
		_ => Bool.False
	}
	ptr_bytes = ServiceWire.put_str([7, 0, 0, 0, 0, 1, 1, 0, 1, 1, 1, 100, 0, 200, 0], "canvas")
	ptr_ok = match decode_event_payload(Pointer(|p| p), ptr_bytes) {
		Ok({ id: 7, kind: Mouse, button: Main, buttons: 1, modifiers: { shift: Bool.True, ctrl: Bool.False, alt: Bool.False, meta: Bool.False }, primary: Bool.True, at: In({ zone: "canvas", x: 100, y: 200 }) }) => Bool.True
		_ => Bool.False
	}
	files_ok = match decode_handles_payload(Files(|r| r.refused), [0, 0, 0, 0, 2, 0, 0, 0], []) {
		Ok(2) => Bool.True
		_ => Bool.False
	}
	click_ok and bool_ok and size_ok and key_ok and ptr_ok and files_ok
}

## Live Signals-inside-TEA island: mounts a real EngineHost store program with `with_root_ingress`
## inside a `TeaRuntime.program`, pushes TEA props -> Signals, routes click inside island,
## receives `on_emit` Signals -> TEA msg, updates TEA model, and unmounts cleanly!
IslandTestTag := [TeaIslandTest]

island_test_store = Engine.store(
	IslandTestTag.TeaIslandTest,
	{
		label: Engine.cell("init"),
		emit: Engine.outbox_cell({}),
	}.Engine.Cells,
)

island_test_cells : {
	label : Engine.Cell(_, Str),
	emit : Engine.OutboxCell(_, Str),
}
island_test_cells = island_test_store.cells()

expect {
	raw_island = EngineHost.program_raw_store(
		{},
		|_| {
			start: island_test_store.sending([
				island_test_cells.emit.sent_by(
					Engine.on_post(
						|msg| [Engine.command(EngineHost.service_command({ kind: TeaRuntime.island_emit_kind, payload: msg.to_utf8(), handles: [] }))],
						Engine.ignore({}),
					),
				),
			]),
			view: Engine.element(
				"gui-column",
				[],
				[
					Engine.element(
						"ui-button",
						[
							Engine.on_click(
								Engine.handle_by(island_test_cells.label.signal(), |lbl, _| [island_test_cells.emit.post("from:${lbl}")]),
							),
						],
						[Engine.text_s(island_test_cells.label.signal())],
					),
				],
			),
		},
	)
	island_prog = EngineHost.with_root_ingress(
		raw_island,
		{
			expect_initial: Bool.False,
			decode: |_phase, bytes, _handles| Ok(Str.from_utf8_lossy(bytes)),
			handler: Engine.handle(|text| [island_test_cells.label.set(text)]),
		},
	)
	mount_fn = TeaRuntime.island_from_engine(island_prog)

	tea_prog = TeaRuntime.program({
		props: {},
		init: |_| ({ prop: "hello", heard: "", show: Bool.True }, TeaRuntime.none()),
		update: |m, msg| match msg {
			SetProp(p) => ({ ..m, prop: p }, TeaRuntime.none())
			Heard(h) => ({ ..m, heard: h }, TeaRuntime.none())
			Hide => ({ ..m, show: Bool.False }, TeaRuntime.none())
		},
		view: |m|
			t_elem(
				"gui-column",
				NoKey,
				[],
				[],
				[
					{ event: "prop", kind: 1, policies: 0, handler: Text(|p| SetProp(p)) },
					{ event: "hide", kind: 0, policies: 0, handler: Tap(Hide) },
				],
				Unnamed,
				if m.show {
					[
						TeaRuntime.text(m.heard),
						TeaRuntime.island_raw({ key: "counter-island", props: m.prop.to_utf8(), mount: mount_fn, on_emit: |b| Heard(Str.from_utf8_lossy(b)) }),
					]
				} else {
					[]
				},
			),
		subscriptions: |_| TeaRuntime.no_sub(),
	})

	d = Program.driver(tea_prog)
	# 1. Mount TEA + island (node 1 = root, node 2 = heard text, node 3 = island placeholder, slot 1 -> island nodes start at 1_048_577).
	(s0, b0, w0) = (d.init)([])
	# 2. Push new prop "world" from TEA -> Signals island via deliver_ingress!
	(s1, b1, w1) = (d.event)(s0, b0, w0, 1, 1, "world".to_utf8())
	# 3. Click the island's button (node 1_048_576 + 2 = 1_048_578, handler 0) -> island emits "from:world" -> TEA updates heard!
	(s2, b2, w2) = (d.event)(s1, b1, w1, island_node_stride + 2, 0, [0, 0])
	# 4. Hide island -> removes island from state.islands!
	(s3, _b3, _w3) = (d.event)(s2, b2, w2, 1, 2, [])
	s0.islands.len() == 1
		and Str.from_utf8_lossy(b0).contains("hello")
		and Str.from_utf8_lossy(b1).contains("world")
		and Box.unbox(s2.model).heard == "from:world"
		and Str.from_utf8_lossy(b2).contains("from:world")
		and s3.islands.len() == 0
}

## A host's answer opens with 32, says whether it is the last, and has no byte
## more or less than it says.
expect {
	valid = [32.U8, 0, 2, 1, 0, 0, 0, 0, 1, 0, 0, 0, 42]
	read = parse_service_answer(valid, []).map_ok(|(ended, { tag, payload, .. })| (ended, tag, payload))
	bad = [
		valid.set(0, 31) ?? [],
		valid.set(1, 2) ?? [],
		valid.set(4, 1) ?? [],
		valid.take_first(11),
		valid.drop_last(1),
		valid.append(0),
	]
	read == Ok((Bool.False, 258, [42])) and bad.all(|record| parse_service_answer(record, []).is_err())
}

## A key has one open request. Dropping it frees the key and leaves the others.
expect {
	entry = |key| { latest_key: Key(key), delivery: OneShot, on_progress: NoProgress, on_result: |_| Ok({}) }
	three = ["a", "b", "c"].fold((1, no_requests({})), |(id, all), key| (id + 1, add_request(all, id, entry(key)))).1
	two = drop_request(three, 2, Key("b"))
	find_keyed(three, "b") == Ok(2)
		and find_keyed(two, "b") == Err(NotFound)
		and find_keyed(two, "a") == Ok(1)
		and find_keyed(two, "c") == Ok(3)
		and two.open.len() == 2
		and two.keyed.len() == 2
}

## Keys that share a hash stay apart.
expect {
	crowded : Requests({})
	crowded = { open: IdIndex.empty(), keyed: IdIndex.empty().insert({ key: hash_key("a"), value: [{ key: "other", req_id: 7 }, { key: "a", req_id: 8 }] }) }
	left = drop_request(crowded, 8, Key("a"))
	find_keyed(crowded, "a") == Ok(8)
		and find_keyed(left, "a") == Err(NotFound)
		and left.keyed.get(hash_key("a")) == Ok([{ key: "other", req_id: 7 }])
}

## A subscription that is refused without the host says so once, whether an event
## or an answer declared it, and again only when it is declared anew.
expect {
	policy : EngineHost.ServicePolicy
	policy = { dispose: Cancel, supersede: Cancel, keep_current: Allow, delivery: Subscription, exclusive: 0 }
	refused = EngineHost.service_ask(
		{ kind: 4, payload: [1], handles: [], policy, local_refusal: Refused([9]) },
		|outcome| match outcome {
			LocalRefused(why) => Err(why)
			_ => Ok({})
		},
	)
	ask = EngineHost.service_ask({ kind: 9, payload: [], handles: [], policy: { ..policy, delivery: OneShot }, local_refusal: None }, |_| Ok({}))
	prog = TeaRuntime.program({
		props: {},
		init: |_| ({ on: Bool.False, said: [] }, TeaRuntime.send(ask, |_| Listen(Bool.True))),
		update: |m, msg| match msg {
			Listen(on) => ({ ..m, on }, TeaRuntime.none())
			Heard(why) => ({ ..m, said: m.said.append(why) }, TeaRuntime.none())
		},
		view: |m| t_elem(
			"gui-column",
			NoKey,
			[],
			[],
			[
				{ event: "on", kind: 0, policies: 0, handler: Tap(Listen(Bool.True)) },
				{ event: "off", kind: 0, policies: 0, handler: Tap(Listen(Bool.False)) },
			],
			Unnamed,
			[TeaRuntime.text("said ${m.said.len().to_str()}")],
		),
		subscriptions: |m| if (m.on) TeaRuntime.listen("s", refused, |res| Heard(res)) else TeaRuntime.no_sub(),
	})
	d = Program.driver(prog)
	(s0, b0, w0) = (d.init)([])
	said = |state| Box.unbox(state.model).said
	(s1, b1, w1) = (d.event)(s0, b0, w0, 1, 1, [])
	shown = Str.from_utf8_lossy(b1).contains("said 1")
	(s2, b2, w2) = (d.event)(s1, b1, w1, 1, 1, [])
	(s3, b3, w3) = (d.event)(s2, b2, w2, 1, 2, [])
	(s4, _, _) = (d.event)(s3, b3, w3, 1, 1, [])
	(first, b5, w5) = (d.init)([])
	(s5, b6, _) = (d.settle)((d.collect)(first, 1, [32, 1, 9, 0, 0, 0, 0, 0, 0, 0, 0, 0], []), b5, w5)
	shown
		and said(s1) == [Err([9])]
		and said(s2) == [Err([9])]
		and said(s3) == [Err([9])]
		and said(s4) == [Err([9]), Err([9])]
		and s4.counters.fx_cancelled == 0
		and said(s5) == [Err([9])]
		and Str.from_utf8_lossy(b6).contains("said 1")
}

## An island that a turn updates and then removes has its commands before the
## removal, because afterwards its nodes are gone.
expect {
	emits = |payload| EngineHost.service_command({ kind: TeaRuntime.island_emit_kind, payload, handles: [] })
	raw_island = EngineHost.program_raw_store(
		{},
		|_| {
			start: island_test_store.sending([
				island_test_cells.emit.sent_by(Engine.on_post(|said| [Engine.command(emits(said.to_utf8()))], Engine.ignore({}))),
			]),
			view: Engine.element("gui-column", [], [Engine.text_s(island_test_cells.label.signal())]),
		},
	)
	island = EngineHost.with_root_ingress(
		raw_island,
		{
			expect_initial: Bool.False,
			decode: |_, bytes, _| Ok(Str.from_utf8_lossy(bytes)),
			handler: Engine.handle(|text| if (text == "last") [island_test_cells.label.set(text), island_test_cells.emit.post("done")] else [island_test_cells.label.set(text)]),
		},
	)
	mount = TeaRuntime.island_from_engine(island)
	prog = TeaRuntime.program({
		props: {},
		init: |_| ({ prop: "first", show: Bool.True }, TeaRuntime.none()),
		update: |m, msg| match msg {
			SetProp(prop) => ({ ..m, prop }, TeaRuntime.none())
			Done => ({ ..m, show: Bool.False }, TeaRuntime.none())
		},
		view: |m| t_elem(
			"gui-column",
			NoKey,
			[],
			[],
			[{ event: "set", kind: 1, policies: 0, handler: Text(|text| SetProp(text)) }],
			Unnamed,
			if (m.show) [TeaRuntime.island_raw({ key: "i", props: m.prop.to_utf8(), mount, on_emit: |_| Done })] else [],
		),
		subscriptions: |_| TeaRuntime.no_sub(),
	})
	d = Program.driver(prog)
	(s0, b0, w0) = (d.init)([])
	(s1, b1, _) = (d.event)(s0, b0, w0, 1, 1, "last".to_utf8())
	removal = ServiceWire.put_u32([5], 2)
	Str.from_utf8_lossy(b0).contains("first")
		and Str.from_utf8_lossy(b1).contains("last")
		and b1.take_last(5) == removal
		and s1.islands.len() == 0
}

## A deferred task of an island comes back to it, and one of an island that is
## gone is let go.
expect {
	raw_island = EngineHost.program_raw(
		{},
		|_| EngineMarkup.placeholder(Engine.const(Bool.True), Engine.text("waiting"), || Engine.text("ready")),
	)
	mount = TeaRuntime.island_from_engine(raw_island)
	prog = TeaRuntime.program({
		props: {},
		init: |_| (Bool.True, TeaRuntime.none()),
		update: |_, show| (show, TeaRuntime.none()),
		view: |show| t_elem(
			"gui-column",
			NoKey,
			[],
			[],
			[{ event: "hide", kind: 0, policies: 0, handler: Tap(Bool.False) }],
			Unnamed,
			if (show) ["a", "b"].map(|key| TeaRuntime.island_raw({ key, props: [], mount, on_emit: |_| Bool.True })) else [],
		),
		subscriptions: |_| TeaRuntime.no_sub(),
	})
	d = Program.driver(prog)
	(s0, b0, w0) = (d.init)([])
	task = |slot| ServiceWire.put_u64([255], slot * island_req_stride + 1)
	asked = |slot| ServiceWire.put_u64([31, 1], slot * island_req_stride + 1)
	both = has_opcode_bytes(b0, asked(1)) and has_opcode_bytes(b0, asked(2))
	(s1, b1, w1) = (d.event)(s0, b0, w0, StreamRemap.private_node, 0, task(2))
	second = Str.from_utf8_lossy(b1).contains("ready") and has_opcode_bytes(b1, ServiceWire.put_u32([], 2 * island_node_stride + 1))
	(s2, b2, w2) = (d.event)(s1, b1, w1, 1, 1, [])
	# The host still has the first island's task, and has run the second's.
	taken_back = |slot| has_opcode_bytes(b2, ServiceWire.put_u64([31, 0], slot * island_req_stride + 1))
	first_only = taken_back(1) and !taken_back(2)
	(_, b3, _) = (d.event)(s2, b2, w2, StreamRemap.private_node, 0, task(1))
	both and second and first_only and b3.is_empty()
}

## Removing an island ends its requests, before its nodes go: removed itself,
## with what it is in, or for another that takes its place. An answer that comes
## afterwards is let go.
expect {
	raw_island = EngineHost.program_raw(
		{},
		|_| Engine.element("gui-column", [], [47, 48].map(|ms| Engine.watch_latest(Engine.const({}), |_| [Clock.interval(ms)], Engine.ignore({})))),
	)
	mount = TeaRuntime.island_from_engine(raw_island)
	ticking = |key| TeaRuntime.island_raw({ key, props: [], mount, on_emit: |_| Bare })
	prog = |first, second| TeaRuntime.program({
		props: {},
		init: |_| (first, TeaRuntime.none()),
		update: |_, _| (second, TeaRuntime.none()),
		view: |shape| t_elem(
			"gui-column",
			NoKey,
			[],
			[],
			[{ event: "next", kind: 0, policies: 0, handler: Tap(Bare) }],
			Unnamed,
			match shape {
				Bare => []
				Keyed(key) => [ticking(key)]
				Nested => [t_elem("gui-row", NoKey, [], [], [], Unnamed, [ticking("a")])]
			},
		),
		subscriptions: |_| TeaRuntime.no_sub(),
	})
	cancel = |id| ServiceWire.put_u64([14], island_req_stride + id)
	# One of the two has ended before.
	ends = |first, second| {
		d = Program.driver(prog(first, second))
		(s0, b0, w0) = (d.init)([])
		(s1, b1, w1) = (d.settle)((d.collect)(s0, island_req_stride + 1, [32, 1, 84, 0, 0, 0, 0, 0, 0, 0, 0, 0], []), b0, w0)
		(s2, b2, w2) = (d.event)(s1, b1, w1, 1, 1, [])
		tick = [32, 0, 5, 0, 0, 0, 0, 0, 8, 0, 0, 0].concat(List.repeat(1, 8))
		(_, b3, _) = (d.settle)((d.collect)(s2, island_req_stride + 2, tick, []), b2, w2)
		{ batch: b2, quiet: b3.is_empty() }
	}
	removal = |id| cancel(2).concat(ServiceWire.put_u32([5], id))
	runs = [ends(Keyed("a"), Bare), ends(Nested, Bare), ends(Keyed("a"), Keyed("b"))]
	runs.all(|run| run.quiet and has_opcode_bytes(run.batch, removal(2)) and !has_opcode_bytes(run.batch, cancel(1)))
		and has_opcode_bytes(runs.get(2)?.batch, ServiceWire.put_u64([32], 2 * island_req_stride + 1))
}

## What an island said in the turn that removes it is delivered, all of it and
## in order, also when the first of it is what removes the island.
expect {
	emits = |payload| EngineHost.service_command({ kind: TeaRuntime.island_emit_kind, payload, handles: [] })
	raw_island = EngineHost.program_raw_store(
		{},
		|_| {
			start: island_test_store.sending([
				island_test_cells.emit.sent_by(Engine.on_post(|said| [Engine.command(emits(said.to_utf8()))], Engine.ignore({}))),
			]),
			view: Engine.element("gui-button", [Engine.on_click(Engine.handle(|_| [island_test_cells.emit.post("close"), island_test_cells.emit.post("bye")]))], []),
		},
	)
	mount = TeaRuntime.island_from_engine(raw_island)
	prog = TeaRuntime.program({
		props: {},
		init: |_| ([], TeaRuntime.none()),
		update: |said, more| (said.append(more), TeaRuntime.none()),
		view: |said| t_elem("gui-column", NoKey, [], [], [], Unnamed, if (said.contains("close")) [] else [TeaRuntime.island_raw({ key: "i", props: [], mount, on_emit: |bytes| Str.from_utf8_lossy(bytes) })]),
		subscriptions: |_| TeaRuntime.no_sub(),
	})
	d = Program.driver(prog)
	(s0, b0, w0) = (d.init)([])
	(s1, _, _) = (d.event)(s0, b0, w0, island_node_stride + 1, 0, [0, 0])
	Box.unbox(s1.model) == ["close", "bye"] and s1.islands.len() == 0
}

## An island that is removed lets go of the window, unless the program or
## another island guards it too.
expect {
	mount = TeaRuntime.island_from_engine(EngineHost.program_raw({}, |_| Engine.element("gui-column", [], [Engine.guard_leave(Engine.const(Bool.True))])))
	after = |own, kept| {
		prog = TeaRuntime.program({
			props: {},
			init: |_| (["a"].concat(kept), TeaRuntime.none()),
			update: |_, _| (kept, TeaRuntime.none()),
			view: |keys| t_elem("gui-column", NoKey, [], [], [{ event: "next", kind: 0, policies: 0, handler: Tap({}) }], Unnamed, keys.map(|key| TeaRuntime.island_raw({ key, props: [], mount, on_emit: |_| {} }))),
			subscriptions: |_| TeaRuntime.guard_leave(own),
		})
		d = Program.driver(prog)
		(s0, b0, w0) = (d.init)([])
		(_, b1, _) = (d.event)(s0, b0, w0, 1, 1, [])
		b1.take_last(2)
	}
	after(Bool.False, []) == [25, 0] and [after(Bool.True, []), after(Bool.False, ["b"])].all(|kept| !kept.contains(25))
}

## A subscription that the host ends is not asked for again while the program
## declares it, and is when the program changes it or declares it anew.
expect {
	listen = |ms| TeaRuntime.listen("clock", Clock.interval(ms), |_| Same)
	prog = TeaRuntime.program({
		props: {},
		init: |_| ({ on: Every(50), turns: 0.U64 }, TeaRuntime.none()),
		update: |m, msg| match msg {
			Same => ({ ..m, turns: m.turns + 1 }, TeaRuntime.none())
			Set(on) => ({ ..m, on }, TeaRuntime.none())
		},
		view: |_| t_elem("gui-column", NoKey, [], [], [Every(50), Every(60), Off].map(|on| { event: "set", kind: 0, policies: 0, handler: Tap(Set(on)) }), Unnamed, []),
		subscriptions: |m| match m.on {
			Off => TeaRuntime.no_sub()
			Every(ms) => listen(ms)
		},
	})
	d = Program.driver(prog)
	(s0, b0, w0) = (d.init)([])
	(s1, b1, w1) = (d.settle)((d.collect)(s0, 1, [32, 1, 84, 0, 0, 0, 0, 0, 0, 0, 0, 0], []), b0, w0)
	(s2, b2, w2) = (d.event)(s1, b1, w1, 1, 1, [])
	(s3, b3, w3) = (d.event)(s2, b2, w2, 1, 2, [])
	(s4, b4, w4) = (d.settle)((d.collect)(s3, 2, [32, 1, 84, 0, 0, 0, 0, 0, 0, 0, 0, 0], []), b3, w3)
	(s5, b5, w5) = (d.event)(s4, b4, w4, 1, 3, [])
	(s6, _, _) = (d.event)(s5, b5, w5, 1, 2, [])
	Box.unbox(s1.model).turns == 1
		and [s0, s1, s2, s3, s4, s5, s6].map(|s| s.counters.fx_issued) == [1, 1, 1, 2, 2, 2, 3]
		and s6.counters.fx_cancelled == 0
}

## A page transition is one command at the end of a marked batch, however many
## were asked for: here by two commands of a turn, with a view that
## changes.
expect {
	prog = TeaRuntime.program({
		props: {},
		init: |_| ("a", TeaRuntime.none()),
		update: |_, next| (
			next,
			TeaRuntime.batch([
				TeaRuntime.exec(ViewTransition(["slide", "fade"])),
				TeaRuntime.exec(ViewTransition(["fade", "zoom"])),
			]),
		),
		view: |label|
			t_elem("ui-text", NoKey, [], [], [{ event: "set", kind: 1, policies: 0, handler: Text(|s| s) }], Unnamed, [TeaRuntime.text(label)]),
		subscriptions: |_| TeaRuntime.no_sub(),
	})
	d = Program.driver(prog)
	(s0, b0, w0) = (d.init)([])
	(_s1, b1, _w1) = (d.event)(s0, b0, w0, 1, 1, "b".to_utf8())
	ending = put_transition([], ["slide", "fade", "zoom"])
	b1.first() == Ok(1)
		and b1.take_last(ending.len()) == ending
		and b1.get(1) != Ok(24)
}

## Batches join with their transitions first and are sealed with one at the end.
expect {
	island = ask_transition([0, 25, 1], ["fade"])
	joined = merge_batches(merge_batches([0, 5, 1, 0, 0, 0], island), ask_transition([0, 30], ["zoom", "fade"]))
	island == [1, 24, 1, 0, 0, 0, 4, 0, 0, 0, 102, 97, 100, 101, 25, 1]
		and seal_batch(joined) == [1, 5, 1, 0, 0, 0, 25, 1, 30, 24, 2, 0, 0, 0, 4, 0, 0, 0, 102, 97, 100, 101, 4, 0, 0, 0, 122, 111, 111, 109]
		and seal_batch([0, 30]) == [0, 30]
		and seal_batch([]) == []
}

## Changing a `lazy` memo key diffs its inner node in place without creating elements,
## while keeping the key equal skips the thunk and emits zero bytes.
expect {
	prog = TeaRuntime.program({
		props: {},
		init: |_| ("a", TeaRuntime.none()),
		update: |_, next| (next, TeaRuntime.none()),
		view: |label|
			t_elem(
				"gui-column",
				NoKey,
				[],
				[],
				[{ event: "set", kind: 1, policies: 0, handler: Text(|s| s) }],
				Unnamed,
				[TeaRuntime.lazy(label, || t_elem("ui-text", NoKey, [], [], [], Unnamed, [TeaRuntime.text(label)]))],
			),
		subscriptions: |_| TeaRuntime.no_sub(),
	})
	d = Program.driver(prog)
	(s0, b0, w0) = (d.init)([])
	elems0 = s0.counters.elems
	(s1, b1, w1) = (d.event)(s0, b0, w0, 1, 1, "a".to_utf8())
	(s2, _b2, _w2) = (d.event)(s1, b1, w1, 1, 1, "b".to_utf8())
	b1.is_empty()
		and s2.counters.elems == elems0
		and s2.counters.removes == 0
		and s2.counters.settexts == 1
}

## Replacing a node with a different tag emits REMOVE before the replacement ELEM
## so the host's FocusSuccession can transfer focus and active IME text.
expect {
	prog = TeaRuntime.program({
		props: {},
		init: |_| (Bool.True, TeaRuntime.none()),
		update: |flag, _| (!flag, TeaRuntime.none()),
		view: |flag|
			t_elem(
				"gui-column",
				NoKey,
				[],
				[],
				[{ event: "flip", kind: 0, policies: 0, handler: Tap({}) }],
				Unnamed,
				[
					if (flag) t_elem("ui-switch", NoKey, [], [], [], Unnamed, []) else t_elem("ui-checkbox", NoKey, [], [], [], Unnamed, []),
					t_elem("ui-text", NoKey, [], [], [], Unnamed, [TeaRuntime.text("tail")]),
				],
			),
		subscriptions: |_| TeaRuntime.no_sub(),
	})
	d = Program.driver(prog)
	(s0, b0, w0) = (d.init)([])
	(_s1, b1, _w1) = (d.event)(s0, b0, w0, 1, 1, [])
	# Batch header is byte 0 (flags = 0); first opcode in b1 MUST be 5 (REMOVE), followed later by 8 (ELEM).
	b1.get(0) == Ok(0)
		and b1.get(1) == Ok(5)
		and b1.get(6) == Ok(8)
}

## `fragment` splices multiple keyed siblings directly into their parent element without a wrapper node.
expect {
	prog = TeaRuntime.program({
		props: {},
		init: |_| (["a", "b"], TeaRuntime.none()),
		update: |_, next| (next, TeaRuntime.none()),
		view: |items|
			t_elem(
				"ui-scroll",
				NoKey,
				[],
				[],
				[{ event: "flip", kind: 0, policies: 0, handler: Tap(["b", "a"]) }],
				Unnamed,
				[TeaRuntime.fragment(items.map(|k| TeaRuntime.keyed(k, t_elem("ui-text", NoKey, [], [], [], Unnamed, [TeaRuntime.text(k)]))))],
			),
		subscriptions: |_| TeaRuntime.no_sub(),
	})
	d = Program.driver(prog)
	(s0, b0, w0) = (d.init)([])
	(s1, _b1, _w1) = (d.event)(s0, b0, w0, 1, 1, [])
	# Root ui-scroll (1) + two direct ui-text children (2) = 3 elems total; reordering emits 1 MOVE and 0 new elems.
	s0.counters.elems == 3
		and s1.counters.elems == 3
		and s1.counters.moves == 1
}

## Nested `Tea.batch` executes commands in strict left-to-right DFS order.
expect {
	prog = TeaRuntime.program({
		props: {},
		init: |_| (
			[],
			TeaRuntime.batch([
				TeaRuntime.batch([
					TeaRuntime.send(Engine.again({}), |_| "a"),
					TeaRuntime.send(Engine.again({}), |_| "b"),
				]),
				TeaRuntime.send(Engine.again({}), |_| "c"),
			]),
		),
		update: |log, item| (log.append(item), TeaRuntime.none()),
		view: |_| TeaRuntime.empty(),
		subscriptions: |_| TeaRuntime.no_sub(),
	})
	d = Program.driver(prog)
	(s0, _b0, _w0) = (d.init)([])
	Box.unbox(s0.model) == ["a", "b", "c"]
}

## Non-final transfer progress increments work-record counter 47 (`effects_progress`).
expect {
	policy : EngineHost.ServicePolicy
	policy = { dispose: Keep, supersede: Cancel, keep_current: Allow, delivery: OneShotWithProgress, exclusive: 0 }
	ask = EngineHost.service_ask({ kind: 1, payload: [], handles: [], policy, local_refusal: None }, |_| Ok({}))
	prog = TeaRuntime.program({
		props: {},
		init: |_| (0.U64, TeaRuntime.send_with_progress(ask, { every_ms: 50, on_progress: |p| p.done, on_result: |_| 999 })),
		update: |_, next| (next, TeaRuntime.none()),
		view: |_| TeaRuntime.empty(),
		subscriptions: |_| TeaRuntime.no_sub(),
	})
	d = Program.driver(prog)
	(s0, b0, w0) = (d.init)([])
	# Non-final transfer progress frame: header (ended=0, tag=26, handles=0, len=18) + body (dir=1, done=42, known=1, total=100).
	progress_rec = [32, 0, 26, 0, 0, 0, 0, 0, 18, 0, 0, 0, 1]
		|> ServiceWire.put_u64(42)
		|> List.append(1)
		|> ServiceWire.put_u64(100)
	s1 = (d.collect)(s0, 1, progress_rec, [])
	(s2, _b2, w2) = (d.settle)(s1, b0, w0)
	# Counter 47 sits at byte offset 4 + 8 * 47 = 380 in the work record.
	Box.unbox(s2.model) == 42 and s2.counters.fx_progress == 1 and w2.get(4 + 8 * 47) == Ok(1)
}

## Typed Signals-inside-TEA island via `Wire.Sendable` (`encoder_for` / `parser_for`),
## including `Format.Region` round-trip in props and typed `emit_to_tea` messages back to TEA.
TypedIslandTag := [TypedTeaIsland]

TypedIslandProps : { label : Str, count : U64, region : Format.Region }

TypedIslandEvent : [Clicked({ label : Str, formatted : Str })]

typed_island_store = Engine.store(
	TypedIslandTag.TypedTeaIsland,
	{
		props: Engine.cell({ label: "", count: 0.U64, region: Format.en_us }),
		emit: Engine.outbox_cell({}),
	}.Engine.Cells,
)

typed_island_cells : {
	props : Engine.Cell(_, TypedIslandProps),
	emit : Engine.OutboxCell(_, TypedIslandEvent),
}
typed_island_cells = typed_island_store.cells()

expect {
	typed_mount : TeaRuntime.Island(TypedIslandProps, TypedIslandEvent)
	typed_mount = TeaRuntime.island_store({
		start: || typed_island_store.sending([
			typed_island_cells.emit.sent_by(
				Engine.on_post(
					|ev| [Engine.command(TeaRuntime.emit_to_tea(ev))],
					Engine.ignore({}),
				),
			),
		]),
		view: || Engine.element(
			"gui-column",
			[],
			[
				Engine.element(
					"ui-button",
					[
						Engine.on_click(
							Engine.handle_by(
								typed_island_cells.props.signal(),
								|p, _| [typed_island_cells.emit.post(Clicked({ label: p.label, formatted: Format.integer(p.count, p.region) }))],
							),
						),
					],
					[Engine.text_s(typed_island_cells.props.signal().map(|p| p.label))],
				),
			],
		),
		on_props: Engine.handle(|p| [typed_island_cells.props.set(p)]),
	})

	prog = TeaRuntime.program({
		props: {},
		init: |_| ({ count: 1234.U64, heard: "" }, TeaRuntime.none()),
		update: |m, msg| match msg {
			Bump => ({ ..m, count: 5678 }, TeaRuntime.none())
			Heard(Clicked({ label, formatted })) => ({ ..m, heard: "${label}:${formatted}" }, TeaRuntime.none())
		},
		view: |m|
			t_elem(
				"gui-column",
				NoKey,
				[],
				[],
				[{ event: "bump", kind: 0, policies: 0, handler: Tap(Bump) }],
				Unnamed,
				[
					TeaRuntime.island({
						key: "typed",
						props: { label: "items", count: m.count, region: Format.en_us },
						mount: typed_mount,
						on_emit: |ev| Heard(ev),
					}),
				],
			),
		subscriptions: |_| TeaRuntime.no_sub(),
	})

	d = Program.driver(prog)
	(s0, b0, w0) = (d.init)([])
	# Push updated count (1234 -> 5678) into typed island.
	(s1, b1, w1) = (d.event)(s0, b0, w0, 1, 1, [])
	# Click the island's button (slot 1 -> node 1_048_576 + 2 = 1_048_578, handler 0).
	(s2, _b2, _w2) = (d.event)(s1, b1, w1, island_node_stride + 2, 0, [0, 0])
	Box.unbox(s2.model).heard == "items:5,678"
}

## A key counts on every kind of view, and a lazy view keeps its own word beside
## it. So a row that goes is one REMOVE, one that moves is one MOVE, and no other
## row is made again.
expect {
	batches = |row| {
		prog = TeaRuntime.program({
			props: {},
			init: |_| (["a", "b", "c", "d"], TeaRuntime.none()),
			update: |_, keys| (keys, TeaRuntime.none()),
			view: |keys| t_elem(
				"gui-column",
				NoKey,
				[],
				[],
				[["a", "c", "d"], ["d", "a", "c"]].map(|next| { event: "e${next.len().to_str()}${next.first() ?? ""}", kind: 0, policies: 0, handler: Tap(next) }),
				Unnamed,
				keys.map(|key| TeaRuntime.keyed(key, row(key))),
			),
			subscriptions: |_| TeaRuntime.no_sub(),
		})
		d = Program.driver(prog)
		(s0, b0, w0) = (d.init)([])
		(s1, b1, w1) = (d.event)(s0, b0, w0, 1, 1, [])
		(_, b2, _) = (d.event)(s1, b1, w1, 1, 2, [])
		[b1, b2]
	}
	# The rows are the nodes 2 to 5.
	expected = [ServiceWire.put_u32([0, 5], 3), ServiceWire.put_u32(ServiceWire.put_u32([0, 4], 5), 2)]
	batches(|key| TeaRuntime.lazy("same", || TeaRuntime.text(key))) == expected
		and batches(|key| TeaRuntime.text(key)) == expected
		and batches(|_| TeaRuntime.empty()) == expected
}

## Listeners that stay get their new handlers, also when the rows have changed
## places and when a turn compares the view twice.
expect {
	prog = TeaRuntime.program({
		props: {},
		init: |_| ({ rows: [1.U64, 2, 3], turn: 0.U64, heard: [] }, TeaRuntime.none()),
		update: |m, msg| match msg {
			Turn => ({ ..m, rows: [3, 1], turn: m.turn + 1 }, TeaRuntime.send(Engine.again({}), |_| Again))
			Again => ({ ..m, turn: m.turn + 1 }, TeaRuntime.none())
			Row(said) => ({ ..m, heard: m.heard.append(said) }, TeaRuntime.none())
		},
		view: |m| t_elem(
			"gui-column",
			NoKey,
			[],
			[],
			[{ event: "turn", kind: 0, policies: 0, handler: Tap(Turn) }],
			Unnamed,
			m.rows.map(|row| t_elem("gui-row", Key(row.to_str()), [], [], [{ event: "row", kind: 0, policies: 0, handler: Tap(Row((row, m.turn))) }], Unnamed, [])),
		),
		subscriptions: |_| TeaRuntime.no_sub(),
	})
	d = Program.driver(prog)
	(s0, b0, w0) = (d.init)([])
	(s1, b1, w1) = (d.event)(s0, b0, w0, 1, 1, [])
	# The rows are the nodes 2 to 4, and their listeners come after the page's.
	(s2, b2, w2) = [(2, 2), (3, 3), (4, 4)].fold((s1, b1, w1), |(s, b, w), (node, id)| (d.event)(s, b, w, node, id, []))
	_ = (b2, w2)
	Box.unbox(s2.model).heard == [(1, 2), (3, 2)] and s2.handlers.len() == 3
}

## The column of an island has no size of its own, unless the island grows. That
## can change while the island lives.
expect {
	part = TeaRuntime.program({
		props: {},
		init: |_| ({}, TeaRuntime.none()),
		update: |{}, {}| ({}, TeaRuntime.none()),
		view: |{}| TeaRuntime.text("part"),
		subscriptions: |_| TeaRuntime.no_sub(),
	})
	mount = TeaRuntime.island_from_program(part)
	shown = |grow| TeaRuntime.island({ key: "part", props: {}, mount, on_emit: |{}| Bool.True, grow })
	batches = |first, second| {
		d = Program.driver(
			TeaRuntime.program({
				props: {},
				init: |_| (first, TeaRuntime.none()),
				update: |_, _| (second, TeaRuntime.none()),
				view: |grow| t_elem("gui-column", NoKey, [], [], [{ event: "next", kind: 0, policies: 0, handler: Tap(Bool.True) }], Unnamed, [shown(grow)]),
				subscriptions: |_| TeaRuntime.no_sub(),
			}),
		)
		(s0, b0, w0) = (d.init)([])
		(_, b1, _) = (d.event)(s0, b0, w0, 1, 1, [])
		(b0, b1)
	}
	set = |word| emit_attr_set_bytes([], 2, "grow", word)
	(plain, grown) = batches(Bool.False, Bool.True)
	(growing, still) = batches(Bool.True, Bool.True)
	!["grow", "fill", "stretch"].any(|word| Str.from_utf8_lossy(plain).contains(word))
		and grown == [0].concat(set("true"))
		and has_opcode_bytes(growing, set("true"))
		and still.is_empty()
		and batches(Bool.True, Bool.False).1 == [0].concat(set("false"))
}

# --- Which node stays, and what it is called ---

## A view of children that change with each click on the column around them.
counted_view = |view| TeaRuntime.program({
	props: {},
	init: |_| (0.U64, TeaRuntime.none()),
	update: |n, _| (n + 1, TeaRuntime.none()),
	view: |n| t_elem("gui-column", NoKey, [], [], [{ event: "go", kind: 0, policies: 0, handler: Tap(Go) }], Unnamed, view(n)),
	subscriptions: |_| TeaRuntime.no_sub(),
})

child_ids = |state| match state.mounted {
	MElem({ children, .. }) => children.map(mounted_id)
	_ => []
}

t_leaf = |tag| t_elem(tag, NoKey, [], [], [], Unnamed, [])

## A keyed or memoized fragment of several nodes keeps its column and what is in it.
expect {
	two = |n| TeaRuntime.fragment([t_leaf("ui-x"), TeaRuntime.text(n.to_str())])
	views = [
		|n| TeaRuntime.keyed("a", two(n)),
		|n| TeaRuntime.lazy(n.to_str(), || two(n)),
	]
	views.all(
		|view| {
			d = Program.driver(counted_view(|n| [view(n)]))
			(s0, b0, w0) = (d.init)([])
			(s1, b1, _) = (d.event)(s0, b0, w0, 1, 1, [])
			child_ids(s0) == child_ids(s1) and s1.counters.settexts == 1 and s1.counters.removes == 0 and !b1.is_empty()
		},
	)
}

## A node that is made anew goes before a node that is there, also when the one
## after it was made anew first.
expect {
	row = |key, tag| TeaRuntime.keyed(key, TeaRuntime.lazy(tag, || t_leaf(tag)))
	view = |n| if (n == 0) [row("a", "ui-x"), row("b", "ui-x"), row("c", "ui-x")] else [row("b", "ui-y"), row("a", "ui-x"), row("c", "ui-y")]
	d = Program.driver(counted_view(view))
	(s0, b0, w0) = (d.init)([])
	(s1, b1, _) = (d.event)(s0, b0, w0, 1, 1, [])
	last = child_ids(s1).get(2)?
	# The new b goes before the new c.
	has_opcode_bytes(b1, ServiceWire.put_u32(ServiceWire.put_u32([], 1), last))
		and s1.counters.moves == 1
}

## Children without keys among ones with keys stay in their order, each with one
## of its own kind.
expect {
	keyed = |key| TeaRuntime.keyed(key, t_leaf("ui-k"))
	view = |n|
		if n == 0 {
			[keyed("a"), t_leaf("ui-x"), TeaRuntime.text("1"), t_leaf("ui-y"), t_leaf("ui-x"), TeaRuntime.empty(), keyed("b")]
		} else {
			[keyed("b"), t_leaf("ui-x"), TeaRuntime.empty(), t_leaf("ui-x"), TeaRuntime.text("2"), t_leaf("ui-x"), keyed("a")]
		}
	d = Program.driver(counted_view(view))
	(s0, b0, w0) = (d.init)([])
	(s1, _, _) = (d.event)(s0, b0, w0, 1, 1, [])
	(before, after) = (child_ids(s0), child_ids(s1))
	[6, 1, 5, 4, 2].map(|at| before.get(at) ?? 0) == [0, 1, 2, 3, 4].map(|at| after.get(at) ?? 0)
		and after.get(6) == before.get(0)
		and s1.counters.elems == s0.counters.elems + 1
		and s1.counters.removes == 1
}

## A node that is mounted after a million others were removed answers events. Its
## id was a removed node's, whose own events come to nothing.
expect {
	button = |tag| t_elem(tag, NoKey, [], [], [{ event: "click", kind: 0, policies: 0, handler: Tap(Go) }], Unnamed, [])
	d = Program.driver(counted_view(|n| if (n % 2 == 1) [button("ui-button")] else []))
	(s0, b0, w0) = (d.init)([])
	(s1, b1, w1) = (d.event)(s0, b0, w0, 1, 1, [])
	first = { id: child_ids(s1).first() ?? 0, handler: s1.next_handler_id - 1 }
	(s2, b2, w2) = (d.event)(s1, b1, w1, first.id, first.handler, [])
	last = { ..s2, node_ids: { next: island_node_stride, free: s2.node_ids.free } }
	(s3, b3, w3) = (d.event)(last, b2, w2, 1, 1, [])
	second = { id: child_ids(s3).first() ?? 0, handler: s3.next_handler_id - 1 }
	(s4, b4, w4) = (d.event)(s3, b3, w3, first.id, first.handler, [])
	(s5, _, _) = (d.event)(s4, b4, w4, second.id, second.handler, [])
	[s1, s2, s3, s4, s5].map(|state| Box.unbox(state.model)) == [1, 2, 3, 3, 4] and first.id == second.id
}

## Every node that goes gives its id back: with its parent, alone, or made anew.
expect {
	inside = |n| t_elem("gui-row", NoKey, [], [], [], Unnamed, [TeaRuntime.text("a"), TeaRuntime.empty(), TeaRuntime.lazy("b", || t_leaf("ui-${n.to_str()}"))])
	d = Program.driver(counted_view(|n| if (n % 3 == 2) [] else [inside(n), t_leaf("ui-${n.to_str()}")]))
	(s0, b0, w0) = (d.init)([])
	turns = List.repeat({}, 9).fold((s0, b0, w0), |(state, buf, work), _| (d.event)(state, buf, work, 1, 1, []))
	# Seven nodes at most, one of them while the one it replaces is there.
	turns.0.node_ids.next <= 8
}

## Islands go on after all slots were used. An answer, a deferred task and an
## event for the island that had the slot before don't come to the new one.
expect {
	raw = EngineHost.program_raw({}, |_| Engine.element("gui-column", [], [Engine.watch_latest(Engine.const({}), |_| [Clock.interval(50)], Engine.ignore({}))]))
	mount = TeaRuntime.island_from_engine(raw)
	d = Program.driver(counted_view(|n| if (n % 2 == 0) [TeaRuntime.island_raw({ key: "i", props: [], mount, on_emit: |_| Go })] else []))
	(s0, b0, w0) = (d.init)([])
	(s1, b1, w1) = (d.event)(s0, b0, w0, 1, 1, [])
	last = { ..s1, island_ids: { next: island_slots - 1, free: s1.island_ids.free } }
	(s2, b2, w2) = (d.event)(last, b1, w1, 1, 1, [])
	asked = |number| ServiceWire.put_u64([32], number * island_req_stride + 1)
	live = s2.islands.get(1)?
	tick = [32, 0, 5, 0, 0, 0, 0, 0, 8, 0, 0, 0].concat(List.repeat(1, 8))
	late = (d.collect)(s2, island_req_stride + 1, tick, [])
	(_, b3, _) = (d.event)(s2, b2, w2, StreamRemap.private_node, 0, ServiceWire.put_u64([255], island_req_stride + 1))
	has_opcode_bytes(b0, asked(1))
		and has_opcode_bytes(b2, asked(island_slots + 1))
		and live.number == island_slots + 1
		and late.counters.fx_delivered == s2.counters.fx_delivered
		and b3.is_empty()
}

## The window is guarded for as long as the program or an island wants it. The
## host hears of a change in that, and of nothing else.
guard_test_store = Engine.store(IslandTestTag.TeaIslandTest, { on: Engine.cell(Bool.True), turns: Engine.cell(0.U64) }.Engine.Cells)

guard_test_cells : { on : Engine.Cell(_, Bool), turns : Engine.Cell(_, U64) }
guard_test_cells = guard_test_store.cells()

expect {
	raw = EngineHost.program_raw_store(
		{},
		|_| {
			start: guard_test_store,
			view: Engine.element(
				"gui-column",
				[],
				[
					Engine.element("gui-button", [Engine.on_click(Engine.handle_by(guard_test_cells.on.signal(), |on, _| [guard_test_cells.on.set(!on)]))], []),
					Engine.guard_leave(guard_test_cells.on.signal()),
				],
			),
		},
	)
	mount = TeaRuntime.island_from_engine(raw)
	prog = |own| TeaRuntime.program({
		props: {},
		init: |_| (own, TeaRuntime.none()),
		update: |on, _| (!on, TeaRuntime.none()),
		view: |_| t_elem("gui-column", NoKey, [], [], [{ event: "go", kind: 0, policies: 0, handler: Tap(Go) }], Unnamed, [TeaRuntime.island_raw({ key: "i", props: [], mount, on_emit: |_| Go })]),
		subscriptions: |on| TeaRuntime.guard_leave(on),
	})
	program = |(state, buf, work)| (state, buf, work, 1, 1, [])
	island = |(state, buf, work)| (state, buf, work, island_node_stride + 2, 0, [0, 0])
	said = |own, steps| {
		d = Program.driver(prog(own))
		first = (d.init)([])
		(_, guards) = steps.fold(
			(first, [(first.1, first.0.guard.told)]),
			|(at, out), step| {
				(state, buf, work, node, handler, payload) = step(at)
				next = (d.event)(state, buf, work, node, handler, payload)
				(next, out.append((next.1, next.0.guard.told)))
			},
		)
		guards.map(|(batch, told)| if (has_opcode_bytes(batch, [25, 1])) On else if (has_opcode_bytes(batch, [25, 0])) Off else Same(told))
	}
	said(Bool.True, [island, program, island, program, island]) == [On, Same(Bool.True), Off, On, Same(Bool.True), Same(Bool.True)]
		and said(Bool.False, [program, island, program]) == [On, Same(Bool.True), Same(Bool.True), Off]
}

## An answer comes to nothing when the program cancelled its request, or sent
## another under the key, on an answer before it in the same turn.
expect {
	policy : EngineHost.ServicePolicy
	policy = { dispose: Cancel, supersede: Cancel, keep_current: Allow, delivery: OneShot, exclusive: 0 }
	ask = |tag| EngineHost.service_ask({ kind: 9, payload: [tag], handles: [], policy, local_refusal: None }, |_| Ok({}))
	said = |then| {
		prog = TeaRuntime.program({
			props: {},
			init: |_| ([], TeaRuntime.batch([TeaRuntime.send(ask(1), |_| Next), TeaRuntime.latest("k", ask(2), |_| Got("old"))])),
			update: |heard, msg| match msg {
				Next => (heard, then(ask(3)))
				Got(what) => (heard.append(what), TeaRuntime.none())
			},
			view: |_| TeaRuntime.text(""),
			subscriptions: |_| TeaRuntime.no_sub(),
		})
		d = Program.driver(prog)
		(s0, b0, w0) = (d.init)([])
		done = [32, 1, 9, 0, 0, 0, 0, 0, 0, 0, 0, 0]
		collected = [1, 2].fold(s0, |state, id| (d.collect)(state, id, done, []))
		(s1, b1, w1) = (d.settle)(collected, b0, w0)
		(s2, _, _) = (d.settle)((d.collect)(s1, 3, done, []), b1, w1)
		{ heard: Box.unbox(s2.model), cancels: s1.counters.fx_cancelled, stopped: has_opcode_bytes(b1, ServiceWire.put_u64([14], 2)) }
	}
	said(|_| TeaRuntime.cancel("k")) == { heard: [], cancels: 1, stopped: True }
		and said(|next| TeaRuntime.batch([TeaRuntime.none(), TeaRuntime.latest("k", next, |_| Got("new"))])) == { heard: ["new"], cancels: 1, stopped: True }
		and said(|_| TeaRuntime.cancel("other")) == { heard: ["old"], cancels: 0, stopped: False }
}

## A request over `max_inflight` is refused and not made. An answer, a
## cancellation or a newer request under its key gives its place back.
## Subscriptions have as many places of their own.
expect {
	policy : EngineHost.ServicePolicy
	policy = { dispose: Cancel, supersede: Cancel, keep_current: Allow, delivery: OneShot, exclusive: 0 }
	ask = EngineHost.service_ask(
		{ kind: 9, payload: [], handles: [], policy, local_refusal: None },
		|outcome| match outcome {
			Refused => Err({})
			_ => Ok({})
		},
	)
	latest = |key| TeaRuntime.latest(key, ask, |res| Heard(key, res.is_ok()))
	prog = TeaRuntime.program({
		props: { max_inflight: 2 },
		init: |_| ([], TeaRuntime.batch(["a", "b", "c"].map(latest))),
		update: |heard, msg| match msg {
			Heard(key, ok) => (heard.append((key, ok)), TeaRuntime.none())
			More => (heard, TeaRuntime.batch([latest("d"), latest("b"), TeaRuntime.cancel("d"), latest("e"), latest("f")]))
		},
		view: |_| t_elem("gui-column", NoKey, [], [], [{ event: "go", kind: 0, policies: 0, handler: Tap(More) }], Unnamed, []),
		subscriptions: |_| TeaRuntime.subs(["x", "y", "z"].map(|key| TeaRuntime.listen(key, ask, |res| Heard(key, res.is_ok())))),
	})
	d = Program.driver(prog)
	(s0, b0, w0) = (d.init)([])
	(s1, b1, w1) = (d.settle)((d.collect)(s0, 1, [32, 1, 9, 0, 0, 0, 0, 0, 0, 0, 0, 0], []), b0, w0)
	(s2, _, _) = (d.event)(s1, b1, w1, 1, 1, [])
	[s0, s1, s2].map(|state| Box.unbox(state.model)) == [
		[("c", Bool.False), ("z", Bool.False)],
		[("c", Bool.False), ("z", Bool.False), ("a", Bool.True)],
		[("c", Bool.False), ("z", Bool.False), ("a", Bool.True), ("f", Bool.False)],
	]
		and s0.counters.fx_issued == 4
		and s2.counters.fx_issued == 7
}
