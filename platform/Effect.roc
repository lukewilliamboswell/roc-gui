import engine.Engine as Upstream
import engine.EngineHost

## Platform-owned service requests and commands shared by TEA and Signals.
##
## `Effect.Ask` and `Effect.Command` alias `engine.Engine`'s types directly so
## Signals plans pass them with zero adapter copies, while TEA unwraps them
## through `EngineHost.unwrap_ask` and `EngineHost.service_command_data`.
Effect := [].{

	## One reference-counted handle minted by the platform host.
	HostHandle : EngineHost.HostHandle

	## Lifecycle and delivery policy for a service request.
	Policy : EngineHost.ServicePolicy

	## One framed message from a platform service: tag, bytes and owned handles.
	Frame : EngineHost.ServiceFrame

	## A non-final frame delivered while a service request stays live.
	Update : EngineHost.ServiceUpdate

	## One service answer, non-final update, or admission refusal.
	Outcome : EngineHost.ServiceOutcome

	## Encoded service request and admission/lifetime policy.
	RequestData : {
		kind : U16,
		payload : List(U8),
		handles : List(EngineHost.HostHandle),
		policy : EngineHost.ServicePolicy,
		local_refusal : [None, Refused(List(U8))],
	}

	## Encoded fire-and-forget service command operands and handles.
	CommandData : {
		kind : U16,
		payload : List(U8),
		handles : List(EngineHost.HostHandle),
	}

	## An unawaited operation produced by a typed platform command.
	ServiceCommand : Upstream.ServiceCommand

	## Where the host aligns a target within its scrolling ancestors.
	Align : Upstream.Align

	## One axis of an explicit scroll.
	Edge : Upstream.Edge

	## Whether a scroll uses native behavior, jumps or animates.
	ScrollBehavior : Upstream.ScrollBehavior

	## A request that is emitted and forgotten: a platform service command or a
	## UI focus/scroll command.
	Command : Upstream.Command

	## A typed platform request paired with its result decoder, usable from both
	## TEA (`Tea.send`, `Tea.sub`) and Signals (`Signals.watch`, `Signals.on_post`).
	Ask(output, error) : Upstream.Ask(output, error)

	## Construct a platform service command without awaiting a result.
	service_command : CommandData -> [ServiceCommand(ServiceCommand)]
	service_command = EngineHost.service_command

	## Read a service command's encoded kind, payload and handles.
	service_command_data : ServiceCommand -> CommandData
	service_command_data = EngineHost.service_command_data

	## Construct a typed platform service request.
	ask : RequestData, (EngineHost.ServiceOutcome -> Try(output, error)) -> Ask(output, error)
	ask = EngineHost.service_ask

	## Issue a command, which has no result, alongside a plan's typed asks.
	command : Command -> Ask(output, error)
	command = Upstream.command

	## Queue a follow-up in this turn, answered with an empty value.
	again : {} -> Ask({}, error)
	again = Upstream.again

	## Runtime-inspectable representation of an [Ask] for peer frontends such as TEA.
	AskData(output, error) : [
		Request({ data : RequestData, read : (EngineHost.ServiceOutcome -> Try(output, error)) }),
		Command(Command),
		Again(({} -> Try(output, error))),
	]

	## Unwrap an [Ask] for a runtime dispatcher such as TEA.
	unwrap_ask : Ask(output, error) -> AskData(output, error)
	unwrap_ask = |held| {
		{ request, read } = EngineHost.unwrap_ask(held)
		match request {
			ServiceRequest(req) =>
				Request({
					data: EngineHost.service_request_data(req),
					read: |outcome| read(EngineHost.service_result(outcome)),
				})
			ServiceCommand(cmd) => Command(ServiceCommand(cmd))
			Self => Again(|_| read(Now))
			ViewTransition(names) => Command(ViewTransition(names))
			Focus(name) => Command(Focus(name))
			Blur(name) => Command(Blur(name))
			SelectText(name) => Command(SelectText(name))
			ApplyValue(name) => Command(ApplyValue(name))
			FocusInPlace(name) => Command(FocusInPlace(name))
			ScrollIntoView(name, props) => Command(ScrollIntoView(name, props))
			ScrollTo(name, props) => Command(ScrollTo(name, props))
		}
	}
}

## Effect.Ask supports map_ok, map_err, map and runtime unwrapping with zero wrapper type.
expect {
	policy : EngineHost.ServicePolicy
	policy = { dispose: Keep, supersede: Cancel, keep_current: Allow, delivery: OneShot, exclusive: 0 }
	raw = Effect.ask(
		{ kind: 99, payload: [1, 2], handles: [], policy, local_refusal: None },
		|outcome| match outcome {
			Answered({ tag: 100, payload: [n], handles: [] }) => Ok(n)
			Refused => Err(Refused)
			_ => Err(Bad)
		},
	)
	mapped = raw
		.map_ok(|n| n.to_u64() * 10)
		.map_err(
			|err| match err {
				Refused => "refused"
				Bad => "bad"
			},
		)
		.map(
			|res| match res {
				Ok(v) if v >= 50 => Ok(v)
				Ok(_) => Err("small")
				Err(msg) => Err(msg)
			},
		)
	match Effect.unwrap_ask(mapped) {
		Request({ data, read }) =>
			data.kind == 99
				and data.payload == [1, 2]
				and read(Answered({ tag: 100, payload: [7], handles: [] })) == Ok(70)
				and read(Answered({ tag: 100, payload: [2], handles: [] })) == Err("small")
				and read(Refused) == Err("refused")
		_ => Bool.False
	}
}

## Effect.Command preserves equality and exposes its service operands.
expect {
	c1 : Effect.Command
	c1 = Effect.service_command({ kind: 231, payload: [4], handles: [] })
	c2 : Effect.Command
	c2 = Effect.service_command({ kind: 231, payload: [4], handles: [] })
	c3 : Effect.Command
	c3 = Focus("draft")
	data_ok = match c1 {
		ServiceCommand(sc) => Effect.service_command_data(sc).kind == 231 and Effect.service_command_data(sc).payload == [4]
		_ => Bool.False
	}
	c1 == c2 and c1 != c3 and data_ok
}
