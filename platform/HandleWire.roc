import engine.EngineHost
import engine.WireCodec

## Host handles of any kind on the worker wire: what travels beside a
## handle in a request or an answer, whatever its kind.
##
## A handle type of a kind (a file is kind 1) is opaque and `Wire.Sendable`. Its
## encoder hands the codec `attach(handle, record)`, where `record` is the
## bytes the host reads for that kind in a request (a file's range; most
## kinds have none). Its parser checks what it was handed with
## `take(attachment, kind)`, which refuses a handle of another kind. That
## is all a new kind writes: the request, the answer and their framing in
## `WorkerRuntime` carry every kind alike, and the engine never reads the
## kind.
HandleWire := [].{

	## The hosted file effects the platform hands every job: the reach of a
	## file or builder a job holds. A handle of another kind does not extend
	## this record: its feature's module calls its own hosted functions, so
	## an app that does not use the feature does not link them (D11).
	JobEffects : {
		read! : U64, U64, U64 => U8,
		wait_read! : () => U8,
		read_bytes! : () => List(U8),
		digest! : U64, U64, U64, U64, U64, U8 => U8,
		size! : U64 => U64,
		mint! : () => Box(U64),
		open! : U64, List(U8), List(U8) => U8,
		append! : U64, List(U8) => U8,
		append_file! : U64, U64, U64, U64 => U8,
		finish! : U64 => U8,
	}

	## Where the value that receives a handle lives: on the page, or in a
	## job with the job's effects. They are in a box, because a page holds
	## files by the thousand and each has room for the wider of the two.
	Reach : [OnHost, InJob(Box(JobEffects))]

	## What a wire attachment carries beside its handle: where the
	## receiving value lives, and, on the way out, the request record of the
	## handle's kind.
	Scope :: { reach : Reach, record : List(U8) }

	## Any scope, which only gives the codec its type.
	no_scope : Scope
	no_scope = Scope.({ reach: OnHost, record: [] })

	## A handle on the worker wire with its scope.
	Attachment : WireCodec.Attachment(Scope)

	## A handle leaving in a request or an answer, with its kind's request
	## record. An answer carries the handle alone.
	Held : { handle : EngineHost.HostHandle, record : List(U8) }

	## For a handle type's encoder: attach `handle`, with the bytes the host
	## reads for its kind in a request.
	attach : EngineHost.HostHandle, List(U8) -> Attachment
	attach = |handle, record| WireCodec.hold_attachment({ handle, scope: Scope.({ reach: OnHost, record }) })

	## For a handle type's parser: the handle it was handed and where the
	## value lives, or `WrongKind` for a handle of another kind (the parser
	## answers its format's `invalid_value`).
	take : Attachment, U8 -> Try({ handle : EngineHost.HostHandle, reach : Reach }, [WrongKind])
	take = |attachment, wanted| {
		{ handle, scope: Scope.({ reach, record: _ }) } = WireCodec.attachment_data(attachment)
		if HandleWire.kind(handle) == wanted {
			Ok({ handle, reach })
		} else {
			Err(WrongKind)
		}
	}

	## The handle an encoder attached, with its request record.
	held : Attachment -> Held
	held = |attachment| {
		{ handle, scope: Scope.({ reach: _, record }) } = WireCodec.attachment_data(attachment)
		{ handle, record }
	}

	## The handles a job was sent, in the request's order, for its input's
	## parser: each reaches the job's effects.
	in_job : List(Box(U64)), JobEffects -> List(Attachment)
	in_job = |boxes, effects| {
		if boxes.is_empty() {
			return []
		}
		shared = Box.box(effects)
		boxes.map(|b| arrived(EngineHost.handle_from_box(b), InJob(shared)))
	}

	## The handles an answer gave the page, in the answer's order.
	on_page : List(EngineHost.HostHandle) -> List(Attachment)
	on_page = |handles| handles.map(|handle| arrived(handle, OnHost))

	## A handle's heap kind (token bits 16-23).
	kind : EngineHost.HostHandle -> U8
	kind = |handle| handle.token().shr_zf_wrap(16).to_u8_wrap()
}

arrived : EngineHost.HostHandle, HandleWire.Reach -> HandleWire.Attachment
arrived = |handle, reach| WireCodec.hold_attachment({ handle, scope: HandleWire.Scope.({ reach, record: [] }) })

## A handle keeps its kind and its request record across the wire, and a
## parser asking for another kind is refused.
expect {
	file = EngineHost.handle_from_box(Box.box(0x1010001.U64))
	probe = EngineHost.handle_from_box(Box.box(0x2020001.U64))
	out = HandleWire.held(HandleWire.attach(file, [1, 2]))
	back = HandleWire.on_page([probe]).map(|a| HandleWire.take(a, 2).is_ok())
	wrong = HandleWire.on_page([probe]).map(|a| HandleWire.take(a, 1).is_ok())
	out.record == [1, 2] and out.handle.is_eq(file) and HandleWire.kind(file) == 1 and HandleWire.kind(probe) == 2 and back == [True] and wrong == [False]
}
