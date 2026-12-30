import engine.EngineHost
import Clock
import Effect
import WorkerRuntime
import FileInternal
import HandleWire
import ProgressHost
import engine.Engine exposing [Elem, In, Signal]
import FileWire as Wire
import engine.WireCodec

## Typed jobs on worker threads. Register a task with `Engine.Program.with_workers`
## and use its `ask` in an effect site, or follow its answers with `resource`.
## Workers can carry file handles, and a preparation can reuse state between jobs.
Worker := [].{

	## Handle the task's own errors separately from scheduling and worker failures.
	##
	## - `Failed(error)` carries the error that `run!` returned.
	## - `NotSent(why)` and `Refused` mean that no job got the request, and that
	##   this request took no handle. `Refused` means the engine
	##   reached its in-flight request limit.
	## - `Timeout` means the deadline expired.
	## - `TooDeep` means the result exceeded 128 nested levels of
	##   lists, sets, dictionaries, records, tuples, tags with a payload or files.
	## - `NanKeys` means a dictionary in the result contained multiple NaN keys
	##   that the codec cannot distinguish.
	## - `TooManyFiles` means a result contained more than 64 files. The job
	##   keeps ownership of them. These three encoding errors leave the worker
	##   and its prepared state available for reuse.
	## - `Lost` carries a worker fault. Check the console for the diagnostic.
	##   `Lost(ResourceLimit)` includes a job or a page with no room for the
	##   handles that a message carried.
	##
	## A handle that one holder uses at a time moves to the job. After any error
	## but `NotSent` and `Refused` it is closed, unless the task's own error
	## carries it.
	Error(error) : [Failed(error), Timeout, Refused, NotSent(NotSent), TooDeep, NanKeys, TooManyFiles, Lost(WorkerRuntime.WorkFault)]

	## Why a request was not sent.
	NotSent : WorkerRuntime.NotSent

	## A sentence that says why a request was not sent, for a log or a message.
	explain_not_sent : NotSent -> Str
	explain_not_sent = WorkerRuntime.explain_not_sent

	## A sentence that says why an input was not kept, for a log or a message.
	explain_not_kept : KeepError -> Str
	explain_not_kept = WorkerRuntime.explain_not_kept

	# TODO(empty-union-codec)
	## Use this error type when the task always returns `Ok`. For instance,
	## `Worker.Task(Str, U64, Worker.Never)` needs no `Failed` branch.
	## Platform failures such as `Timeout` can still occur.
	Never := [].{

		## Equal, vacuously: there are no values to compare.
		is_eq : _

		## Never called: there is no value to encode.
		encoder_for : WireCodec.Format -> (Never, WireCodec.Enc(scope) -> Try(WireCodec.Enc(scope), []))
		encoder_for = |_| |_, _| crash "internal: a Never value was encoded, and Never has no values"

		## Any bytes are not a `Never`: there is no value to decode.
		parser_for : WireCodec.Format -> (WireCodec.State(scope) -> Try({ value : Never, rest : WireCodec.State(scope) }, WireCodec.Error))
		parser_for = |format| |state| Err(WireCodec.Format.invalid_value(format, state))
	}

	## The most memory that Roc's values may take in one job: its input, what it
	## computes, its answer and, for a preparation's task, the prepared state.
	## Files that a job builds and databases that it opens don't count. `n` is
	## from 1 to 1,048,576 MiB. Another value is a contract error.
	MemoryLimit : [Unlimited, Mib(U32)]

	## Configure the task name, job function and resource limits.
	##
	## - `name`: namespaced and unversioned (`"example.org/search/filter"`).
	##   Every instance runs the same module, so a name means one function,
	##   and two tasks with one name are a contract error.
	## - `run!`: what a job does with its input. It answers `Ok(output)`, or
	##   `Err(error)` for a failure the app expects (input that does not
	##   parse, a file the host can no longer read, a builder over its
	##   bound). A pure calculation is written as a lambda,
	##   `run!: |text| Ok(count_words(text))`.
	## - `timeout`: `Ms(ms)` stops a job that has not answered `ms`
	##   milliseconds after it was requested and answers `Timeout`; the time a
	##   request waits for a free worker counts. `ms` can be as long as
	##   `Engine.Milliseconds` allows. `Unlimited`, the default, lets a job run
	##   until it answers or its site stops it. `Ms(0)` is a contract error; use
	##   `Unlimited` explicitly for no timeout.
	## - `on_dispose`: what disposing the site that asked for a job does to
	##   it: `Stop` it (the default), or `Keep` it running and deliver its
	##   answer to the nearest surviving ancestor, for a job whose work must
	##   not be lost when a panel closes. A job with `on_quit: Finish` is always
	##   kept, so a window can close while it saves.
	## - `on_cancel`: what a running job whose request is cancelled (its site
	##   disposed, or a `watch_latest` or `resource` site moving on) does: `Stop`, the
	##   default, stops the job promptly at an arbitrary point; `Finish` lets the
	##   job complete at background priority and drops its answer.
	##   A timeout always stops the job, a finishing one included, and a
	##   finishing job of a task with no timeout is stopped ten minutes after it
	##   was asked for.
	## - `memory_limit`: `Mib(n)` ends a job that needs more than `n` MiB with
	##   `Lost(OutOfMemory)`. `Unlimited` is the default. See [MemoryLimit].
	## - `on_quit`: what a quit does with a job that waits or runs: `Stop`, the
	##   default, ends the app without it; `Finish` lets it finish first, for a
	##   job that saves. The page takes its answer and can ask for the next one.
	##   After two seconds the user is told that changes are being saved, and can
	##   quit without them. The last window closes in the same way.
	TaskProps(input, output, error) := {
		name : Str,
		run! : input => Try(output, error),
		timeout : [Unlimited, Ms(Clock.Milliseconds)] ?? Unlimited,
		on_dispose : [Stop, Keep] ?? Stop,
		on_cancel : [Stop, Finish] ?? Stop,
		memory_limit : MemoryLimit ?? Unlimited,
		on_quit : [Stop, Finish] ?? Stop,
	}

	## A worker task from `input` to `output` that may fail with `error`.
	## Make one with `task`, register it once with `registration`, and use
	## the same value wherever the app asks for a job, so a request can only
	## name a task with the right types.
	Task(input, output, error) :: {
		name : Str,
		timeout_ms : U32,
		memory_mib : U32,
		on_quit : [Stop, Finish],
		on_dispose : [Stop, Keep],
		on_cancel : [Stop, Finish],
		send : (input -> Try({ bytes : List(U8), handles : List(WorkerRuntime.Held) }, [TooDeep, NanKeys])),
		receive : (List(U8), List(WorkerRuntime.Handle) -> Answer(output, error)),
		entry! : (List(U8), List(WorkerRuntime.Handle) => List(U8)),
	}.{

		## The task's entry for `Engine.Program.with_workers`. Register each task
		## once, in the `Program` the app binds as `main`: a name registered
		## twice is a contract error when the app mounts, and a request for a
		## task that is not registered is a contract error naming it and the
		## site.
		registration : Task(input, output, error) -> WorkerRuntime.Registration
		registration = |t| WorkerRuntime.registration(t.name, t.entry!)

		## Ask for a job and carry this task's output reader with its input.
		ask : Task(input, output, error), input -> Effect.Ask(output, Error(error))
		ask = |t, input| EngineHost.make_ask(t.request(input), |raw| t.result(raw))

		## The task's name, as the props record gave it: what a request
		## carries, what the monitor and a spec's `expect-pending-work` name
		## the task's jobs by, and what a stand-in dispatches on.
		name : Task(input, output, error) -> Str
		name = |t| t.name

		## The raw request of a job on `input`, for the asker protocol and pure
		## tests. Use `ask` in a typed plan. The input is encoded when the request is
		## issued, and later changes to the state it came from do not reach
		## the job. The files it holds travel as handles. An input nested past
		## the payload bound is not sent: the request is refused, and its result
		## is `TooDeep`; one with two NaN keys in a dictionary likewise, and its
		## result is `NanKeys`.
		request : Task(input, output, error), input -> Engine.Request
		request = |t, input| match (t.send)(input) {
			Ok({ bytes, handles }) => WorkerRuntime.request({ task: t.name, input: bytes, handles, timeout_ms: t.timeout_ms, memory_mib: t.memory_mib, on_quit: t.on_quit, on_dispose: t.on_dispose, on_cancel: t.on_cancel, prepared: Unprepared, refusal: None })
			Err(why) => WorkerRuntime.request({ task: t.name, input: [], handles: [], timeout_ms: t.timeout_ms, memory_mib: t.memory_mib, on_quit: t.on_quit, on_dispose: t.on_dispose, on_cancel: t.on_cancel, prepared: Unprepared, refusal: refusal_of(why) })
		}

		## Read a raw result through the task's declared protocol: the
		## task's output, whose files are now handles the page holds, or why
		## there is none (see [Error]). A result that is not from a worker
		## request is a contract error.
		result : Task(input, output, error), Engine.Result -> Try(output, Error(error))
		result = |t, res| answered(res, t.receive)
	}

	## Create a worker task that runs `run!` once per job and returns
	## one result. Register it with `Engine.Program.with_workers`. Choose a name unique across all tasks and
	## preparations. The input, output and error types must implement
	## `Wire.Sendable`. Files pass as handles.
	task : TaskProps(input, output, error) -> Task(input, output, error)
		where [input.Wire.Sendable, output.Wire.Sendable, error.Wire.Sendable]
	task = |props| {
		{ name, run!, timeout, on_dispose, on_cancel, memory_limit, on_quit } = props
		{
			name,
			timeout_ms: timeout_ms_of(timeout),
			memory_mib: memory_mib_of(name, memory_limit),
			on_quit,
			on_dispose,
			on_cancel,
			send: |input| sent(name, input),
			receive: |bytes, handles| received(name, bytes, handles),
			entry!: |bytes, handles| {
				is_shared = can_share(handles)
				input = held_input(name, bytes, handles)
				holder = if (is_shared) [input] else []
				kept_until(holder, answer_of(name, run!(input)))
			},
		}
	}

	## Inside a task's job: say how much of it is done, in whatever the job counts,
	## such as bytes or records. The page shows it with `with_progress`, as it does
	## for an HTTP request:
	##
	## ```roc
	## Engine.react(imported).with_progress({ every_ms: 100 }, Engine.react_progress(|asked, transfer| …))
	## ```
	##
	## Report as often as you like. It never waits, and a page that doesn't ask pays
	## nothing. The page gets the newest report at most once in `every_ms`, and the
	## last one always, before the job's answer. A later report can have a smaller
	## `done`, as in a second pass. After a cancel nothing arrives.
	##
	## Only the newest matters here. When each value counts, such as a row that the
	## job found, use a `stream`, which sends every one. A stream and a
	## preparation can't report, and one that does ends with `Lost(Contract)`.
	report_progress! : { done : U64, total : [Known(U64), Unknown] } => {}
	report_progress! = |{ done, total }| {
		(whole, is_known) = match total {
			Known(count) => (count, 1)
			Unknown => (0, 0)
		}
		match ProgressHost.report!(done, whole, is_known) {
			0 => {}
			144 => crash "contract: Worker.report_progress! ran in a streaming task; send how far it is as an update of the stream"
			_ => crash "contract: Worker.report_progress! ran outside a worker task's job; a preparation can't say how far it has come"
		}
	}

	# -- Streaming tasks ------------------------------------------------------

	## Configure a task that sends updates while it runs.
	##
	## - `run!`: answers `Ok` with a builtin `Stream` of updates, or `Err(error)`
	##   when there is none to send, which the page sees as `NotStarted(error)`. An
	##   item that is `Err(error)` ends the stream as `Failed(error)`, after the
	##   updates before it.
	## - `timeout`: as for a task, for the whole life of the stream.
	## - `memory_limit`: as for a task. Updates that the page has yet to read don't
	##   count.
	StreamProps(input, update, error) := {
		name : Str,
		run! : input => Try(Stream(Try(update, error)), error),
		timeout : [Unlimited, Ms(Clock.Milliseconds)] ?? Unlimited,
		memory_limit : MemoryLimit ?? Unlimited,
		on_quit : [Stop, Finish] ?? Stop,
	}

	## What one turn of the page is given: the updates that came since the last
	## one, oldest first and never empty, or the end of a stream that ran out.
	Frame(update) : [Updates(List(update)), Ended]

	## Why a stream ended before it ran out. `NotStarted(error)` is `run!`'s own
	## `Err`, and `Failed(error)` an item's. The others are as for a task
	## ([Error]). An update that cannot be encoded ends the stream too.
	StreamError(error) : [NotStarted(error), Failed(error), Timeout, Refused, NotSent(NotSent), TooDeep, NanKeys, TooManyFiles, Lost(WorkerRuntime.WorkFault)]

	## A task from `input` to a sequence of updates. Make one with `stream`,
	## register it once with `registration`, and ask with `ask`.
	StreamTask(input, update, error) :: {
		name : Str,
		timeout_ms : U32,
		memory_mib : U32,
		on_quit : [Stop, Finish],
		send : (input -> Try({ bytes : List(U8), handles : List(WorkerRuntime.Held) }, [TooDeep, NanKeys])),
		receive_update : (List(U8) -> update),
		receive : (List(U8), List(WorkerRuntime.Handle) -> StreamAnswer(error)),
		entry! : (List(U8), List(WorkerRuntime.Handle) => List(U8)),
	}.{

		## The task's entry for `Engine.Program.with_workers`, beside those of tasks.
		registration : StreamTask(input, update, error) -> WorkerRuntime.Registration
		registration = |t| WorkerRuntime.registration(t.name, t.entry!)

		## The task's name, as `Task.name` gives a task's.
		name : StreamTask(input, update, error) -> Str
		name = |t| t.name

		## Ask for a stream on `input`. Each frame reaches the site's reaction in
		## order. The stream ends after `Ended` or an `Err`, and disposing the site
		## stops its job, unless the task says `on_quit: Finish`.
		ask : StreamTask(input, update, error), input -> Effect.Ask(Frame(update), StreamError(error))
		ask = |t, input| EngineHost.make_ask(t.request(input), |raw| t.result(raw))

		## The raw request, as `Task.request`. It holds one place of the engine's
		## in-flight bound until the stream ends.
		request : StreamTask(input, update, error), input -> Engine.Request
		request = |t, input| {
			props = |bytes, handles, refusal| { task: t.name, input: bytes, handles, timeout_ms: t.timeout_ms, memory_mib: t.memory_mib, on_quit: t.on_quit, on_dispose: Stop, on_cancel: Stop, prepared: Unprepared, refusal }
			match (t.send)(input) {
				Ok({ bytes, handles }) => WorkerRuntime.stream_request(props(bytes, handles, None))
				Err(why) => WorkerRuntime.stream_request(props([], [], refusal_of(why)))
			}
		}

		## Read one raw result of a `request`.
		result : StreamTask(input, update, error), Engine.Result -> Try(Frame(update), StreamError(error))
		result = |t, res| frame_of(WorkerRuntime.stream_outcome(res), t.receive_update, t.receive)
	}

	## Create a task that sends the page a sequence of updates while it runs.
	##
	## ```roc
	## ticks : Worker.StreamTask(U64, U64, [WrongContext])
	## ticks = Worker.stream({
	## 	name: "example.org/clock/ticks",
	## 	run!: |wanted| Ok(
	## 		Stream.custom(
	## 			0.U64,
	## 			Ok(wanted),
	## 			|n| if (n >= wanted) Err(NoMore) else Ok((System.sleep!(100).map_ok(|_| n + 1), n + 1)),
	## 		),
	## 	),
	## })
	## ```
	##
	## The page is given all unread updates in one turn, at most once for each frame
	## that it can show. While 256 updates or 64 KiB of them are unread, the job
	## waits in its next update without a thread. One update encodes to at most
	## 64 KiB, and a larger one ends the stream with `Lost(Contract)`.
	stream : StreamProps(input, update, error) -> StreamTask(input, update, error)
		where [input.Wire.Sendable, update.Wire.Sendable, error.Wire.Sendable]
	stream = |props| {
		{ name, run!, timeout, memory_limit, on_quit } = props
		{
			name,
			timeout_ms: timeout_ms_of(timeout),
			memory_mib: memory_mib_of(name, memory_limit),
			on_quit,
			send: |input| sent(name, input),
			receive_update: |bytes| received_update(name, bytes),
			receive: |bytes, handles| received_end(name, bytes, handles),
			entry!: |bytes, handles| {
				is_shared = can_share(handles)
				input = held_input(name, bytes, handles)
				holder = if (is_shared) [input] else []
				kept_until(holder, streamed!(name, run!(input)))
			},
		}
	}

	## `resource(task, input, body)` follows the task's answers as `input`
	## changes. It gives `body` a signal holding the task's answer for the
	## current input, an `Engine.Remote(output, Worker.Error(error))`.
	##
	## The job for the first input starts at mount. When `input` changes to an
	## unequal value, the job for the old one is stopped and one for the new
	## value starts, in the same turn, so no answer for an old input is ever
	## shown and the app keeps no request serial. Meanwhile the layer is
	## `Pending` and keeps the previous answer. An equal input asks nothing,
	## so a job that failed (`Refused`, say) is asked for again only when the
	## input changes. Disposing the site stops its job. Readers of the layer do
	## no work while it is unchanged.
	##
	## `task` is a [Task] or a preparation's [PreparedTask]: anything with
	## `request` and `result`.
	resource : work, Signal(ctx, input), (Signal(In(ctx, Engine.Remote(output, Error(error))), Engine.Remote(output, Error(error))) -> Elem(In(ctx, Engine.Remote(output, Error(error))))) -> Elem(ctx)
		where [work.request : work, input -> Engine.Request, work.result : work, Engine.Result -> Try(output, Error(error)), input.is_eq : input, input -> Bool, output.is_eq : output, output -> Bool, error.is_eq : error, error -> Bool]
	resource = |work, input, body| Engine.resource(input, EngineHost.follow(work), body)

	## Like `resource`, for an input that is sometimes not a question: `Run(i)`
	## asks for a job on `i`, and `Skip` stops any job and clears the answer
	## (an empty search box, a form that is not valid yet).
	resource_when : work, Signal(ctx, [Run(input), Skip]), (Signal(In(ctx, Engine.Remote(output, Error(error))), Engine.Remote(output, Error(error))) -> Elem(In(ctx, Engine.Remote(output, Error(error))))) -> Elem(ctx)
		where [work.request : work, input -> Engine.Request, work.result : work, Engine.Result -> Try(output, Error(error)), input.is_eq : input, input -> Bool, output.is_eq : output, output -> Bool, error.is_eq : error, error -> Bool]
	resource_when = |work, input, body| Engine.resource(input, EngineHost.follow_when(work), body)

	## `gather(task, inputs, body)` asks the task one job per input (the
	## shards, ranges or batches of one question, which the pool spreads
	## over its workers) and gives `body` an `Engine.Gathered` layer: each
	## job's state as it settles, and the whole list in input order once
	## every job has answered. A new list of inputs stops the old
	## question's jobs, as `resource` does; with `on_cancel: Finish` a worker
	## keeps its prepared state. Each job takes a slot of the in-flight
	## bound, so split a question into no more parts than it allows; the
	## pool queues jobs beyond its concurrency limit by itself.
	gather : work, Signal(ctx, List(input)), (Signal(In(ctx, Engine.Gathered(output, Error(error))), Engine.Gathered(output, Error(error))) -> Elem(In(ctx, Engine.Gathered(output, Error(error))))) -> Elem(ctx)
		where [work.request : work, input -> Engine.Request, work.result : work, Engine.Result -> Try(output, Error(error)), input.is_eq : input, input -> Bool, output.is_eq : output, output -> Bool, error.is_eq : error, error -> Bool]
	gather = |work, inputs, body| Engine.gather(|input| EngineHost.make_ask(work.request(input), |raw| work.result(raw)), inputs, body)

	## Follow a job from `Unasked` through `Working` to its result.
	Status(output, error) : [Unasked, Working, Answered(output), Failed(error), Timeout, Refused, NotSent(WorkerRuntime.NotSent), TooDeep, NanKeys, TooManyFiles, Lost(WorkerRuntime.WorkFault)]

	## A worker resource's value as a [Status], so a view matches one flat union
	## instead of `Failed(Failed(problem))`. While a newer job is `Working`,
	## `remote.answered()` still gives the previous answer.
	status : Engine.Remote(output, Error(error)) -> Status(output, error)
	status = |remote| match (remote.request, remote.answer) {
		(Pending, _) => Working
		(Idle, Answered(output)) => Answered(output)
		(Idle, Failed(Failed(error))) => Failed(error)
		(Idle, Failed(Timeout)) => Timeout
		(Idle, Failed(Refused)) => Refused
		(Idle, Failed(NotSent(why))) => NotSent(why)
		(Idle, Failed(TooDeep)) => TooDeep
		(Idle, Failed(NanKeys)) => NanKeys
		(Idle, Failed(TooManyFiles)) => TooManyFiles
		(Idle, Failed(Lost(fault))) => Lost(fault)
		(Idle, Unanswered) => Unasked
	}

	# -- Preparations ---------------------------------------------------------

	## Choose a name unique across tasks and preparations. `prepare!` can
	## read files supplied in the input and must produce the same state
	## for the same input. Its tasks share its error type. The input
	## must implement `Wire.Sendable`. The state stays in the worker.
	PreparationProps(init, state, error) := {
		name : Str,
		prepare! : init => Try(state, error),
	}

	## A preparation: a possibly expensive step from an input of type `init`
	## (a parsed document, an index) to a `state` that several of its tasks
	## read. Make one with `preparation`, make its tasks with `task`, and
	## register it once with `registration`, listing its tasks' entries.
	##
	## Keeping the state is an optimisation the runtime may or may not
	## achieve: a worker that prepared an input may keep the state and run
	## later jobs over the same input from it, so they cost the task, not the
	## preparation. It shows in time and in the monitor, never in an answer:
	## a job's answer is exactly what preparing afresh and running the task
	## would give, and a task never changes the state. A preparation that
	## fails (`prepare!` answers `Err(error)`) answers `Failed(error)` to each
	## job that waits for it, and is not kept: a job asked for later prepares
	## again. The state never crosses to the page.
	Preparation(init, state, error) : WorkerPreparation(init, state, error)

	## The preparation a props record describes:
	## `Worker.preparation({ name: "example.org/notes/document", prepare!: |text| Ok(lines_of(text)) })`.
	##
	## The input says where the data is, and `prepare!` loads it: a `File`, a
	## path in a database or a request to make, with the settings that go with
	## it. It encodes to at most 64 KiB beside its files. Give it to the host
	## once with `keep` and ask over the [Kept] it answers. For data that can
	## change, also put its version in the input, because a worker that lost the
	## state prepares it again from there.
	preparation : PreparationProps(init, state, error) -> Preparation(init, state, error)
		where [init.Wire.Sendable, error.Wire.Sendable]
	preparation = |props| {
		{ name, prepare! } = props
		{
			name,
			build!: |bytes, handles| {
				is_shared = can_share(handles)
				input = held_input(name, bytes, handles)
				holder = if (is_shared) [input] else []
				kept_until(holder, prepare!(input))
			},
			send: |init| Wire.encode_with_handles(name, init, ForLookup),
			fail: |error| encoded_answer(name, error, 1),
		}
	}

	## Configure a task as in [TaskProps]. Its `run!` function receives
	## the prepared state and the job's input.
	PreparedTaskProps(state, input, output, error) := {
		name : Str,
		run! : (state, input => Try(output, error)),
		timeout : [Unlimited, Ms(Clock.Milliseconds)] ?? Unlimited,
		on_dispose : [Stop, Keep] ?? Stop,
		on_cancel : [Stop, Finish] ?? Stop,
		memory_limit : MemoryLimit ?? Unlimited,
		on_quit : [Stop, Finish] ?? Stop,
	}

	## An input that the host keeps for a preparation, from the preparation's
	## `keep`. A question over it sends the task's own input alone. The host lets
	## the input go, with each state made from it, when the last copy is dropped.
	Kept(init) :: { handle : EngineHost.HostHandle }.{

		## Whether both are one kept input. Two inputs kept from equal values are not.
		is_eq : Kept(init), Kept(init) -> Bool
		is_eq = |a, b| a.handle.is_eq(b.handle)
	}

	## Why the host did not keep an input: `TooManyKept` when it keeps `limit`
	## already, `Refused` when too many requests are open, and `NotSent` as for a
	## job. The input is then not kept.
	KeepError : WorkerRuntime.KeepError

	## What a preparation's task is asked: what the preparation was given and
	## the task's own `input`, for `request`, `resource` and `resource_when`.
	## `Kept(kept)` names an input that the host keeps. `Value(init)` is a small
	## input, such as a folder and a sort order, which each question encodes again.
	Question(init, input) : { init : [Value(init), Kept(Kept(init))], input : input }

	## A preparation's task's entry for its preparation's `registration`,
	## from the task's `registration()`: the task's name and how it runs on
	## the typed state.
	PreparedTaskEntry(state) :: { name : Str, run! : (state, List(U8), List(WorkerRuntime.Handle) => List(U8)) }

	## A task of a preparation, from a `Question(init, input)` to `output`,
	## failing with the preparation's `error`. Use it as a [Task] is used:
	## `ask` in an effect site, or `Worker.resource` and
	## `Worker.resource_when`.
	PreparedTask(init, state, input, output, error) :: {
		name : Str,
		prep : Str,
		timeout_ms : U32,
		memory_mib : U32,
		on_quit : [Stop, Finish],
		on_dispose : [Stop, Keep],
		on_cancel : [Stop, Finish],
		send_init : (init -> Try({ bytes : List(U8), handles : List(WorkerRuntime.Held) }, [TooDeep, NanKeys])),
		send_input : (input -> Try({ bytes : List(U8), handles : List(WorkerRuntime.Held) }, [TooDeep, NanKeys])),
		receive : (List(U8), List(WorkerRuntime.Handle) -> Answer(output, error)),
		entry : PreparedTaskEntry(state),
	}.{

		## The task's entry for its preparation's `registration`.
		registration : PreparedTask(init, state, input, output, error) -> PreparedTaskEntry(state)
		registration = |t| t.entry

		## The task's name, as `Task.name` gives a task's.
		name : PreparedTask(init, state, input, output, error) -> Str
		name = |t| t.name

		## Ask over a preparation with this task's own result reader retained.
		ask : PreparedTask(init, state, input, output, error), Question(init, input) -> Effect.Ask(output, Error(error))
		ask = |t, input| EngineHost.make_ask(t.request(input), |raw| t.result(raw))

		## The raw request to run the task on `input` over the preparation's
		## `init`, for the asker protocol and pure tests. Both are snapshots,
		## encoded when the request is made. Use `ask` in a typed plan. If
		## either is nested past the payload bound, nothing is sent and the
		## result is `TooDeep`; if either holds two NaN keys in a dictionary,
		## `NanKeys`. A `Value` past 64 KiB is `NotSent(TooLarge(_))`.
		request : PreparedTask(init, state, input, output, error), Question(init, input) -> Engine.Request
		request = |t, { init, input }| {
			framed = |bytes, handles, prepared, refusal| WorkerRuntime.request({ task: t.name, input: bytes, handles, timeout_ms: t.timeout_ms, memory_mib: t.memory_mib, on_quit: t.on_quit, on_dispose: t.on_dispose, on_cancel: t.on_cancel, prepared, refusal })
			refused = |refusal| framed([], [], Unprepared, refusal)
			match (t.send_input)(input) {
				Err(why) => refused(refusal_of(why))
				Ok(asked) =>
					match init {
						Kept({ handle }) => framed(asked.bytes, asked.handles, FromKept({ name: t.prep, kept: handle }), None)
						Value(value) =>
							match initial(t.send_init, value) {
								Ok({ bytes, handles }) => framed(bytes.concat(asked.bytes), handles.concat(asked.handles), Prepared({ name: t.prep, input_len: bytes.len(), input_handles: handles.len() }), None)
								Err(refusal) => refused(refusal)
							}
					}
			}
		}

		## The answer to a `request`, as `Task.result`.
		result : PreparedTask(init, state, input, output, error), Engine.Result -> Try(output, Error(error))
		result = |t, res| answered(res, t.receive)
	}
}

