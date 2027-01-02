import engine.Engine as Upstream
import engine.EngineHost
import Effect
import ServiceWire

## Timers and periodic intervals on the host's wall clock.
Clock := [].{

	## A non-zero duration in milliseconds (1 to 4,294,967,295 ms). Numeric
	## literals check this while compiling, so `Ms(0)` and `Clock.interval(0)`
	## are compile errors; computed durations enter through `from_u32`.
	Milliseconds : Upstream.Milliseconds

	## Sample the wall clock once after the requested delay.
	timer : U32 -> Effect.Ask(I64, [Refused, Unavailable])
	timer = |delay| clock(3, delay, OneShot)

	## Sample the wall clock each time the live interval fires. A tick whose
	## wall clock cannot be read delivers `Unavailable`; the interval keeps running.
	interval : Milliseconds -> Effect.Ask(I64, [Refused, Unavailable])
	interval = |delay| clock(4, delay.to_u32(), Subscription)
}

clock : U16, U32, [OneShot, Parts, Subscription, OneShotWithProgress] -> Effect.Ask(I64, [Refused, Unavailable])
clock = |kind, delay, delivery|
	EngineHost.make_ask(
		EngineHost.service_request({
			kind,
			payload: ServiceWire.put_u32([], delay),
			handles: [],
			policy: { dispose: Cancel, supersede: Cancel, keep_current: Allow, delivery, exclusive: 0 },
			local_refusal: None,
		}),
		read_clock_result,
	)

read_clock_result : Upstream.Result -> Try(I64, [Refused, Unavailable])
read_clock_result = |raw| match EngineHost.service_outcome(raw) {
	Ok(outcome) => read_clock(outcome)
	Err(_) => crash "contract: a platform request received an unrelated effect result"
}

read_clock : EngineHost.ServiceOutcome -> Try(I64, [Refused, Unavailable])
read_clock = |result| match result {
	Answered({ tag: 5, payload: [a, b, c, d, e, f, g, h], handles: [] }) | Update({ tag: 5, payload: [a, b, c, d, e, f, g, h], handles: [] }) => {
		time = [a, b, c, d, e, f, g, h].fold_with_index(0.U64, |value, byte, index| value + byte.to_u64().shl_wrap((index * 8).to_u8_wrap()))
		Ok(time.to_i64_wrap())
	}
	Answered({ tag: 84, payload: [], handles: [] }) | Update({ tag: 84, payload: [], handles: [] }) => Err(Unavailable)
	Refused => Err(Refused)
	_ => crash "contract: invalid clock service result"
}

## Current time carries all eight little-endian bytes, including negative times.
expect read_clock(Answered({ tag: 5, payload: List.repeat(255, 8), handles: [] })) == Ok(-1)

## A firing whose wall clock could not be read is a result, not a contract error.
expect read_clock(Answered({ tag: 84, payload: [], handles: [] })) == Err(Unavailable)

## The longest delay that a program can write goes to the host.
expect match EngineHost.unwrap_ask(Clock.timer(4_294_967_295)).request {
	ServiceRequest(request) => EngineHost.service_request_data(request).payload == [255, 255, 255, 255]
	_ => Bool.False
}
