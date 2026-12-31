import engine.EngineHost
import Boot
import Effect
import ServiceWire

## Environment facts and media reports are platform services. Their requests use
## the ordinary engine effect lifecycle and their typed readers own decoding.
## A refresh that fails after admission reports why: the fact the host could not
## sample, a sampler past its deadline, or a host that could not run it.
Environment := [].{

	## Service kind used to subscribe to a declared media query.
	media_kind : U16
	media_kind = 16

	## Service kind used to read the live environment snapshot.
	snapshot_kind : U16
	snapshot_kind = 22

	## Result tag for the current match of one media query.
	media_answer : U16
	media_answer = 22

	## Result tag for an encoded environment snapshot.
	snapshot_answer : U16
	snapshot_answer = 31

	## Result tag for a refresh that could not sample one fact. Its one-byte
	## payload names the fact: 1 clock, 2 seed, 3 time zone.
	unsampled_answer : U16
	unsampled_answer = 81

	## Result tag for a refresh whose sampler outlived its deadline.
	timed_out_answer : U16
	timed_out_answer = 82

	## Result tag for a refresh the host could not run, because its work queue
	## was full or the sampler ended without an answer.
	refused_answer : U16
	refused_answer = 83

	## Why an environment refresh produced no snapshot. `Unavailable` names the
	## fact the host could not supply: the wall
	## clock, the random seed, or time-zone offsets covering the sample instant.
	Error : [Refused, TimedOut, Unavailable([Clock, Seed, TimeZone])]

	## Decode changes since boot. The initial sample is in the boot facts.
	media_changes : Str -> Effect.Ask(Bool, [Refused])
	media_changes = |query| EngineHost.service_ask(
		{
			kind: Environment.media_kind,
			payload: ServiceWire.put_str([], query),
			handles: [],
			policy: { dispose: Cancel, supersede: Cancel, keep_current: Forbid, delivery: Subscription, exclusive: 0 },
			local_refusal: None,
		},
		|outcome| match outcome {
			Answered({ tag, payload: [flag], handles: [] }) | Update({ tag, payload: [flag], handles: [] }) if tag == Environment.media_answer and flag <= 1 => Ok(flag == 1)
			Refused => Err(Refused)
			_ => crash "contract: media changes received a malformed result"
		},
	)

	## Decoding error for a media query request payload.
	MediaQueryError : [Wire(ServiceWire.WireError), TrailingBytes]

	## Format a [MediaQueryError] for the engine service-check boundary.
	format_media_query_error : MediaQueryError -> Str
	format_media_query_error = |err| match err {
		Wire(wire_err) => ServiceWire.format_wire_error(wire_err)
		TrailingBytes => "media request has trailing bytes"
	}

	## Decode the single query in a media request.
	media_query : List(U8) -> Try(Str, MediaQueryError)
	media_query = |bytes| {
		(query, end) = ServiceWire.get_str(bytes, 0) ? |err| Wire(err)
		if (end == bytes.len()) Ok(query) else Err(TrailingBytes)
	}

	## Sample declared environment facts in an ordinary result turn.
	snapshot : {} -> Effect.Ask(Boot.Facts, Environment.Error)
	snapshot = |_| EngineHost.service_ask(
		{
			kind: Environment.snapshot_kind,
			payload: [],
			handles: [],
			policy: { dispose: Cancel, supersede: Cancel, keep_current: Allow, delivery: OneShot, exclusive: 0 },
			local_refusal: None,
		},
		read_snapshot_outcome,
	)

	## Build the immutable validation prefix a snapshot reader needs. Flags on
	## the wire have no query names. The declaration is the only authority for
	## their order and for the local and session keys a sampler may return.
	snapshot_declarations : Boot.ProgramProps -> List(U8)
	snapshot_declarations = |props| named_list(named_list(named_list([], props.media), props.storage_keys), props.session_keys)

	## Attach immutable declaration facts at the platform-to-engine boundary.
	## Reject malformed original framing before forwarding it to the engine.
	prepare_result : List(U8), List(U8) -> List(U8)
	prepare_result = |declarations, record| match record {
		[32, terminal, 31, 0, ..] => {
			if terminal != 1 or ServiceWire.get_u32(record, 4) != Ok(0) or ServiceWire.get_u32(record, 8).map_ok(|count| count.to_u64() + 12) != Ok(record.len()) {
				crash "contract: malformed environment snapshot envelope"
			}
			size = declarations.len() + record.len() - 12
			if size > 0xffffffff {
				crash "contract: oversized environment snapshot envelope"
			}
			ServiceWire.put_u32(record.take_first(8), size.to_u32_wrap()).concat(declarations).concat(record.drop_first(12))
		}
		_ => record
	}
}