## The public preparation aliases this opaque implementation. Its methods
## have a distinct lexical scope from Worker.task while retaining the same
## bytes, file readers and one captured preparation state.
WorkerPreparation(init, state, error) :: {
	name : Str,
	build! : (List(U8), List(WorkerRuntime.Handle) => Try(state, error)),
	send : (init -> Try({ bytes : List(U8), handles : List(WorkerRuntime.Held) }, [TooDeep, NanKeys])),
	fail : (error -> List(U8)),
}.{

	## Give the host an input to keep, and ask over the [Worker.Kept] that it
	## answers:
	##
	## ```roc
	## Engine.watch_latest(
	## 	cells.file.signal(),
	## 	|file| [lines.keep(file)],
	## 	Engine.react(
	## 		|_, answer| match answer {
	## 			Ok(kept) => [cells.lines.set(Here(kept))]
	## 			Err(why) => [cells.message.set(Worker.explain_not_kept(why))]
	## 		},
	## 	),
	## )
	## ```
	##
	## Clear the cell when the file changes. Until the answer comes, it would
	## still name the old one.
	##
	## The input encodes to at most 64 KiB beside its files, once. A worker
	## prepares the state at the first question, and again if it has lost it.
	keep : Worker.Preparation(init, state, error), init -> Effect.Ask(Worker.Kept(init), Worker.KeepError)
	keep = |p, init| EngineHost.make_ask(p.keep_request(init), |raw| WorkerRuntime.keep_outcome(raw).map_ok(|handle| { handle: handle }))

	## The raw request of `keep`, for pure tests.
	keep_request : Worker.Preparation(init, state, error), init -> Engine.Request
	keep_request = |p, init| match initial(p.send, init) {
		Ok({ bytes, handles }) => WorkerRuntime.keep_request({ input: bytes, handles, refusal: None })
		Err(refusal) => WorkerRuntime.keep_request({ input: [], handles: [], refusal })
	}

	## Run a task against the prepared state. The task shares the
	## preparation's error type. Its input and output must implement
	## `Wire.Sendable`. Choose a name unique across all tasks
	## and preparations.
	task : Worker.Preparation(init, state, error), Worker.PreparedTaskProps(state, input, output, error) -> Worker.PreparedTask(init, state, input, output, error)
		where [input.Wire.Sendable, output.Wire.Sendable, error.Wire.Sendable]
	task = |p, props| {
		{ name, run!, timeout, on_dispose, on_cancel, memory_limit, on_quit } = props
		{
			name,
			prep: p.name,
			timeout_ms: timeout_ms_of(timeout),
			memory_mib: memory_mib_of(name, memory_limit),
			on_quit,
			on_dispose,
			on_cancel,
			send_init: p.send,
			send_input: |input| sent(name, input),
			receive: |bytes, handles| received(name, bytes, handles),
			entry: {
				name,
				run!: |state, bytes, handles| {
					is_shared = can_share(handles)
					input = held_input(name, bytes, handles)
					holder = if (is_shared) [input] else []
					kept_until(holder, answer_of(name, run!(state, input)))
				},
			},
		}
	}

	## The preparation's entry for `Engine.Program.with_workers`, with the
	## entries of the tasks that read its state
	## (`document.registration([summary.registration(), search.registration()])`).
	## It registers the preparation's name and each task's name; a name
	## registered twice is a contract error when the app mounts, and a job
	## of a task the preparation does not list is a contract error in the
	## worker.
	registration : Worker.Preparation(init, state, error), List(Worker.PreparedTaskEntry(state)) -> WorkerRuntime.Registration
	registration = |p, entries| {
		name = p.name
		build! = p.build!
		fail = p.fail
		WorkerRuntime.registration_prepared(
			name,
			entries.map(|e| e.name),
			|bytes, handles| {
				built = build!(bytes, handles)
				WorkerRuntime.kept(
					{ prep: name, failed: built.is_err() },
					|asked, tbytes, thandles| match entries.find_first(|e| e.name == asked) {
						Ok(e) =>
							match built {
								Ok(state) => {
									run! = e.run!
									run!(state, tbytes, thandles)
								}
								Err(error) => fail(error)
							}
						Err(_) => crash "contract: worker task \"${asked}\" is not a task of the preparation \"${name}\""
					},
				)
			},
		)
	}
}

