import engine.Engine as Shared
import engine.EngineHost
import Boot
import Clock
import Effect
import Environment
import Program
import ServiceWire
import WorkerRuntime

## The macOS program owns its declarations and validates boot facts before
## handing them to the pure engine. It stores no mounted application data.
ProgramCore := [].{

	## An app can omit boot facts while still supplying a view.
	program : (() -> Shared.Elem(Shared.Root)) -> Program.Program(EngineHost.App({}))
	program = |view| ProgramCore.program_boot({}, |_| view())

	## Initialize directly from the sample taken at mount.
	program_boot : Boot.ProgramProps, (Boot.Facts -> Shared.Elem(Shared.Root)) -> Program.Program(EngineHost.App({}))
	program_boot = |props, view| to_program(wrap_raw(props, EngineHost.program_raw({ max_inflight: props.max_inflight }, |bytes| view(boot_facts(props, bytes)))))

	## Store and view receive the same checked boot sample.
	program_store : Boot.ProgramProps, (Boot.Facts -> Shared.Store(st, h)), (Boot.Facts -> Shared.Elem(Shared.StoreRoot(st))) -> Program.Program(EngineHost.App(st))
	program_store = |props, start, view| to_program(
		wrap_raw(
			props,
			EngineHost.program_raw_store(
				{ max_inflight: props.max_inflight },
				|bytes| {
					facts = boot_facts(props, bytes)
					{ start: start(facts), view: view(facts) }
				},
			),
		),
	)

	## Validate boot input without making live facts available to the first frame.
	program_startup : Boot.ProgramProps, Shared.Entries(route), (route -> Shared.Elem(Shared.Root)) -> Program.Program(EngineHost.App({}))
	program_startup = |props, entries, view| to_program(
		wrap_raw(
			props,
			EngineHost.program_startup(
				{ max_inflight: props.max_inflight },
				entries,
				{
					check: |bytes| {
						_ = boot_facts(props, bytes)
						{}
					},
					view,
				},
			),
		),
	)

	## The fixed route constructs both the initial store and the view.
	program_startup_store : Boot.ProgramProps, Shared.Entries(route), (route -> Shared.Store(st, h)), (route -> Shared.Elem(Shared.StoreRoot(st))) -> Program.Program(EngineHost.App(st))
	program_startup_store = |props, entries, start, view| to_program(
		wrap_raw(
			props,
			EngineHost.program_startup_store(
				{ max_inflight: props.max_inflight },
				entries,
				{
					check: |bytes| {
						_ = boot_facts(props, bytes)
						{}
					},
					start,
					view,
				},
			),
		),
	)
}

RawProgram(st) : { shared : Shared.Program(st), snapshot_declarations : List(U8) }

to_program : RawProgram(st) -> Program.Program(EngineHost.App(st))
to_program = |raw| Program.with_driver_builder(
	program_drivers(raw, []),
	|worker_names| program_drivers(raw, worker_names),
)

program_drivers : RawProgram(st), List(Str) -> (Program.Driver(EngineHost.App(st)), Program.HostDriver(EngineHost.App(st)))
program_drivers = |raw, worker_names| {
	plain = engine_driver(raw, worker_names)
	driver : Program.Driver(EngineHost.App(st))
	driver = {
		version: plain.version,
		keys: plain.keys,
		init: plain.init,
		event: EngineHost.deliver_event,
		handles: EngineHost.deliver_handles,
		collect: plain.collect,
		settle: EngineHost.settle_answers,
	}
	host : Program.HostDriver(EngineHost.App(st))
	host = {
		init: |boot| {
			(state, cmds, work) = (plain.init)(boot)
			{ cmds, state: Box.box(state), work }
		},
		event: |boxed, buf, wbuf, node, handler, payload| {
			(next, cmds, work) = EngineHost.deliver_event(Box.unbox(boxed), buf, wbuf, node, handler, payload)
			{ cmds, state: Box.box(next), work }
		},
		handles: |boxed, buf, wbuf, node, handler, record, blobs| {
			(next, cmds, work) = EngineHost.deliver_handles(Box.unbox(boxed), buf, wbuf, node, handler, record, blobs)
			{ cmds, state: Box.box(next), work }
		},
		collect: |boxed, id, record, handles| Box.box((plain.collect)(Box.unbox(boxed), id, record, handles)),
		settle: |boxed, buf, wbuf| {
			(next, cmds, work) = EngineHost.settle_answers(Box.unbox(boxed), buf, wbuf)
			{ cmds, state: Box.box(next), work }
		},
	}
	(driver, host)
}