named_list : List(U8), List(Str) -> List(U8)
named_list = |bytes, names| names.fold(ServiceWire.put_u32(bytes, names.len().to_u32_wrap()), ServiceWire.put_str)

SnapshotError : [Wire(ServiceWire.WireError), MissingBody, Boot(Boot.EnvironmentError), Keys(Boot.KeyCheckError)]

take_names : List(U8), U64 -> Try((List(Str), U64), ServiceWire.WireError)
take_names = |bytes, at| {
	count = (ServiceWire.get_u32(bytes, at) ? |_| ShortOperand).to_u64()
	var $next = at + 4
	var $names = []
	while $names.len() < count {
		(name, after_name) = ServiceWire.get_str(bytes, $next)?
		$names = $names.append(name)
		$next = after_name
	}
	Ok(($names, $next))
}

read_snapshot_outcome : EngineHost.ServiceOutcome -> Try(Boot.Facts, Environment.Error)
read_snapshot_outcome = |outcome| match outcome {
	Answered({ tag, payload, handles: [] }) if tag == Environment.snapshot_answer =>
		Ok(read_snapshot(payload) ?? crash "contract: malformed environment snapshot result")
	Answered({ tag, payload: [1], handles: [] }) if tag == Environment.unsampled_answer => Err(Unavailable(Clock))
	Answered({ tag, payload: [2], handles: [] }) if tag == Environment.unsampled_answer => Err(Unavailable(Seed))
	Answered({ tag, payload: [3], handles: [] }) if tag == Environment.unsampled_answer => Err(Unavailable(TimeZone))
	Answered({ tag, payload: [], handles: [] }) if tag == Environment.timed_out_answer => Err(TimedOut)
	Answered({ tag, payload: [], handles: [] }) if tag == Environment.refused_answer => Err(Refused)
	Refused => Err(Refused)
	_ => crash "contract: environment snapshot received an unrelated result"
}

read_snapshot : List(U8) -> Try(Boot.Facts, SnapshotError)
read_snapshot = |payload| {
	(media, after_media) = take_names(payload, 0) ? |err| Wire(err)
	(local_keys, after_local) = take_names(payload, after_media) ? |err| Wire(err)
	(session_keys, after_session) = take_names(payload, after_local) ? |err| Wire(err)
	if after_session == payload.len() {
		return Err(MissingBody)
	}
	facts = Boot.read_snapshot(payload.drop_first(after_session), media) ? |err| Boot(err)
	Boot.check_keys(facts, { local_keys, session_keys, env_vars: [] }) ? |err| Keys(err)
	Ok(facts)
}

expect {
	props : Boot.ProgramProps
	props = { media: ["(color)"], storage_keys: ["theme"], session_keys: ["draft"] }
	facts : Boot.Facts
	facts = { url: "/route?query#fragment", now_ms: -7, seed: 41, media: [("(color)", True)], storage: [("theme", "dark")], session: [("draft", "x")] }
	prefix = Environment.snapshot_declarations(props)
	bytes = Boot.write_snapshot(facts)
	undeclared_bytes = Boot.write_snapshot({ ..facts, session: [("other", "1")] })
	read_snapshot(prefix.concat(bytes)) == Ok(facts)
		and read_snapshot(prefix) == Err(MissingBody)
		and read_snapshot(prefix.concat(Boot.write_environment(facts))) == Err(Boot(TrailingBytes))
		and Boot.read_environment(bytes, props.media).is_err()
		and read_snapshot(prefix.concat(undeclared_bytes)) == Err(Keys(UndeclaredSessionKey("other")))
}

## Refresh failures decode to the fact or condition the host reported.
expect {
	answer = |tag, payload| Answered({ tag, payload, handles: [] })
	[
		read_snapshot_outcome(answer(81, [1])),
		read_snapshot_outcome(answer(81, [2])),
		read_snapshot_outcome(answer(81, [3])),
		read_snapshot_outcome(answer(82, [])),
		read_snapshot_outcome(answer(83, [])),
		read_snapshot_outcome(Refused),
	]
		== [Err(Unavailable(Clock)), Err(Unavailable(Seed)), Err(Unavailable(TimeZone)), Err(TimedOut), Err(Refused), Err(Refused)]
}