## A job's input, decoded with the files its worker's host minted handles
## for, in the request's order, which carry the job's effects. The page
## wrote it with the same compiled module, and the reader accepts every
## value the writer writes (`WireCodec.max_cbor_depth`), so a refusal is
## a platform bug, or a handwritten codec whose parser does not read what
## its encoder writes: the app's contract error.
held_input : Str, List(U8), List(WorkerRuntime.Handle) -> input where [input.Wire.Sendable]
held_input = |name, bytes, handles| match Wire.decode_with_held(bytes, handles) {
	Ok(input) => input
	Err(_) => crash "contract: worker task \"${name}\" was sent bytes that are not its input type, or its encoder wrote a key twice"
}

## What an app's function made of a job's input, which `holder` held until then.
## Nothing else holds an input, so a function that uses it twice would get a wrong
## value. A stream can start from its input, so it is held until the stream ends.
## The holder is a list, because its length is asked for here, after the function.
# TODO(one-value-twice)
kept_until : List(input), made -> made
kept_until = |holder, made| if (holder.len() > 1) crash "internal: a job's input has more than one holder" else made

## Whether a second holder of these handles changes nothing, as with a file. A
## database must close when the job drops it.
can_share : List(WorkerRuntime.Handle) -> Bool
can_share = |handles| handles.all(|attachment| HandleWire.kind(HandleWire.held(attachment).handle) == FileInternal.kind)

