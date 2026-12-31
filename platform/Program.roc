import WorkerRuntime

## The macOS program: a runtime driver paired with its registered worker tasks.
## Both `Tea.program` and `Signals.program*` construct a `Program`.
Program := [].{

	## Runtime operations that the macOS host drives through `platform/main.roc`.
	Driver(state) : {
		version : U32,
		keys : () -> List(U8),
		init : List(U8) -> (state, List(U8), List(U8)),
		event : state, List(U8), List(U8), U32, U32, List(U8) -> (state, List(U8), List(U8)),
		handles : state, List(U8), List(U8), U32, U32, List(U8), List(Box(U64)) -> (state, List(U8), List(U8)),
		collect : state, U64, List(U8), List(Box(U64)) -> state,
		settle : state, List(U8), List(U8) -> (state, List(U8), List(U8)),
	}

	## One host call's result using an already-boxed state so polymorphic
	## `platform/main.roc` entry points do not unbox and re-box `state` across
	## the driver closure boundary.
	HostStep(state) : { cmds : List(U8), state : Box(state), work : List(U8) }

	## Boxed-state runtime operations invoked by `platform/main.roc`.
	HostDriver(state) : {
		init : List(U8) -> HostStep(state),
		event : Box(state), List(U8), List(U8), U32, U32, List(U8) -> HostStep(state),
		handles : Box(state), List(U8), List(U8), U32, U32, List(U8), List(Box(U64)) -> HostStep(state),
		collect : Box(state), U64, List(U8), List(Box(U64)) -> Box(state),
		settle : Box(state), List(U8), List(U8) -> HostStep(state),
	}

	## A macOS program bound to a runtime driver and its worker catalogue.
	Program(state) : ProgramValue(state)

	## Construct a program directly from a runtime driver.
	from_driver : Driver(state) -> ProgramValue(state)
	from_driver = |d| {
		h = host_from_driver(d)
		ProgramValue.(
			{
				driver: d,
				host: h,
				with_worker_names: |_| (d, h),
				workers: [],
				id: "",
			},
		)
	}

	## Construct a program whose driver can rebind its worker-name check when
	## `with_workers` adds registrations.
	with_driver_builder : (Driver(state), HostDriver(state)), (List(Str) -> (Driver(state), HostDriver(state))) -> ProgramValue(state)
	with_driver_builder = |(d, h), rebuild| ProgramValue.(
		{
			driver: d,
			host: h,
			with_worker_names: rebuild,
			workers: [],
			id: "",
		},
	)

	## Check the default page with an empty boot sample. Calling this in a
	## top-level constant checks the mount at compile time, including the
	## platform's service declarations. The result is the command batch size.
	mounts : ProgramValue(state) -> U64
	mounts = |program_to_check| {
		(_, commands, _) = (Program.driver(program_to_check).init)([])
		commands.len()
	}

	## The runtime driver bound to this program.
	driver : ProgramValue(state) -> Driver(state)
	driver = |ProgramValue.({ driver: found, .. })| found

	## The boxed-state host driver bound to this program.
	host : ProgramValue(state) -> HostDriver(state)
	host = |ProgramValue.({ host: found, .. })| found

	## The worker catalogue a worker thread uses without mounting a window.
	workers : ProgramValue(state) -> List(WorkerRuntime.Registration)
	workers = |ProgramValue.({ workers: catalogue, .. })| catalogue

	## The identifier that `with_id` gave, or an empty one.
	id : ProgramValue(state) -> Str
	id = |ProgramValue.({ id: found, .. })| found
}

host_from_driver : Program.Driver(state) -> Program.HostDriver(state)
host_from_driver = |d| {
	init: |boot| {
		(state, cmds, work) = (d.init)(boot)
		{ cmds, state: Box.box(state), work }
	},
	event: |boxed, buf, wbuf, node, handler, payload| {
		(next, cmds, work) = (d.event)(Box.unbox(boxed), buf, wbuf, node, handler, payload)
		{ cmds, state: Box.box(next), work }
	},
	handles: |boxed, buf, wbuf, node, handler, record, blobs| {
		(next, cmds, work) = (d.handles)(Box.unbox(boxed), buf, wbuf, node, handler, record, blobs)
		{ cmds, state: Box.box(next), work }
	},
	collect: |boxed, id, record, handles| Box.box((d.collect)(Box.unbox(boxed), id, record, handles)),
	settle: |boxed, buf, wbuf| {
		(next, cmds, work) = (d.settle)(Box.unbox(boxed), buf, wbuf)
		{ cmds, state: Box.box(next), work }
	},
}

ProgramValue(state) :: {
	driver : Program.Driver(state),
	host : Program.HostDriver(state),
	with_worker_names : List(Str) -> (Program.Driver(state), Program.HostDriver(state)),
	workers : List(WorkerRuntime.Registration),
	id : Str,
}.{

	## Say what the application is called among all applications, such as
	## `com.example.notes`. What it stores is kept under this identifier, so it
	## stays the same from one release to the next. A program that stores
	## anything needs one.
	##
	## It has two parts or more with a dot between them, of small letters, digits
	## and hyphens, and at most 128 bytes.
	with_id : ProgramValue(state), Str -> ProgramValue(state)
	with_id = |held, id| if (is_id(id)) { ..held, id } else {
		crash "\"${id}\" can't be an application's identifier, which has two parts or more of small letters, digits and hyphens with a dot between them, such as com.example.notes, and at most 128 bytes"
	}

	## Register the worker tasks the program's requests may use.
	with_workers : ProgramValue(state), List(WorkerRuntime.Registration) -> ProgramValue(state)
	with_workers = |held, registrations| {
		combined = held.workers.concat(registrations)
		catalogue = match WorkerRuntime.catalogue(combined) {
			Ok(task_names) => task_names
			Err(err) => crash WorkerRuntime.format_catalogue_error(err)
		}
		(next_driver, next_host) = (held.with_worker_names)(catalogue)
		{ ..held, driver: next_driver, host: next_host, workers: combined }
	}
}

is_id : Str -> Bool
is_id = |id| {
	parts = id.split_on(".")
	is_letter = |byte| (byte >= 'a' and byte <= 'z') or (byte >= '0' and byte <= '9') or byte == '-'
	is_part = |part| !(part.is_empty()) and part.to_utf8().all(is_letter)
	parts.len() >= 2 and id.count_utf8_bytes() <= 128 and parts.all(is_part)
}

expect ["com.example.notes", "a.b", "org.x-1.2"].all(is_id)
expect !(["", "notes", "com..notes", ".a", "a.", "com.Example", "a b.c", "../a.b", "a/b.c"].any(is_id))
