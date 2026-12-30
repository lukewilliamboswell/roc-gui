import engine.Engine
import engine.EngineHost
import FileInternal
import HandleWire
import ServiceWire
import StreamHost

## macOS worker registration and the adapters at the UI and worker
## boundaries. It preserves the prepared state's one opaque box. Requests
## and answers carry host handles of any kind alike (`HandleWire`).
WorkerRuntime := [].{

	## A handle a job receives, as its input's parser takes it.
	Handle : HandleWire.Attachment

	## A handle leaving in a request or an answer, with its kind's request record.
	Held : HandleWire.Held

	## Hosted file operations supplied by the platform to a running job.
	JobEffects : FileInternal.JobEffects

	## Worker faults are platform results, apart from a task's own answer.
	WorkFault : [Contract, ResourceLimit, OutOfMemory, AppCrash, ExpectFailed, Unavailable, Executor, Internal]

	## Why a request was not sent. This request took no handle.
	##
	## - `HandleUnavailable`: it has a handle twice that one holder uses at a
	##   time, or one that an earlier request took.
	## - `ExclusiveInPreparation`: it gives a preparation such a handle.
	## - `TooManyHandles`: it has more than 64, or more of a kind than a job can
	##   hold.
	## - `TooDeep` and `NanKeys`: its input cannot be encoded.
	## - `TooLarge`: a preparation's input encodes to more than `limit` bytes.
	##   Give it a file or the name of the data, and load the data in `prepare!`.
	NotSent : [HandleUnavailable, ExclusiveInPreparation, TooManyHandles, TooDeep, NanKeys, TooLarge({ limit : U64 })]

	## Why an input was not kept. `TooManyKept` means that the page already
	## keeps `limit` of them, `NoRoom` that it holds as many files and other
	## handles as it can, and `Refused` that too many requests are open.
	KeepError : [TooManyKept({ limit : U64 }), NoRoom, Refused, NotSent(NotSent)]

	## A sentence for the log or a message about an input that was not kept.
	explain_not_kept : KeepError -> Str
	explain_not_kept = |why| match why {
		TooManyKept({ limit }) => "The page keeps ${limit.to_str()} inputs already; drop one that no question needs."
		NoRoom => "The page holds as many files and other handles as it can; drop some that it no longer needs."
		Refused => "Too many requests are open; keep the input when some have ended."
		NotSent(reason) => explain_not_sent(reason)
	}

	## A sentence for the log or a message about a request that was not sent.
	explain_not_sent : NotSent -> Str
	explain_not_sent = |why| match why {
		HandleUnavailable => "The request has a handle twice, or one that an earlier request took."
		ExclusiveInPreparation => "A preparation keeps its state after the job, so it cannot take a handle that one holder uses at a time."
		TooManyHandles => "The request has more handles than a job can hold."
		TooDeep => "The input has more than 128 nested levels."
		NanKeys => "A dictionary in the input has two NaN keys."
		TooLarge({ limit }) => "The preparation's input encodes to more than ${limit.to_str()} bytes; give it a file or the name of the data, and load the data in prepare!."
	}

	## What one page may give preparations: the most bytes that an input encodes
	## to beside its files, and the most inputs that the host keeps at once.
	kept_limits : { bytes : U64, inputs : U64 }
	kept_limits = { bytes: 65_536, inputs: 256 }

	## A worker task as the catalogue holds it: a namespaced name
	## (`"example.org/search/filter"`) and its effectful entry `run!`, from input
	## bytes and the handles the worker's host minted for the handles its request
	## carried to its answer, `n:u32 (token:u64)* output:rest`.
	## `Worker` makes one from a typed task; apps list it in `with_workers`.
	##
	## A preparation registers under its own name with the names of the
	## tasks that read its state (`tasks`), and `prepare!` builds the
	## prepared value those tasks read. A standalone task has no
	## `tasks`. A preparation's `run!`, and a task's `prepare!`, are contract
	## errors.
	Registration :: { name : Str, is_preparation : Bool, tasks : List(Str), run! : (List(U8), List(Handle) => List(U8)), prepare! : (List(U8), List(Handle) => Prepared) }

	## For the worker adapter: the task `name`, whose effectful entry `run!`
	## turns a request's input bytes and the handles it carried into its
	## answer, `n:u32 (token:u64)* output:rest`. It runs in a worker
	## instance, where it may call the platform's hosted effects on those
	## handles and on builders it opens.
	registration : Str, (List(U8), List(Handle) => List(U8)) -> Registration
	registration = |name, run!| { name, is_preparation: False, tasks: [], run!, prepare!: not_prepared }

	## For the worker adapter: the preparation `name`, whose state the tasks
	## `tasks` read. `prepare!` turns the preparation's input bytes and its
	## files into the [Prepared] value a worker instance may keep between
	## jobs; every answer must be what preparing afresh and asking would give.
	registration_prepared : Str, List(Str), (List(U8), List(Handle) => Prepared) -> Registration
	registration_prepared = |name, tasks, prepare!| { name, is_preparation: True, tasks, run!: |_, _| crash "contract: worker task \"${name}\" is a preparation; ask one of its tasks", prepare! }

	## A preparation's state as the worker adapter builds it: the
	## preparation's name and `ask!`, a closure over the typed state that
	## runs one of its tasks, `ask!(task, input_bytes, files)`, and answers as
	## a task's entry does. `work_prepare!` turns it into the [Kept] value
	## the worker's host holds.
	Prepared :: { prep : Str, failed : Bool, ask! : (Str, List(U8), List(Handle) => List(U8)) }

	## For the worker adapter: the prepared state of the preparation `prep`, or
	## its error, which each question that already waits for it is told.
	kept : { prep : Str, failed : Bool }, (Str, List(U8), List(Handle) => List(U8)) -> Prepared
	kept = |{ prep, failed }, ask!| { prep, failed, ask! }

	## A preparation's state as a worker instance holds it between jobs:
	## the preparation's name and `ask!`, which runs one of its tasks on the
	## job's handles, `ask!(task, input_bytes, handles)`. It takes handles, not
	## files, and captures the job effects `work_prepare!` was handed, so no
	## function value appears in its type. The state never crosses a
	## boundary; the worker's host keeps one `Box(Kept)` as the page's host keeps
	## one opaque instance handle, and every answer matches preparing afresh.
	Kept :: { prep : Str, failed : Bool, ask! : (Str, List(U8), List(Box(U64)) => List(U8)) }.{

		## Whether `prepare!` answered an error, so the host keeps this only for
		## the questions that wait for it now.
		failed : Kept -> Bool
		failed = |held| held.failed
	}

	## For the platform's hosts: a worker instance's job entry. It runs the task
	## named in `name:str input:rest` with the handles the instance's host minted
	## for the job's files, in the request's order, and returns its answer,
	## `n:u32 (token:u64)* output:rest`: the instance's tokens of the files the
	## answer holds, then the answer's bytes. A name that is not a task
	## registered in this module, or the name of a preparation's task (those run
	## through `work_prepare!` and `work_ask!`), is a contract error that poisons
	## this worker instance only.
	work! : List(Registration), JobEffects, List(U8), List(Box(U64)) => List(U8)
	work! = |registrations, effects, payload, handles| {
		(name, at) = get_str(payload, 0, "job payload")
		match registrations.find_first(|r| r.name == name) {
			Ok(r) if !r.is_preparation => {
				run! = r.run!
				owned_bytes(run!(payload.drop_first(at), HandleWire.in_job(handles, effects)))
			}
			Ok(_) => crash "contract: worker task \"${name}\" is a preparation; ask one of its tasks"
			Err(_) =>
				if registrations.any(|r| r.tasks.contains(name)) {
					crash "contract: worker task \"${name}\" belongs to a preparation; its jobs run through the preparation"
				} else {
					crash "contract: worker task \"${name}\" is not registered in this module"
				}
		}
	}

	## For the platform's hosts: a worker instance's preparation entry. It runs
	## the preparation named in `prep:str init:rest` on that input and the
	## handles of the preparation's files and returns the state the instance
	## keeps. A name that is not a preparation registered in this module is a
	## contract error that poisons this worker instance only.
	work_prepare! : List(Registration), JobEffects, List(U8), List(Box(U64)) => Kept
	work_prepare! = |registrations, effects, payload, handles| {
		(prep, at) = get_str(payload, 0, "prepare payload")
		match registrations.find_first(|r| r.name == prep and r.is_preparation) {
			Ok(r) => {
				prepare! = r.prepare!
				prepared = prepare!(payload.drop_first(at), HandleWire.in_job(handles, effects))
				ask! = prepared.ask!
				{ prep: prepared.prep, failed: prepared.failed, ask!: |task, bytes, task_handles| ask!(task, bytes, HandleWire.in_job(task_handles, effects)) }
			}
			Err(_) => crash "contract: worker task \"${prep}\" is not a preparation registered in this module"
		}
	}

	## For the platform's hosts: a job of a preparation's task on the state an
	## instance keeps, `task:str input:rest` with the handles of the task's
	## own files, answering as `work!` does.
	work_ask! : Kept, List(U8), List(Box(U64)) => List(U8)
	work_ask! = |held, payload, handles| {
		(task, at) = get_str(payload, 0, "job payload")
		ask! = held.ask!
		owned_bytes(ask!(task, payload.drop_first(at), handles))
	}

	## For the worker layer: a job's answer as its entry returns it,
	## `n:u32 (token:u64)* output:rest`, from the answer's bytes and the
	## handles it holds, of any kind, in the order the bytes refer to them.
	## Each must be a handle the job holds. An answer may hold at most
	## `answer_file_limit` handles (64): the worker layer refuses larger answers
	## as `TooManyFiles` before reaching this function, so exceeding the limit
	## here is a platform bug.
	task_answer : Str, List(U8), List(Held) -> List(U8)
	task_answer = |name, bytes, handles| {
		if handles.len() > WorkerRuntime.answer_file_limit {
			crash "internal: worker task \"${name}\" answered with ${handles.len().to_str()} handles past the bound of ${WorkerRuntime.answer_file_limit.to_str()} the worker layer refuses"
		}
		var $b = put_u32(List.with_capacity(4 + 8 * handles.len() + bytes.len()), handles.len().to_u32_wrap())
		for h in handles {
			$b = put_u64($b, h.handle.token())
		}
		$b.concat(bytes)
	}

	## How many handles one worker message may carry, a request or an
	## answer alike (64).
	message_handle_limit : U64
	message_handle_limit = 64

	## The handles an answer gave the page, for the output's parser.
	on_page : List(EngineHost.HostHandle) -> List(Handle)
	on_page = HandleWire.on_page

	## For the worker layer: how many handles one job's answer may hold.
	answer_file_limit : U64
	answer_file_limit = WorkerRuntime.message_handle_limit

	## Validation errors for the worker task catalogue.
	CatalogueError : [TooManyTasks(Str), DuplicateTask(Str)]

	## Format a [CatalogueError] for a contract diagnostic.
	format_catalogue_error : CatalogueError -> Str
	format_catalogue_error = |err| match err {
		TooManyTasks(name) => "contract: with_workers registers more than ${(64.U64).to_str()} worker tasks (task \"${name}\" is over the bound)"
		DuplicateTask(name) => "contract: worker task \"${name}\" is registered twice in with_workers"
	}

	## Validation errors for a worker service request check.
	CheckError : [TruncatedPayload, TruncatedName, InvalidNameUtf8, UnregisteredTask(Str)]

	## Format a [CheckError] for the engine service-check boundary.
	format_check_error : CheckError -> Str
	format_check_error = |err| match err {
		TruncatedPayload => "truncated worker payload"
		TruncatedName => "truncated worker name"
		InvalidNameUtf8 => "invalid UTF-8 in worker name"
		UnregisteredTask(name) => "worker task ${Str.inspect(name)} is not registered; add its registration to with_workers"
	}

	## For test platforms and harnesses: the catalogue rule `with_workers`
	## enforces, as a value: the registered names in order, or the contract
	## error for a duplicate name or more than 64 registrations.
	catalogue : List(Registration) -> Try(List(Str), CatalogueError)
	catalogue = |registrations| {
		var $names = []
		for r in registrations {
			for name in [r.name].concat(r.tasks) {
				if $names.len() >= 64 {
					return Err(TooManyTasks(name))
				}
				if $names.contains(name) {
					return Err(DuplicateTask(name))
				}
				$names = $names.append(name)
			}
		}
		Ok($names)
	}

	## The one worker request kind. The bytes stay independent of its Blob
	## handles and each provided range is checked when the batch applies.
	service_kind : U16
	service_kind = 8

	## Result tag for a worker request refused by the host's queued-request
	## backstop (distinct from the engine's pre-admission `Refused` outcome;
	## `outcome` maps both to `Refused`).
	refused_answer : U16
	refused_answer = 12

	## The largest `memory_limit`, 1 TiB.
	most_memory_mib : U32
	most_memory_mib = 1_048_576

	## A task's memory limit as a request carries it: MiB, and 0 for none.
	checked_memory_mib : [Unlimited, Mib(U32)] -> Try(U32, [InvalidMemoryLimit(U32)])
	checked_memory_mib = |limit| match limit {
		Unlimited => Ok(0)
		Mib(mib) if mib >= 1 and mib <= WorkerRuntime.most_memory_mib => Ok(mib)
		Mib(mib) => Err(InvalidMemoryLimit(mib))
	}

	## Encoded task input and the handles it holds (each with its kind's
	## request record), timeout, memory limit and lifetime.
	RequestProps : {
		task : Str,
		input : List(U8),
		handles : List(Held),
		timeout_ms : U32,
		memory_mib : U32,
		on_quit : [Stop, Finish],
		on_dispose : [Stop, Keep],
		on_cancel : [Stop, Finish],
		prepared : [Unprepared, Prepared({ name : Str, input_len : U64, input_handles : U64 }), FromKept({ name : Str, kept : EngineHost.HostHandle })],
		refusal : Refusal,
	}

	## Why the worker layer sends nothing of a request.
	Refusal : [None, TooDeep, NanKeys, TooLarge]

	## Frame a worker request, carrying any codec or file-count refusal to admission.
	## Its job can say how far it has come (`Worker.report_progress!`).
	request : RequestProps -> Engine.Request
	request = |props| framed(props, { kind: WorkerRuntime.service_kind, before: [], delivery: OneShotWithProgress })

	## Validate the task name against the program catalogue before publishing a request.
	check : List(Str), U16, List(U8) -> Try({}, CheckError)
	check = |names, kind, payload| {
		at = if (kind == WorkerRuntime.service_kind) 0 else if (kind == WorkerRuntime.stream_kind) 1 else return Ok({})
		(name, _) = read_text(payload, at) ? |err| match err {
			TruncatedPayload => TruncatedPayload
			TruncatedName => TruncatedName
			InvalidNameUtf8 => InvalidNameUtf8
		}
		if (names.contains(name)) Ok({}) else Err(UnregisteredTask(name))
	}

	## A worker completion, with the handles its answer gave the page, or
	## the reason no task answer was delivered.
	Outcome : [Reply({ output : List(U8), handles : List(EngineHost.HostHandle) }), Timeout, Refused, NotSent(NotSent), Lost(WorkFault)]

	## Strictly interpret a worker answer from the generic effect channel.
	outcome : Engine.Result -> Outcome
	outcome = |raw| match EngineHost.service_outcome(raw) {
		Ok(service) => outcome_of(service)
		Err(_) => crash "contract: Worker.result was given a result that is not from a worker request"
	}

	# -- Kept inputs ----------------------------------------------------------

	## The request kind that gives the host a preparation's input to keep, the tag
	## of the answer with its handle, and the tag that says how many it keeps.
	keep_kind : U16
	keep_kind = 185

	kept_answer : U16
	kept_answer = 193

	too_many_kept_answer : U16
	too_many_kept_answer = 194

	## The kind of the handle of a kept input.
	kept_handle_kind : U8
	kept_handle_kind = 88

	## Frame a request to keep an encoded input and its files:
	## `most:u32 input:u32+bytes n:u32 record*n`.
	keep_request : { input : List(U8), handles : List(Held), refusal : Refusal } -> Engine.Request
	keep_request = |{ input, handles, refusal }| {
		local_refusal = local_refusal_of(refusal, handles)
		is_sent = local_refusal == None
		payload = put_records(put_u32(put_u32([], WorkerRuntime.kept_limits.inputs.to_u32_wrap()), input.len().to_u32_wrap()).concat(input), handles)
		policy : EngineHost.ServicePolicy
		policy = { dispose: Cancel, supersede: Cancel, keep_current: Allow, delivery: OneShot, exclusive: 0 }
		EngineHost.service_request({ kind: WorkerRuntime.keep_kind, payload: if (is_sent) payload else [], handles: if (is_sent) handles.map(|h| h.handle) else [], policy, local_refusal })
	}

	## Strictly interpret the answer to a `keep_request`.
	keep_outcome : Engine.Result -> Try(EngineHost.HostHandle, KeepError)
	keep_outcome = |raw| match EngineHost.service_outcome(raw) {
		Ok(service) => keep_outcome_of(service)
		Err(_) => crash "contract: a preparation's keep was given a result that is not from its request"
	}

	# -- Streaming tasks ------------------------------------------------------

	## The request kind of a streaming task: a byte that says which unread updates
	## the host keeps (0, all of them), then a worker request.
	stream_kind : U16
	stream_kind = 184

	## The tag of an answer with updates. It is never a stream's last one, which is
	## the job's ordinary answer.
	update_answer : U16
	update_answer = 192

	## The most bytes that one update encodes to.
	most_update_bytes : U64
	most_update_bytes = 65_536

	## Frame a streaming request. Each answer reaches the site until the last one.
	stream_request : RequestProps -> Engine.Request
	stream_request = |props| framed(props, { kind: WorkerRuntime.stream_kind, before: [0], delivery: Subscription })

	## What a stream's site gets at once: the bytes of each update that came since
	## the last answer, oldest first, or how the job ended.
	StreamOutcome : [Updates(List(List(U8))), End(Outcome)]

	## The updates of `count:u32 (length:u32 bytes)*count`. Each is a view of the
	## answer's bytes, so nothing is copied here.
	updates_of : List(U8) -> Try(List(List(U8)), [Malformed])
	updates_of = |payload| {
		count = u32_at(payload, 0)?
		var $updates = List.with_capacity(count.min(payload.len() // 4))
		var $at = 4
		for _ in (0.U64).until(count) {
			size = u32_at(payload, $at)?
			if size > payload.len() - $at - 4 {
				return Err(Malformed)
			}
			$updates = $updates.append(payload.sublist({ start: $at + 4, len: size }))
			$at = $at + 4 + size
		}
		if (count > 0 and $at == payload.len()) Ok($updates) else Err(Malformed)
	}

	## Strictly interpret one answer of a streaming request.
	stream_outcome : Engine.Result -> StreamOutcome
	stream_outcome = |raw| match EngineHost.service_outcome(raw) {
		Ok(service) => stream_outcome_of(service)
		Err(_) => crash "contract: StreamTask.result was given a result that is not from a streaming request"
	}

	## Inside the job: take one item of the stream at a time and give the page
	## its bytes, from `encode`. The next item is taken once the host has these.
	## It ends at the first `Err`, or at an update that `encode` refuses.
	stream! : Str, Stream(Try(update, error)), (update -> Try(List(U8), why)) => Try({}, [Item(error), Unsent(why)])
	stream! = |name, updates, encode| {
		var $rest = updates
		while True {
			match Stream.next!($rest) {
				Done => return Ok({})
				Skip({ rest }) => {
					$rest = rest
				}
				One({ item: Ok(update), rest }) => {
					match encode(update) {
						Ok(bytes) => emit!(name, bytes)
						Err(why) => return Err(Unsent(why))
					}
					$rest = rest
				}
				One({ item: Err(error), .. }) => return Err(Item(error))
			}
		}
	}
}

framed : WorkerRuntime.RequestProps, { kind : U16, before : List(U8), delivery : [OneShotWithProgress, Subscription] } -> Engine.Request
framed = |props, { kind, before, delivery }| {
	kept = match props.prepared {
		FromKept({ kept: handle, .. }) => [handle]
		_ => []
	}
	refusal = local_refusal_of(props.refusal, props.handles)
	is_sent = refusal == None
	# A quit waits for this job, so the host hears that there is none.
	(payload, local_refusal) = match refusal {
		Refused(why) if props.on_quit == Finish => (before.concat(unsent_payload(props, why)), None)
		Refused(_) => (before.concat(ServiceWire.put_str([], props.task)), refusal)
		None => (before.concat(request_payload(props)), None)
	}
	policy : EngineHost.ServicePolicy
	policy = { dispose: if (props.on_dispose == Keep or props.on_quit == Finish) Keep else Cancel, supersede: Cancel, keep_current: Allow, delivery: if (delivery == Subscription) Subscription else OneShotWithProgress, exclusive: 0 }
	EngineHost.service_request({ kind, payload, handles: if (is_sent) kept.concat(props.handles.map(|h| h.handle)) else [], policy, local_refusal })
}

local_refusal_of : WorkerRuntime.Refusal, List(WorkerRuntime.Held) -> [None, Refused(List(U8))]
local_refusal_of = |refusal, handles| match refusal {
	None if handles.len() > WorkerRuntime.message_handle_limit => Refused([3])
	None => None
	TooDeep => Refused([1])
	NanKeys => Refused([2])
	TooLarge => Refused([4])
}

local_refusal_named : List(U8) -> WorkerRuntime.NotSent
local_refusal_named = |body| match body {
	[1] => TooDeep
	[2] => NanKeys
	[3] => TooManyHandles
	[4] => TooLarge({ limit: WorkerRuntime.kept_limits.bytes })
	_ => crash "internal: a worker request was refused for an unknown reason"
}

keep_outcome_of : EngineHost.ServiceOutcome -> Try(EngineHost.HostHandle, WorkerRuntime.KeepError)
keep_outcome_of = |service| match service {
	Refused => Err(Refused)
	LocalRefused(body) => Err(NotSent(local_refusal_named(body)))
	Answered({ tag: 193, payload: [], handles: [handle] }) if HandleWire.kind(handle) == WorkerRuntime.kept_handle_kind => Ok(handle)
	Answered({ tag: 194, payload: [0], handles: [] }) => Err(TooManyKept({ limit: WorkerRuntime.kept_limits.inputs }))
	Answered({ tag: 194, payload: [1], handles: [] }) => Err(NoRoom)
	Answered({ tag: 11, payload: [kind], handles: [] }) =>
		match no_answer(kind) {
			NotSent(why) => Err(NotSent(why))
			Lost(_) => crash "contract: a preparation's keep was answered with a worker fault"
		}
	_ => crash "contract: a preparation's keep was given a result that is not from its request"
}

## A kept input's answer is its handle, and each reason not to keep it is an error.
expect {
	handle = EngineHost.handle_from_box(Box.box(0x1580001.U64))
	file = EngineHost.handle_from_box(Box.box(0x1010001.U64))
	answer = |tag, payload, handles| keep_outcome_of(Answered({ tag, payload, handles })).map_ok(|kept| kept.is_eq(handle))
	[answer(193, [], [handle]), answer(194, [0], []), answer(194, [1], []), answer(11, [25], []), keep_outcome_of(LocalRefused([4])).map_ok(|_| False), keep_outcome_of(Refused).map_ok(|_| False)] == [
		Ok(True),
		Err(TooManyKept({ limit: 256 })),
		Err(NoRoom),
		Err(NotSent(ExclusiveInPreparation)),
		Err(NotSent(TooLarge({ limit: 65_536 }))),
		Err(Refused),
	] and HandleWire.kind(file) != WorkerRuntime.kept_handle_kind
}

emit! : Str, List(U8) => {}
emit! = |name, bytes| match StreamHost.emit!(bytes) {
	0 => {}
	145 => crash "contract: streaming task \"${name}\" sent an update of ${bytes.len().to_str()} bytes, and one update can have ${WorkerRuntime.most_update_bytes.to_str()}; keep large data in the worker or write it to a file, and send what the page shows"
	144 => crash "internal: streaming task \"${name}\" sent an update from a job that is no stream"
	254 => crash "internal: streaming task \"${name}\" sent an update outside a worker task"
	_ => crash "internal: streaming task \"${name}\" got an unknown answer from the host"
}

stream_outcome_of : EngineHost.ServiceOutcome -> WorkerRuntime.StreamOutcome
stream_outcome_of = |service| match service {
	Answered({ tag: 192, payload, handles: [] }) => Updates(WorkerRuntime.updates_of(payload) ?? crash "contract: malformed updates of a stream")
	ended => End(outcome_of(ended))
}

u32_at : List(U8), U64 -> Try(U64, [Malformed])
u32_at = |bytes, at| match bytes.sublist({ start: at, len: 4 }) {
	[a, b, c, d] => Ok(a.to_u64() + b.to_u64().shl_wrap(8) + c.to_u64().shl_wrap(16) + d.to_u64().shl_wrap(24))
	_ => Err(Malformed)
}

## An answer's updates keep their order and their bounds, and an empty one counts.
expect WorkerRuntime.updates_of([3, 0, 0, 0, 2, 0, 0, 0, 7, 8, 0, 0, 0, 0, 1, 0, 0, 0, 9]) == Ok([[7, 8], [], [9]])
expect [[], [0, 0, 0, 0], [1, 0, 0, 0], [1, 0, 0, 0, 2, 0, 0, 0, 7], [1, 0, 0, 0, 0, 0, 0, 0, 7], [255, 255, 255, 255]].all(|bytes| WorkerRuntime.updates_of(bytes) == Err(Malformed))

outcome_of : EngineHost.ServiceOutcome -> WorkerRuntime.Outcome
outcome_of = |service| match service {
	Refused => Refused
	LocalRefused(body) => NotSent(local_refusal_named(body))
	Answered({ tag: 7, payload: [], handles: [] }) => Timeout
	Answered({ tag: 12, payload: [], handles: [] }) => Refused
	Answered({ tag: 11, payload: [kind], handles: [] }) => no_answer(kind)
	Answered({ tag: 195, payload, handles: [] }) => NotSent(local_refusal_named(payload))
	Answered({ tag: 10, payload, handles }) => {
		complete = FileInternal.decode_worker_answer(payload, handles) ?? crash "contract: malformed worker answer"
		Reply(complete)
	}
	_ => crash "contract: Worker.result was given a result that is not from a worker request"
}

## A plain task cannot be called as a preparation.
not_prepared : List(U8), List(WorkerRuntime.Handle) => WorkerRuntime.Prepared
not_prepared = |_, _| crash "internal: a task that is not a preparation was prepared"

## A request that can't be sent, with the reason in place of what it had.
unsent_payload : WorkerRuntime.RequestProps, List(U8) -> List(U8)
unsent_payload = |props, why| {
	bare = request_payload({ ..props, input: [], handles: [], prepared: Unprepared })
	bare.drop_last(1).append(3).concat(why)
}

request_payload : WorkerRuntime.RequestProps -> List(U8)
request_payload = |props| {
	{ task, input, handles, timeout_ms, memory_mib, on_quit, on_cancel, prepared, .. } = props
	encoded = put_records(put_u32(put_str([], task), input.len().to_u32_wrap()).concat(input), handles)
	policy : [Stop, Finish] -> U8
	policy = |choice| match choice {
		Stop => 1
		Finish => 2
	}
	next = put_u32(put_u32(encoded, timeout_ms), memory_mib).append(policy(on_quit)).append(policy(on_cancel))
	match prepared {
		Unprepared => next.append(0)
		Prepared({ name, input_len, input_handles }) => {
			if input_len > input.len() or input_handles > handles.len() {
				crash "contract: worker task ${Str.inspect(task)} says its preparation exceeds the request"
			}
			put_u32(put_u32(put_str(next.append(1), name), input_len.to_u32_wrap()), input_handles.to_u32_wrap())
		}
		FromKept({ name, .. }) => put_str(next.append(2), name)
	}
}

## The host hears of a job that a quit waits for, also when it can't be sent.
expect {
	base = { task: "a", input: [], handles: [], timeout_ms: 0, memory_mib: 0, on_quit: Finish, on_dispose: Stop, on_cancel: Stop, prepared: Unprepared, refusal: TooDeep }
	unsent_payload(base, [1]) == [1, 0, 0, 0, 97, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 1, 3, 1]
		and outcome_of(Answered({ tag: 195, payload: [1], handles: [] })) == NotSent(TooDeep)
}

## A timeout of 30 minutes, and the longest that the type has, reach the host as they are.
expect {
	base = { task: "a", input: [], handles: [], timeout_ms: 1_800_000, memory_mib: 0, on_quit: Stop, on_dispose: Stop, on_cancel: Stop, prepared: Unprepared, refusal: None }
	sent = |props| request_payload(props).drop_first(13).take_first(4)
	sent(base) == [0x40, 0x77, 0x1b, 0] and sent({ ..base, timeout_ms: 4_294_967_295 }) == [255, 255, 255, 255]
}

## The number of handles that travel beside `bytes`, and each one's record.
put_records : List(U8), List(WorkerRuntime.Held) -> List(U8)
put_records = |bytes, handles| {
	var $bytes = put_u32(bytes, handles.len().to_u32_wrap())
	for held in handles {
		$bytes = $bytes.concat(held.record)
	}
	$bytes
}

put_u32 : List(U8), U32 -> List(U8)
put_u32 = ServiceWire.put_u32

put_u64 : List(U8), U64 -> List(U8)
put_u64 = ServiceWire.put_u64

put_str : List(U8), Str -> List(U8)
put_str = ServiceWire.put_str

read_text : List(U8), U64 -> Try((Str, U64), [TruncatedPayload, TruncatedName, InvalidNameUtf8])
read_text = |bytes, at| match bytes.drop_first(at) {
	[a, b, c, d, .. as rest] => {
		count = a.to_u64() + b.to_u64().shl_wrap(8) + c.to_u64().shl_wrap(16) + d.to_u64().shl_wrap(24)
		if count > rest.len() {
			return Err(TruncatedName)
		}
		name = Str.from_utf8(rest.take_first(count)) ? |_| InvalidNameUtf8
		Ok((name, at + 4 + count))
	}
	_ => Err(TruncatedPayload)
}

get_str : List(U8), U64, Str -> (Str, U64)
get_str = |bytes, at, at_name| read_text(bytes, at) ?? crash "contract: malformed ${at_name}"

owned_bytes : List(U8) -> List(U8)
owned_bytes = |out| match out {
	[] => []
	[first, .. as rest] => List.with_capacity(out.len()).append(first).concat(rest)
}

no_answer : U8 -> [NotSent(WorkerRuntime.NotSent), Lost(WorkerRuntime.WorkFault)]
no_answer = |class| match class {
	1 => Lost(Contract)
	2 => Lost(ResourceLimit)
	3 => Lost(OutOfMemory)
	4 => Lost(AppCrash)
	5 => Lost(ExpectFailed)
	6 => Lost(Unavailable)
	7 => Lost(Executor)
	8 => Lost(Internal)
	24 => NotSent(HandleUnavailable)
	25 => NotSent(ExclusiveInPreparation)
	26 => NotSent(TooManyHandles)
	_ => crash "contract: effect result tag 11 carries unknown fault class ${class.to_str()}"
}

## Every fault class is distinct, and the refusals say that nothing was sent.
expect [1, 2, 3, 4, 5, 6, 7, 8].map(no_answer) == [Contract, ResourceLimit, OutOfMemory, AppCrash, ExpectFailed, Unavailable, Executor, Internal].map(|fault| Lost(fault))

expect [24, 25, 26].map(no_answer) == [HandleUnavailable, ExclusiveInPreparation, TooManyHandles].map(|why| NotSent(why))

## A request writes each handle's request record in order, whatever its
## kind: a file's range, and nothing for a kind without one. An answer
## gives the page every handle in order, a file's snapshot skipped.
expect {
	file = EngineHost.handle_from_box(Box.box(0x1010001.U64))
	probe = EngineHost.handle_from_box(Box.box(0x2020001.U64))
	range = ServiceWire.put_u64(ServiceWire.put_u64([], 4), 3)
	payload = request_payload({ task: "a", input: [], handles: [{ handle: file, record: range }, { handle: probe, record: [] }], timeout_ms: 0, memory_mib: 513, on_quit: Stop, on_dispose: Stop, on_cancel: Stop, prepared: Unprepared, refusal: None })
	carried = payload.drop_first(9).take_first(4 + 16)
	snapshot = ServiceWire.put_str(ServiceWire.put_str(ServiceWire.put_u64(ServiceWire.put_u32([], 2), 10), "a.bin"), "")
	reply = outcome_of(Answered({ tag: 10, payload: snapshot.concat([7]), handles: [file, probe] }))
	kinds = match reply {
		Reply({ output, handles }) => (output, handles.len())
		_ => ([], 0)
	}
	carried == ServiceWire.put_u32([], 2).concat(range) and payload.drop_first(29) == [0, 0, 0, 0, 1, 2, 0, 0, 1, 1, 0] and kinds == ([7], 2)
}

## The worker catalogue lists its names in order, and a duplicate name or a
## 65th registration is the contract error that names the task.
expect {
	reg = |name| WorkerRuntime.registration(name, |b, _| b)
	var $many = []
	var $i = 0.U64
	while $i < 65 {
		$many = $many.append(reg("p${$i.to_str()}"))
		$i = $i + 1
	}
	actual = [
		Str.inspect(WorkerRuntime.catalogue([reg("a"), reg("b")])),
		Str.inspect(WorkerRuntime.catalogue([reg("a"), reg("b"), reg("a")]).map_err(WorkerRuntime.format_catalogue_error)),
		Str.inspect(WorkerRuntime.catalogue($many.take_first(64)).is_ok()),
		Str.inspect(WorkerRuntime.catalogue($many).map_err(WorkerRuntime.format_catalogue_error)),
	]
	expected = [
		"Ok([\"a\", \"b\"])",
		"Err(\"contract: worker task \\\"a\\\" is registered twice in with_workers\")",
		"True",
		"Err(\"contract: with_workers registers more than 64 worker tasks (task \\\"p64\\\" is over the bound)\")",
	]
	actual == expected
}

## The dedicated worker refusal answer tag (12) decodes to Refused.
expect {
	outcome_of(Answered({ tag: WorkerRuntime.refused_answer, payload: [], handles: [] })) == Refused
		and outcome_of(Refused) == Refused
		and outcome_of(Answered({ tag: 7, payload: [], handles: [] })) == Timeout
		and outcome_of(Answered({ tag: 11, payload: [3], handles: [] })) == Lost(OutOfMemory)
		and outcome_of(Answered({ tag: 11, payload: [4], handles: [] })) == Lost(AppCrash)
		and outcome_of(Answered({ tag: 11, payload: [8], handles: [] })) == Lost(Internal)
}

expect [Unlimited, Mib(1), Mib(1_048_576), Mib(0), Mib(1_048_577)].map(WorkerRuntime.checked_memory_mib) == [Ok(0), Ok(1), Ok(1_048_576), Err(InvalidMemoryLimit(0)), Err(InvalidMemoryLimit(1_048_577))]