expect {
	file = EngineHost.handle_from_box(Box.box(0x1010001.U64))
	database = EngineHost.handle_from_box(Box.box(0x1540001.U64))
	(can_share([]), can_share(HandleWire.on_page([file])), can_share(HandleWire.on_page([file, database]))) == (True, True, False)
}

## A job's answer as its entry returns it: the tokens of the files it
## holds, then its bytes and a byte that says whether it is `Ok` (0) or
## `Err` (1). An answer nested past the payload bound is the one byte `2`
## with no files (its files drop with the value), which the page reads as
## `TooDeep`; the worker and its prepared state are kept. One holding a
## dictionary with two NaN keys is the one byte `4`, read as `NanKeys`,
## likewise. An answer holding more files than an answer may is the one
## byte `3` with no files, read as `TooManyFiles`; its files stay the job's
## and drop with it.
answer_of : Str, Try(output, error) -> List(U8) where [output.Wire.Sendable, error.Wire.Sendable]
answer_of = |name, answer| match answer {
	Ok(value) => encoded_answer(name, value, 0)
	Err(error) => encoded_answer(name, error, 1)
}

## One side of an answer, with its flag byte.
encoded_answer : Str, value, U8 -> List(U8) where [value.Wire.Sendable]
encoded_answer = |name, value, flag| match Wire.encode_with_handles(name, value, AsGiven) {
	Ok({ handles, .. }) if handles.len() > WorkerRuntime.answer_file_limit => WorkerRuntime.task_answer(name, [3], [])
	Ok({ bytes, handles }) => WorkerRuntime.task_answer(name, bytes.append(flag), handles)
	Err(TooDeep) => WorkerRuntime.task_answer(name, [2], [])
	Err(NanKeys) => WorkerRuntime.task_answer(name, [4], [])
}