engine_driver : RawProgram(st), List(Str) -> EngineHost.Driver(st)
engine_driver = |{ shared, snapshot_declarations }, worker_names| {
	checked = EngineHost.with_service_check(
		shared,
		|kind, bytes| WorkerRuntime.check(worker_names, kind, bytes).map_err(WorkerRuntime.format_check_error),
	)
	plain = EngineHost.driver(checked)
	do_init = plain.init
	{
		..plain,
		init: |boot| {
			if boot.first() == Ok(13) {
				crash "contract: boot section 1 (location) missing section"
			}
			do_init(boot)
		},
		answer: |state, cmds, work, id, record, handles| EngineHost.deliver_answer(state, cmds, work, id, Environment.prepare_result(snapshot_declarations, record), handles),
		collect: |state, id, record, handles| EngineHost.collect_answer(state, id, Environment.prepare_result(snapshot_declarations, record), handles),
	}
}

wrap_raw : Boot.ProgramProps, Shared.Program(st) -> RawProgram(st)
wrap_raw = |props, raw| {
	if props.zone_days > 7305 {
		crash "contract: ProgramProps.zone_days must be at most 7305"
	}
	media = match Boot.media_catalogue(props.media) {
		Ok(queries) => queries
		Err(err) => crash Boot.format_media_catalogue_error(err)
	}
	declarations = [
		{ section: 2, bytes: names(props.storage_keys), entries: [] },
		{ section: 6, bytes: names(media), entries: [] },
		{ section: 10, bytes: [props.zone_days.to_u8_wrap(), props.zone_days.shr_zf_wrap(8).to_u8_wrap()], entries: [] },
		{ section: 11, bytes: names(props.session_keys), entries: [] },
		{ section: 12, bytes: names(props.env_vars), entries: [] },
	]
	declared = declarations.fold(raw, EngineHost.with_declaration)
	shared = EngineHost.with_service_check(
		declared,
		|kind, bytes| check_media_service(media, kind, bytes).map_err(format_media_check_error),
	)
	{
		shared,
		snapshot_declarations: Environment.snapshot_declarations(props),
	}
}

MediaCheckError : [InvalidPayload(Environment.MediaQueryError), UndeclaredQuery(Str)]

check_media_service : List(Str), U16, List(U8) -> Try({}, MediaCheckError)
check_media_service = |media, kind, bytes| {
	if kind == Environment.media_kind {
		query = Environment.media_query(bytes) ? |err| InvalidPayload(err)
		if !media.contains(query) {
			return Err(UndeclaredQuery(query))
		}
	}
	Ok({})
}

format_media_check_error : MediaCheckError -> Str
format_media_check_error = |err| match err {
	InvalidPayload(query_err) => Environment.format_media_query_error(query_err)
	UndeclaredQuery(query) => "media query ${Str.inspect(query)} is not declared"
}

names : List(Str) -> List(U8)
names = |declared| declared.fold(ServiceWire.put_u32([], declared.len().to_u32_wrap()), ServiceWire.put_str)

boot_facts : Boot.ProgramProps, List(U8) -> Boot.Facts
boot_facts = |props, bytes| {
	facts = match Boot.read_environment(bytes, props.media) {
		Ok(boot) => boot
		Err(err) => crash Boot.format_environment_error(err)
	}
	match Boot.check_keys(facts, { local_keys: props.storage_keys, session_keys: props.session_keys, env_vars: props.env_vars }) {
		Ok(_) => facts
		Err(err) => crash Boot.format_key_check_error(err)
	}
}

## The platform declares storage, media and time-zone facts before the engine startup profile.
expect {
	program = ProgramCore.program_boot(
		{ storage_keys: ["state"], media: ["(color)"], zone_days: 10, session_keys: ["draft"], env_vars: ["APP_FLAG"] },
		|_| Shared.text(""),
	)
	bytes = (Program.driver(program).keys)()
	var $at = 0.U64
	var $sections = []
	while $at < bytes.len() {
		tag = bytes.get($at)?
		len = (ServiceWire.get_u32(bytes, $at + 1)?).to_u64()
		body = bytes.sublist({ start: $at + 5, len })
		$sections = $sections.append((tag, body))
		$at = $at + 5 + len
	}
	$sections == [(2, names(["state"])), (6, names(["(color)"])), (10, [10, 0]), (11, names(["draft"])), (12, names(["APP_FLAG"])), (14, [0])]
}