## A job's answer as the page reads it: the task's output, its own error,
## or that its answer was nested past the payload bound, held two NaN keys
## in a dictionary or held more files than an answer may.
Answer(output, error) : [Value(output), TaskError(error), TooDeep, NanKeys, TooManyFiles]

## A job's answer as the page reads it, with the files the page now holds
## for it. The decode failures are platform bugs: both instances are one
## compiled module, and the reader accepts every value the writer writes
## (`WireCodec.max_cbor_depth`). The one exception is a handwritten codec
## whose parser does not read what its encoder writes, the app's contract
## error.
received : Str, List(U8), List(WorkerRuntime.Handle) -> Answer(output, error) where [output.Wire.Sendable, error.Wire.Sendable]
received = |name, bytes, handles| {
	body = bytes.drop_last(1)
	match bytes.last() {
		Ok(0) => match Wire.decode_with_held(body, handles) {
			Ok(value) => Value(value)
			Err(_) => crash "contract: worker task \"${name}\" answered with bytes that are not its output type, or its encoder wrote a key twice"
		}
		Ok(1) => match Wire.decode_with_held(body, handles) {
			Ok(error) => TaskError(error)
			Err(_) => crash "contract: worker task \"${name}\" answered with bytes that are not its error type, or its encoder wrote a key twice"
		}
		Ok(2) if body.is_empty() => TooDeep
		Ok(3) if body.is_empty() => TooManyFiles
		Ok(4) if body.is_empty() => NanKeys
		_ => crash "contract: worker task \"${name}\" answered without saying whether it succeeded"
	}
}

## How a streaming job ended, as the page reads its answer.
StreamAnswer(error) : [Done, Broke(error), Unstarted(error), EndTooDeep, EndNanKeys, EndTooManyFiles]

## A streaming job: send each update, then answer how the stream ended. The
## answer is a task's, with 0 for a stream that ran out, 1 for an item's error and
## 5 for a stream that never started.
streamed! : Str, Try(Stream(Try(update, error)), error) => List(U8) where [update.Wire.Sendable, error.Wire.Sendable]
streamed! = |name, started| match started {
	Err(error) => encoded_answer(name, error, 5)
	Ok(updates) =>
		match WorkerRuntime.stream!(name, updates, |update| sent_update(name, update)) {
			Ok({}) => WorkerRuntime.task_answer(name, [0], [])
			Err(Item(error)) => encoded_answer(name, error, 1)
			Err(Unsent(TooDeep)) => WorkerRuntime.task_answer(name, [2], [])
			Err(Unsent(NanKeys)) => WorkerRuntime.task_answer(name, [4], [])
		}
}

received_end : Str, List(U8), List(WorkerRuntime.Handle) -> StreamAnswer(error) where [error.Wire.Sendable]
received_end = |name, bytes, handles| {
	body = bytes.drop_last(1)
	error = |{}| Wire.decode_with_held(body, handles) ?? crash "contract: streaming task \"${name}\" answered with bytes that are not its error type, or its encoder wrote a key twice"
	match bytes.last() {
		Ok(0) if body.is_empty() => Done
		Ok(1) => Broke(error({}))
		Ok(5) => Unstarted(error({}))
		Ok(2) if body.is_empty() => EndTooDeep
		Ok(3) if body.is_empty() => EndTooManyFiles
		Ok(4) if body.is_empty() => EndNanKeys
		_ => crash "contract: streaming task \"${name}\" answered without saying how it ended"
	}
}