## Through the driver a non-final interval tick updates the view and keeps the request live.
expect {
	props : Boot.ProgramProps
	props = {}
	view = || Shared.state(
		"waiting",
		|status| Shared.element(
			"main",
			[],
			[
				Shared.text_s(status.signal()),
				Shared.watch_latest(
					Shared.const({}),
					|_| [Clock.interval(47)],
					status.on_result(
						|_, _, outcome| match outcome {
							Ok(ms) => "tick ${ms.to_str()}"
							Err(_) => "clock error"
						},
					),
				),
			],
		),
	)
	driver = engine_driver(wrap_raw(props, EngineHost.program_raw({ max_inflight: props.max_inflight }, |_| view())), [])
	(initial, issued, _) = (driver.init)([])
	tick = |ms| ServiceWire.put_i64([32, 0, 5, 0, 0, 0, 0, 0, 8, 0, 0, 0], ms)
	(first, update_one, _) = (driver.answer)(initial, [], [], 1, tick(100), [])
	(last, update_two, _) = (driver.answer)(first, [], [], 1, tick(147), [])
	issued.take_last(27) == [32, 1, 0, 0, 0, 0, 0, 0, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4, 0, 0, 0, 47, 0, 0, 0]
		and update_one.take_last(8) == "tick 100".to_utf8()
		and update_two.take_last(8) == "tick 147".to_utf8()
		and (driver.live)(last) == [1]
}

## A subscription delivers each non-final frame through its ordinary reader.
expect {
	query = "(prefers-color-scheme: dark)"
	props : Boot.ProgramProps
	props = { media: [query] }
	view = |_| Shared.state(
		"waiting",
		|status| Shared.element(
			"main",
			[],
			[
				Shared.text_s(status.signal()),
				Shared.watch_latest(
					Shared.const({}),
					|_| [Environment.media_changes(query)],
					status.on_result(
						|_, _, result| match result {
							Ok(Bool.True) => "dark"
							Ok(Bool.False) => "light"
							Err(_) => "refused"
						},
					),
				),
			],
		),
	)
	driver = engine_driver(wrap_raw(props, EngineHost.program_raw({ max_inflight: props.max_inflight }, |bytes| view(boot_facts(props, bytes)))), [])
	(initial, _, _) = (driver.init)([])
	media = |flag| [32.U8, 0, 22, 0, 0, 0, 0, 0, 1, 0, 0, 0, flag]
	(first, dark, _) = (driver.answer)(initial, [], [], 1, media(1), [])
	(last, light, _) = (driver.answer)(first, [], [], 1, media(0), [])
	dark.take_last(4) == "dark".to_utf8()
		and light.take_last(5) == "light".to_utf8()
		and (driver.live)(last) == [1]
}

## An environment answer reads the same whether it has a turn of its own or
## shares one. Each path has to add the declarations first.
expect {
	props : Boot.ProgramProps
	props = { media: ["(color)"], storage_keys: ["theme"], session_keys: ["draft"] }
	view = |_| Shared.state(
		"waiting",
		|status| Shared.element(
			"main",
			[],
			[
				Shared.text_s(status.signal()),
				Shared.watch_latest(
					Shared.const({}),
					|_| [Environment.snapshot({})],
					status.on_result(
						|_, _, result| match result {
							Ok(fresh) => fresh.storage.fold("", |text, (key, value)| "${text}${key}=${value}")
							Err(_) => "refused"
						},
					),
				),
			],
		),
	)
	facts : Boot.Facts
	facts = { url: "/", now_ms: 1, seed: 2, media: [("(color)", True)], storage: [("theme", "dark")], session: [] }
	body = Boot.write_snapshot(facts)
	answer = ServiceWire.put_u32([32, 1, 31, 0, 0, 0, 0, 0], body.len().to_u32_wrap()).concat(body)
	driver = engine_driver(wrap_raw(props, EngineHost.program_raw({ max_inflight: props.max_inflight }, |bytes| view(boot_facts(props, bytes)))), [])
	mounted = || {
		(state, _, _) = (driver.init)([])
		state
	}
	(_, alone, _) = (driver.answer)(mounted(), [], [], 1, answer, [])
	(_, shared, _) = EngineHost.settle_answers((driver.collect)(mounted(), 1, answer, []), [], [])
	[alone, shared].map(|batch| batch.take_last(10)) == List.repeat("theme=dark".to_utf8(), 2)
}