sent_update : Str, update -> Try(List(U8), [TooDeep, NanKeys]) where [update.Wire.Sendable]
sent_update = |name, update| match Wire.encode_with_handles(name, update, AsGiven) {
	Ok({ bytes, handles: [] }) => Ok(bytes)
	Ok(_) => crash "contract: streaming task \"${name}\" sent an update that holds a file, and an update carries none"
	Err(why) => Err(why)
}

received_update : Str, List(U8) -> update where [update.Wire.Sendable]
received_update = |name, bytes| Wire.decode_with_held(bytes, []) ?? crash "contract: streaming task \"${name}\" sent bytes that are not its update type, or its encoder wrote a key twice"

frame_of : WorkerRuntime.StreamOutcome, (List(U8) -> update), (List(U8), List(WorkerRuntime.Handle) -> StreamAnswer(error)) -> Try(Worker.Frame(update), Worker.StreamError(error))
frame_of = |outcome, receive_update, receive| match outcome {
	Updates(updates) => Ok(Updates(updates.map(receive_update)))
	End(Reply({ output, handles })) =>
		match receive(output, WorkerRuntime.on_page(handles)) {
			Done => Ok(Ended)
			Broke(error) => Err(Failed(error))
			Unstarted(error) => Err(NotStarted(error))
			EndTooDeep => Err(TooDeep)
			EndNanKeys => Err(NanKeys)
			EndTooManyFiles => Err(TooManyFiles)
		}
	End(NotSent(why)) => Err(NotSent(why))
	End(Lost(fault)) => Err(Lost(fault))
	End(Timeout) => Err(Timeout)
	End(Refused) => Err(Refused)
}

## A worker request's result as a task's: its answer, or why there is none.
answered : Engine.Result, (List(U8), List(WorkerRuntime.Handle) -> Answer(output, error)) -> Try(output, [Failed(error), Timeout, Refused, NotSent(WorkerRuntime.NotSent), TooDeep, NanKeys, TooManyFiles, Lost(WorkerRuntime.WorkFault)])
answered = |res, receive| answer_from(WorkerRuntime.outcome(res), receive)

answer_from : WorkerRuntime.Outcome, (List(U8), List(WorkerRuntime.Handle) -> Answer(output, error)) -> Try(output, [Failed(error), Timeout, Refused, NotSent(WorkerRuntime.NotSent), TooDeep, NanKeys, TooManyFiles, Lost(WorkerRuntime.WorkFault)])
answer_from = |outcome, receive| match outcome {
	Reply({ output, handles }) =>
		match receive(output, WorkerRuntime.on_page(handles)) {
			Value(value) => Ok(value)
			TaskError(error) => Err(Failed(error))
			TooDeep => Err(TooDeep)
			NanKeys => Err(NanKeys)
			TooManyFiles => Err(TooManyFiles)
		}
	NotSent(why) => Err(NotSent(why))
	Lost(fault) => Err(Lost(fault))
	Timeout => Err(Timeout)
	Refused => Err(Refused)
}

## A request's payload and the files it refers to, or why it is not sent:
## `TooDeep` when the input is nested past the payload bound, `NanKeys` when
## a dictionary in it holds two NaN keys.
sent : Str, input -> Try({ bytes : List(U8), handles : List(WorkerRuntime.Held) }, [TooDeep, NanKeys]) where [input.Wire.Sendable]
sent = |name, input| Wire.encode_with_handles(name, input, AsGiven)

## A preparation's input as it is sent, within the limit for one.
initial : (init -> Try({ bytes : List(U8), handles : List(WorkerRuntime.Held) }, [TooDeep, NanKeys])), init -> Try({ bytes : List(U8), handles : List(WorkerRuntime.Held) }, WorkerRuntime.Refusal)
initial = |send, init| {
	encoded = send(init) ? refusal_of
	if (encoded.bytes.len() > WorkerRuntime.kept_limits.bytes) Err(TooLarge) else Ok(encoded)
}

## Why a request's input is not sent, as the request's `refusal`.
refusal_of : [TooDeep, NanKeys] -> WorkerRuntime.Refusal
refusal_of = |why| match why {
	TooDeep => TooDeep
	NanKeys => NanKeys
}

## Convert a non-zero millisecond timeout (or `Unlimited`) to wire milliseconds.
timeout_ms_of : [Unlimited, Ms(Clock.Milliseconds)] -> U32
timeout_ms_of = |timeout| match timeout {
	Unlimited => 0
	Ms(ms) => ms.to_u32()
}

memory_mib_of : Str, Worker.MemoryLimit -> U32
memory_mib_of = |name, limit| match WorkerRuntime.checked_memory_mib(limit) {
	Ok(mib) => mib
	Err(InvalidMemoryLimit(mib)) => crash "contract: worker task \"${name}\" has a memory_limit of ${mib.to_str()} MiB; it takes 1 to ${WorkerRuntime.most_memory_mib.to_str()}"
}

## The two request forms expose the same engine request through ask and request.
expect {
	task : Worker.Task(U64, U64, Worker.Never)
	task = Worker.task({ name: "test/ask", run!: |n| Ok(n + 1) })
	preparation : Worker.Preparation(Str, U64, Worker.Never)
	preparation = Worker.preparation({ name: "test/prepare", prepare!: |text| Ok(text.count_utf8_bytes()) })
	prepared = preparation.task({ name: "test/prepare/add", run!: |length, n| Ok(length + n) })
	question = { init: Value("input"), input: 7.U64 }
	{ task: task.ask(7).sent(), prepared: prepared.ask(question).sent() } == { task: task.request(7), prepared: prepared.request(question) }
}

## The host finds a state by the bytes of a `Value`, so equal inputs make equal
## requests, however their dictionaries were built.
expect {
	counts : Worker.Preparation(Dict(Str, U8), U64, Worker.Never)
	counts = Worker.preparation({ name: "test/counts", prepare!: |all| Ok(all.len()) })
	add = counts.task({ name: "test/counts/add", run!: |length, n| Ok(length + n) })
	one = Dict.from_list([("b", 2.U8), ("a", 1)])
	other = Dict.from_list([("a", 1.U8), ("b", 2)])
	add.request({ init: Value(one), input: 7 }) == add.request({ init: Value(other), input: 7 })
}

## A question over a kept input has the task's own input alone, and neither form
## sends an input past the limit.
expect {
	names : Worker.Preparation(Str, U64, Worker.Never)
	names = Worker.preparation({ name: "test/names", prepare!: |text| Ok(text.count_utf8_bytes()) })
	add = names.task({ name: "test/names/add", run!: |length, n| Ok(length + n) })
	kept : Worker.Kept(Str)
	kept = { handle: EngineHost.handle_from_box(Box.box(0x1580001.U64)) }
	base = { task: "test/names/add", input: WireCodec.encode(7.U64), handles: [], timeout_ms: 0, memory_mib: 0, on_quit: Stop, on_dispose: Stop, on_cancel: Stop, prepared: FromKept({ name: "test/names", kept: kept.handle }), refusal: None }
	long = Str.repeat("a", WorkerRuntime.kept_limits.bytes)
	refused = { ..base, input: [], prepared: Unprepared, refusal: TooLarge }
	(add.request({ init: Kept(kept), input: 7 }) == WorkerRuntime.request(base))
		and (add.request({ init: Value(long), input: 7 }) == WorkerRuntime.request(refused))
		and (names.keep_request(long) == WorkerRuntime.keep_request({ input: [], handles: [], refusal: TooLarge }))
		and (names.keep_request("a") == WorkerRuntime.keep_request({ input: WireCodec.encode("a"), handles: [], refusal: None }))
		and kept == kept
}

Chain := [Link(Chain), End].{
	parser_for : _
	encoder_for : _
	is_eq : _
}

chain : U64 -> Chain
chain = |levels| {
	var $value = Chain.End
	for _ in (0.U64).until(levels) {
		$value = Chain.Link($value)
	}
	$value
}

## The task writer bounds depth and file attachments and rejects ambiguous NaN keys.
expect {
	deep : Try(Chain, Worker.Never)
	deep = Ok(chain(129))
	files : Try(List(FileInternal.File), Worker.Never)
	files = Ok((0.U64).until(65).fold([], |held, i| held.append(FileInternal.held_file(EngineHost.handle_from_box(Box.box(0x1010001 + i))))))
	keys : Try(Dict(F64, U8), Worker.Never)
	keys = Ok(Dict.empty().insert(F64.nan, 1).insert(F64.nan, 2))
	{ at_bound: sent("chain", chain(128)).is_ok(), past_bound: sent("chain", chain(129)).is_err(), deep: answer_of("chain", deep), many: answer_of("files", files), nan: answer_of("keys", keys) } == {
		at_bound: True,
		past_bound: True,
		deep: [0, 0, 0, 0, 2],
		many: [0, 0, 0, 0, 3],
		nan: [0, 0, 0, 0, 4],
	}
}

## A task that cannot fail matches its result without a Failed arm.
expect {
	receive : List(U8), List(WorkerRuntime.Handle) -> Answer(U64, Worker.Never)
	receive = |bytes, handles| received("test/double", bytes, handles)
	outcome = Reply({ output: WireCodec.encode(42.U64).append(0), handles: [] })
	shown = match answer_from(outcome, receive) {
		Ok(n) => n.to_str()
		Err(Timeout) => "late"
		Err(Refused) => "refused"
		Err(NotSent(_)) => "not sent"
		Err(TooDeep) => "too deep"
		Err(NanKeys) => "NaN keys"
		Err(TooManyFiles) => "too many files"
		Err(Lost(_)) => "lost"
	}
	shown == "42"
}

## WorkerRuntime.outcome maps Refused through answer_from to Err(Refused).
expect {
	receive : List(U8), List(WorkerRuntime.Handle) -> Answer(U64, Worker.Never)
	receive = |bytes, handles| received("test/refused", bytes, handles)
	answer_from(Refused, receive) == Err(Refused)
}
