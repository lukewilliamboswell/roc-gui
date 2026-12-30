import engine.Engine as Upstream
import engine.EngineHost
import engine.WireCodec
import Effect
import HandleWire
import ServiceWire

## macOS file handles, worker file builders, and their request/answer boundary.
FileInternal := [].{

	## An immutable handle to a file given to the app, or a byte range of one.
	## A file carries its display name, media type and size. Its bytes stay
	## outside the UI heap until a read asks for them. Keep it as long as it is
	## needed: its handle is released with its last reference.
	File :: { blob : EngineHost.HostHandle, name : Str, mime : Str, size : U64, start : U64, len : U64, reach : Reach }.{

		## The file's leaf display name, without a directory path.
		name : File -> Str
		name = |file| file.name

		## The file's media type, or `""` when unknown.
		mime : File -> Str
		mime = |file| file.mime

		## How many bytes this file or range holds.
		size : File -> U64
		size = |file| file.len

		## The byte range relative to this file. An outside range answers
		## `Err(OutsideFile)`.
		slice : File, { start : U64, len : U64 } -> Try(File, [OutsideFile])
		slice = |file, { start, len }|
			if start > file.len or len > file.len - start {
				Err(OutsideFile)
			} else {
				Ok({ ..file, start: file.start + start, len })
			}

		## Cover the file with consecutive read spans of at most `chunk`
		## bytes. An empty file has one empty span, so a loop that reads each span
		## hears when the file was filled since it was opened. A zero chunk answers
		## `Err(ZeroChunk)`.
		spans : File, U64 -> Try(List({ start : U64, len : U64 }), [ZeroChunk])
		spans = |file, chunk| {
			if chunk == 0 {
				return Err(ZeroChunk)
			}
			if file.len == 0 {
				return Ok([{ start: 0, len: 0 }])
			}
			var $spans = []
			var $at = 0.U64
			while $at < file.len {
				len = (file.len - $at).min(chunk)
				$spans = $spans.append({ start: $at, len })
				$at = $at + len
			}
			Ok($spans)
		}

		## Equal files share the same host handle, byte range and name.
		is_eq : File, File -> Bool
		is_eq = |a, b| a.start == b.start and a.len == b.len and a.name == b.name and a.blob.is_eq(b.blob)

		## The file's name and size in diagnostic output.
		to_inspect : File -> Str
		to_inspect = |file| "File(${Str.inspect(file.name)}, ${file.len.to_str()} bytes)"

		## A native file URL for the whole file. A byte range has no URL of its own.
		object_url : File -> Effect.Ask(Str, FileError)
		object_url = |file| ask_file(
			file,
			{
				kind: 14,
				payload: range_payload([], file, 0),
				read: file_answer(19, |bytes| Ok(Str.from_utf8(bytes) ?? bad_answer("an object URL must be UTF-8"))),
			},
		)

		## Read a checked range of this file in a worker job. Output bytes
		## belong to the job. The range must lie within the file or range, and
		## a stale file answers `Unreadable`.
		read! : File, { start : U64, len : U64 } => Try(List(U8), [Unreadable, OutsideFile])
		read! = |file, { start, len }|
			if start > file.len or len > file.len - start {
				Err(OutsideFile)
			} else {
				read_within!(file, start, len)
			}

		## In a worker job, read the whole file or range as bytes. If it is
		## longer than `max_bytes`, 8 MiB by default, this reads nothing and
		## answers `TooLarge`. Read a large file with `chunks`.
		contents! : File, ReadProps => Try(List(U8), [Unreadable, TooLarge])
		contents! = |file, ReadProps.({ max_bytes })|
			if (file.len > max_bytes) Err(TooLarge) else read_within!(file, 0, file.len)

		## As `contents!`, decoded as UTF-8. Invalid bytes answer
		## `InvalidUtf8`. A byte-order mark is kept.
		contents_utf8! : File, ReadProps => Try(Str, [Unreadable, InvalidUtf8, TooLarge])
		contents_utf8! = |file, props| {
			bytes = File.contents!(file, props)?
			Str.from_utf8(bytes).map_err(|_| InvalidUtf8)
		}

		## In a worker job, the file or range in order, 64 KiB at a time, so
		## the job never holds all of it. A chunk can end inside a line or a
		## UTF-8 character. If the file was changed in place, `Unreadable` is
		## the last item. A file that was renamed or replaced still gives the
		## bytes it had. Each read starts at the beginning, and one that stops
		## early leaves nothing to close.
		chunks : File -> Stream(Try(List(U8), [Unreadable]))
		chunks = |file| Stream.custom(
			ReadFrom(0),
			Err(Unknown),
			|state| match state {
				ReadFrom(at) if at < file.len => {
					len = (file.len - at).min(chunk_bytes)
					match read_within!(file, at, len) {
						Ok(bytes) => Ok((Ok(bytes), ReadFrom(at + len)))
						Err(Unreadable) => Ok((Err(Unreadable), Ended))
					}
				}
				# An empty file can have been filled since.
				ReadFrom(0) => match read_within!(file, 0, 0) {
					Ok(_) => Err(NoMore)
					Err(Unreadable) => Ok((Err(Unreadable), Ended))
				}
				_ => Err(NoMore)
			},
		)

		## In a worker job, the 32-byte SHA-256 digest of the whole file or range,
		## however large. The host reads it a piece at a time, so the job never holds
		## the bytes. A file that was changed in place answers `Unreadable`. On the
		## page, ask `Files.sha256`.
		sha256! : File => Try(List(U8), [Unreadable])
		sha256! = |file| digest!(file, "sha256!", { before: 0, total: 0, reports: 0 })

		## As `sha256!`, and say while it reads how much of the job is done, as
		## `Worker.report_progress!` does after each MiB. The bytes read so far are
		## added to `before`, and `total` is the whole of the job, in bytes. So one bar
		## can follow a job that digests many files, and moves inside a large one too.
		## A streaming task and a preparation can't report, and one that does ends
		## with `Lost(Contract)`.
		sha256_with_progress! : File, { before : U64, total : [Known(U64), Unknown] } => Try(List(U8), [Unreadable])
		sha256_with_progress! = |file, { before, total }| digest!(
			file,
			"sha256_with_progress!",
			match total {
				Known(bytes) => { before, total: bytes, reports: 2 }
				Unknown => { before, total: 0, reports: 1 }
			},
		)

		## Carry a file by its read handle across a worker boundary.
		encoder_for : encoding -> (File, state -> Try(state, err))
			where [encoding.encode_handle : encoding, { attachment : HandleWire.Attachment, metadata : List(WireCodec.Field) }, state -> Try(state, err)]
		encoder_for = |encoding| {
			Encoding : encoding
			|file, encoder_state| {
				attachment = HandleWire.attach(file.blob, range_payload([], file, 0))
				Encoding.encode_handle(encoding, { attachment, metadata: [Text(file.name), Text(file.mime), Number(file.size), Number(file.start), Number(file.len)] }, encoder_state)
			}
		}

		## Decode the original file's metadata and validate its exact range.
		parser_for : encoding -> (state -> Try({ value : File, rest : state }, err))
			where [encoding.parse_handle : encoding, { fields : List(WireCodec.FieldKind), state : state } -> Try({ value : { attachment : HandleWire.Attachment, metadata : List(WireCodec.Field) }, rest : state }, err), encoding.invalid_value : encoding, state -> err]
		parser_for = |encoding| {
			Encoding : encoding
			|parser_state| {
				{ value: { attachment, metadata }, rest } = Encoding.parse_handle(encoding, { fields: [Text, Text, Number, Number, Number], state: parser_state })?
				match metadata {
					[Text(filename), Text(media_type), Number(total), Number(start), Number(len)] => {
						{ handle, reach } = HandleWire.take(attachment, FileInternal.kind) ? |_| Encoding.invalid_value(encoding, rest)
						file = FileInternal.placed_file({ ..FileInternal.held_file(handle), reach }, { name: filename, mime: media_type, size: total, start, len }) ? |_| Encoding.invalid_value(encoding, rest)
						Ok({ value: file, rest })
					}
					_ => Err(Encoding.invalid_value(encoding, rest))
				}
			}
		}
	}

	## A file a task's job is writing (`Files.build!`): private to the job,
	## which appends to it and then finishes it into an immutable [File]. It
	## cannot be sent anywhere: only the file it finishes into can be in an
	## answer. The builder's parts go when the job ends, whether or not it
	## finished, and a builder used after the call that opened it has ended
	## is a contract error.
	Builder :: { handle : Box(U64), name : Str, mime : Str, effects : JobEffects }.{

		## Append a copy of `bytes`. `TooLarge` when the bytes this job has
		## appended to its builders would exceed the `maxOutputBytes` mount
		## option (256 MiB by default): nothing is appended, and the job
		## decides what to do. Appending to a builder after `finish!` is a
		## contract error.
		append! : Builder, List(U8) => Try({}, [TooLarge])
		append! = |b, bytes| match (b.effects.append!)(Box.unbox(b.handle), bytes) {
			0 => Ok({})
			1 => Err(TooLarge)
			status => builder_refused(b, "append!", status)
		}

		## Append a file the job holds, or a range of one, by reference: the
		## bytes are not copied and do not count against `maxOutputBytes`.
		## Appending to a builder after `finish!` is a contract error.
		append_file! : Builder, File => {}
		append_file! = |b, f| {
			{ token, start, len } = file_ref(f)
			match (b.effects.append_file!)(Box.unbox(b.handle), token, start, len) {
				0 => {
					_ = (b.effects.wait_read!)()
					{}
				}
				status => builder_refused(b, "append_file!", status)
			}
		}

		## Finish the builder into an immutable file holding everything
		## appended, in order. Finishing twice is a contract error.
		finish! : Builder => File
		finish! = |b| {
			# The file takes over the builder's handle, so a job holds one
			# handle for each file it writes.
			token = Box.unbox(b.handle)
			match (b.effects.finish!)(token) {
				0 => {}
				status => builder_refused(b, "finish!", status)
			}
			size = (b.effects.size!)(token)
			{ blob: EngineHost.handle_from_box(b.handle), name: b.name, mime: b.mime, size, start: 0, len: size, reach: InJob(Box.box(b.effects)) }
		}
	}

	## How many bytes an open builder has.
	built_size! : Builder => U64
	built_size! = |b| (b.effects.size!)(Box.unbox(b.handle))

	## How a task's [Builder] starts: the new file's `name`, its media
	## `mime` type (`Auto`: the type of the file it starts from, or none),
	## and what it starts with: nothing (`Empty`), or the bytes of a file
	## the job holds (`From(file)`), by reference, without copying them.
	BuildProps := { name : Str, mime : [Auto, Mime(Str)] ?? Auto, start_from : [Empty, From(File)] ?? Empty }

	## For the platform's `Files.build!`: open a [Builder] with the job's
	## hosted effects, which the builder and the file it finishes carry.
	## `build!` has no file to carry the effects to it, so it is the one
	## effect a task reaches through a platform-only module.
	open_builder! : JobEffects, BuildProps => Builder
	open_builder! = |effects, props| {
		{ name: called, mime: wanted, start_from } = props
		type = match (wanted, start_from) {
			(Mime(m), _) => m
			(Auto, From(source)) => source.mime
			(Auto, Empty) => ""
		}
		handle = (effects.mint!)()
		status = (effects.open!)(Box.unbox(handle), called.to_utf8(), type.to_utf8())
		if status != 0 {
			crash "internal: the host could not open a builder (status ${status.to_str()})"
		}
		builder = Builder.{ handle, name: called, mime: type, effects }
		match start_from {
			Empty => {}
			From(source) => builder.append_file!(source)
		}
		builder
	}

	## File operation errors, taken as values by the app or worker task.
	## `Unavailable`: the host could not supply the result. `Refused`: the
	## request was not admitted or the host could not run it.
	FileError : [Unreadable, TooLarge, Unavailable, Refused, OutsideFile]

	## One file's result. `index` is its place in the list that was asked for.
	Digested : { index : U64, digest : Try(List(U8), FileError) }

	## Ask for the 32-byte SHA-256 digest of every file or range, without copying
	## one into the UI heap. The results come in lists, in the order in which the
	## files finish, until each file has answered once. A file that has none says
	## why in its own result. No files answer once, with an empty list.
	sha256 : List(File) -> Effect.Ask(List(Digested), [Refused])
	sha256 = |files| {
		var $payload = List.with_capacity(1 + 16 * files.len()).append(1)
		for file in files {
			$payload = ServiceWire.put_u64(ServiceWire.put_u64($payload, file.start), file.len)
		}
		Effect.ask(
			{
				kind: 13,
				payload: $payload,
				handles: files.map(|file| file.blob),
				policy: { dispose: Cancel, supersede: Cancel, keep_current: Allow, delivery: Parts, exclusive: 0 },
				local_refusal: None,
			},
			digests_answer(files.len()),
		)
	}

	StoreError : [KeyTooLong, DiskFull, Unreadable, Unavailable, Refused]
	StoredError : [KeyTooLong, Missing, TooManyHandles, Unavailable, Refused]
	RemoveError : [KeyTooLong, Unavailable, Refused]
	AssetError : [TooManyHandles, Unavailable, Refused]

	## For the platform's `Files.store`.
	store : Str, File -> Effect.Ask({}, StoreError)
	store = |key, file| Effect.ask(
		stored_request(61, ServiceWire.put_str(range_payload([], file, 4 + key.count_utf8_bytes()), key), [file.blob]),
		|outcome| match stored_outcome(outcome) {
			Done => Ok({})
			Failed(Missing) => bad_answer("nothing is missing from a store")
			Failed(TooManyHandles) => Err(Unavailable)
			Failed(KeyTooLong) => Err(KeyTooLong)
			Failed(DiskFull) => Err(DiskFull)
			Failed(Unreadable) => Err(Unreadable)
			Failed(Unavailable) => Err(Unavailable)
			Failed(Refused) => Err(Refused)
			Found(_) => bad_answer("a store has no file to give")
		},
	)

	## For the platform's `Files.asset`. The answers are those for a stored file.
	asset : Str -> Effect.Ask(File, AssetError)
	asset = |name| Effect.ask(
		stored_request(204, ServiceWire.put_str([], name), []),
		|outcome| match stored_outcome(outcome) {
			Found(file) => Ok(file)
			Failed(TooManyHandles) => Err(TooManyHandles)
			Failed(Unavailable) => Err(Unavailable)
			Failed(Refused) => Err(Refused)
			_ => bad_answer("wrong outcome for an asset")
		},
	)

	## For the platform's `Files.stored`.
	stored : Str -> Effect.Ask(File, StoredError)
	stored = |key| Effect.ask(
		stored_request(62, ServiceWire.put_str([], key), []),
		|outcome| match stored_outcome(outcome) {
			Found(file) => Ok(file)
			Failed(Missing) => Err(Missing)
			Failed(TooManyHandles) => Err(TooManyHandles)
			Failed(KeyTooLong) => Err(KeyTooLong)
			Failed(Unavailable) => Err(Unavailable)
			Failed(Refused) => Err(Refused)
			_ => bad_answer("wrong outcome for a stored file")
		},
	)

	## For the platform's `Files.remove`.
	remove : Str -> Effect.Ask({}, RemoveError)
	remove = |key| Effect.ask(
		stored_request(63, ServiceWire.put_str([], key), []),
		|outcome| match stored_outcome(outcome) {
			Done => Ok({})
			Failed(KeyTooLong) => Err(KeyTooLong)
			Failed(Unavailable) => Err(Unavailable)
			Failed(Refused) => Err(Refused)
			_ => bad_answer("wrong outcome for a removal")
		},
	)

	RememberError : [NotGranted, KeyTooLong, NotSaved, FileGone, NotPermitted, DiskFull, Unavailable, Refused]
	RememberedError : [NotGranted, KeyTooLong, Missing, FileGone, NoDisk(Str), NotPermitted, TooManyHandles, Unavailable, Refused]
	ForgetError : [NotGranted, KeyTooLong, Unavailable, Refused]

	## For the platform's `Files.remember`.
	remember : Str, File -> Effect.Ask({}, RememberError)
	remember = |key, file| Effect.ask(
		stored_request(205, ServiceWire.put_str([], key), [file.blob]),
		|outcome| match remembered_outcome(outcome) {
			Done => Ok({})
			Failed(NotGranted) => Err(NotGranted)
			Failed(KeyTooLong) => Err(KeyTooLong)
			Failed(NotSaved) => Err(NotSaved)
			Failed(FileGone) => Err(FileGone)
			Failed(NotPermitted) => Err(NotPermitted)
			Failed(DiskFull) => Err(DiskFull)
			Failed(Refused) => Err(Refused)
			Failed(Unavailable) | Failed(TooManyHandles) => Err(Unavailable)
			_ => bad_answer("wrong outcome for a file to remember")
		},
	)

	## For the platform's `Files.remembered`.
	remembered : Str -> Effect.Ask(File, RememberedError)
	remembered = |key| Effect.ask(
		stored_request(206, ServiceWire.put_str([], key), []),
		|outcome| match remembered_outcome(outcome) {
			Found(file) => Ok(file)
			Failed(NotGranted) => Err(NotGranted)
			Failed(KeyTooLong) => Err(KeyTooLong)
			Failed(Missing) => Err(Missing)
			Failed(FileGone) => Err(FileGone)
			Failed(NoDisk(name)) => Err(NoDisk(name))
			Failed(NotPermitted) => Err(NotPermitted)
			Failed(TooManyHandles) => Err(TooManyHandles)
			Failed(Unavailable) => Err(Unavailable)
			Failed(Refused) => Err(Refused)
			_ => bad_answer("wrong outcome for a remembered file")
		},
	)

	## For the platform's `Files.forget`.
	forget : Str -> Effect.Ask({}, ForgetError)
	forget = |key| Effect.ask(
		stored_request(207, ServiceWire.put_str([], key), []),
		|outcome| match remembered_outcome(outcome) {
			Done => Ok({})
			Failed(NotGranted) => Err(NotGranted)
			Failed(KeyTooLong) => Err(KeyTooLong)
			Failed(Unavailable) => Err(Unavailable)
			Failed(Refused) => Err(Refused)
			_ => bad_answer("wrong outcome for a file to forget")
		},
	)

	## The ending of a file's name, as `Files.FileExtension` describes it.
	FileExtension :: { text : Str }.{
		from_str : Str -> Try(FileExtension, [InvalidExtension])
		from_str = |text| {
			bytes = text.to_utf8()
			if bytes.is_empty() or bytes.len() > 31 or !(bytes.all(extension_byte)) {
				Err(InvalidExtension)
			} else {
				Ok({ text: text })
			}
		}

		## Checks an ending written in the app's code as the app compiles.
		from_quote : Str -> Try(FileExtension, [BadQuotedBytes(Str)])
		from_quote = |text| FileExtension.from_str(text).map_err(|_| BadQuotedBytes("A file extension is 1 to 31 lowercase ASCII letters, digits, - and _, without its dot."))

		to_str : FileExtension -> Str
		to_str = |extension| extension.text

		to_inspect : FileExtension -> Str
		to_inspect = |extension| "FileExtension(${extension.text})"

		is_eq : _
		to_hash : _
	}

	## A kind of file, as `Files.FileFilter` describes it.
	FileFilter := [Extension(FileExtension), Audio, Image, Video].{
		from_quote : Str -> Try(FileFilter, [BadQuotedBytes(Str)])
		from_quote = |text| FileExtension.from_quote(text).map_ok(|extension| Extension(extension))

		is_eq : _
		to_hash : _
	}

	## What the host is told a panel takes: a line for each filter, an ending
	## with its dot.
	filter_words : List(FileFilter) -> Str
	filter_words = |filters|
		Str.join_with(
			filters.map(
				|filter| match filter {
					Extension(extension) => ".${extension.to_str()}"
					Audio => "audio"
					Image => "image"
					Video => "video"
				},
			),
			"\n",
		)

	PickFilesProps := { selection : [SingleFile, MultipleFiles] ?? SingleFile, filters : List(FileFilter) ?? [] }
	SaveFileProps := { suggested_name : Str }
	SaveResult : [Saved(File), Canceled]
	SaveError : [InvalidName, Unreadable, AccessDenied, DiskFull, TooManyHandles, Unavailable, NotGranted, Refused]

	## For the platform's `Files.save_file`.
	save_file : File, SaveFileProps -> Effect.Ask(SaveResult, SaveError)
	save_file = |file, SaveFileProps.({ suggested_name })| {
		request = |payload, handles, local_refusal| {
			kind: 65,
			payload,
			handles,
			policy: { dispose: Cancel, supersede: Cancel, keep_current: Allow, delivery: OneShot, exclusive: 0 },
			local_refusal,
		}
		if is_file_name(suggested_name) {
			Effect.ask(
				request(ServiceWire.put_str(range_payload([], file, 4 + suggested_name.count_utf8_bytes()), suggested_name), [file.blob], None),
				save_outcome,
			)
		} else {
			Effect.ask(request([], [], Refused([])), |_| Err(InvalidName))
		}
	}

	## A place that waits for a file somebody dragged out of the app.
	DropPlace :: { place : EngineHost.HostHandle }.{
		is_eq : DropPlace, DropPlace -> Bool
		is_eq = |a, b| a.place.is_eq(b.place)

		to_inspect : DropPlace -> Str
		to_inspect = |_| "DropPlace"
	}

	FinishDropError : [DropOver, Unreadable, AccessDenied, DiskFull, Unavailable, NotGranted, Refused]

	## For the platform's `Files.finish_drop`.
	finish_drop : DropPlace, Try(File, [NoFile]) -> Effect.Ask({}, FinishDropError)
	finish_drop = |{ place }, made| {
		(payload, handles) = match made {
			Ok(file) => (range_payload([1], file, 0), [place, file.blob])
			Err(NoFile) => ([0], [place])
		}
		Effect.ask(
			{
				kind: 202,
				payload,
				handles,
				policy: { dispose: Cancel, supersede: Cancel, keep_current: Allow, delivery: OneShot, exclusive: 0 },
				local_refusal: None,
			},
			drop_outcome,
		)
	}

	## The name of a dragged file, as a file can have it. It can come from what a
	## person typed, so a character that no name can have becomes a hyphen.
	drag_name : Str -> Str
	drag_name = |name| {
		clean = Str.from_utf8(name.to_utf8().map(|b| if (b == '/' or b == ':' or b == 0) '-' else b)) ?? ""
		if (is_file_name(clean)) clean else "Untitled"
	}

	## Decode a `drag-out` handles event payload into its drop place and lift number.
	decode_drag_out : List(U8), List(EngineHost.HostHandle) -> Try({ place : DropPlace, lift : U64 }, Str)
	decode_drag_out = |bytes, handles| match (handles, get_u64({ bytes, offset: 0 })) {
		([place], Ok({ value, rest })) if rest.offset == bytes.len() and HandleWire.kind(place) == drop_kind => Ok({ place: { place }, lift: value })
		_ => Err("a dragged file needs one place and the number of its drag")
	}

	## Hear that a receiver took the drag and waits for its file. `lift` is the
	## number of the gesture with which a list's drag began.
	on_drag_out : Upstream.HandlerOf(ctx, { place : DropPlace, lift : U64 }) -> Upstream.Attr(ctx)
	on_drag_out = |handler| EngineHost.on_handles(
		{
			event: "drag-out",
			kind: FileInternal.event_kind,
			policy: { prevent: False, stop: False },
			decode: FileInternal.decode_drag_out,
		},
		handler,
	)

	QuickLookError : [NotGranted, FileGone, Unavailable, Refused]

	## For the platform's `Files.quick_look`.
	quick_look : File -> Effect.Ask([Closed], QuickLookError)
	quick_look = |file| Effect.ask(
		{
			kind: 203,
			payload: [],
			handles: [file.blob],
			policy: { dispose: Cancel, supersede: Cancel, keep_current: Allow, delivery: OneShot, exclusive: 0 },
			local_refusal: None,
		},
		quick_look_outcome,
	)

	## The stored file the host put behind a job's fresh handle.
	stored_in_job : JobEffects, Box(U64), { name : Str, mime : Str, size : U64 } -> File
	stored_in_job = |effects, handle, { name, mime, size }|
		File.{ blob: EngineHost.handle_from_box(handle), name, mime, size, start: 0, len: size, reach: InJob(Box.box(effects)) }

	## Caps the bytes a read accepts, independent of the host ceiling.
	ReadProps := { max_bytes : U64 ?? 8388608 }

	## Wire decoding error for file snapshots, handle events, and worker answers.
	WireError : [
		TruncatedRecord,
		InvalidUtf8,
		TrailingBytes,
		WrongHandleKind,
		HandleCountMismatch,
		WorkerHandleCountMismatch,
	]

	## Format a [WireError] for a contract diagnostic or engine callback boundary.
	format_wire_error : WireError -> Str
	format_wire_error = |err| match err {
		TruncatedRecord => "truncated file record"
		InvalidUtf8 => "a file record contains invalid UTF-8"
		TrailingBytes => "trailing bytes in a file record"
		WrongHandleKind => "a file snapshot needs a file handle"
		HandleCountMismatch => "file event's count does not match its handles"
		WorkerHandleCountMismatch => "worker answer's handle count does not match its handles"
	}

	## The hosted operations a worker's files and builders carry by value.
	JobEffects : HandleWire.JobEffects

	## The handle kind of a file or builder (token bits 16-23).
	kind : U8
	kind = 1

	## Take a file handle staged by the host with checked metadata.
	blob_snapshot : EngineHost.HostHandle, { name : Str, mime : Str, size : U64 } -> File
	blob_snapshot = |blob, { name, mime, size }|
		File.{ blob, name, mime, size, start: 0, len: size, reach: OnHost }

	## A file behind `handle` with no metadata yet; its decoder supplies it.
	held_file : EngineHost.HostHandle -> File
	held_file = |handle| { blob: handle, name: "", mime: "", size: 0, start: 0, len: 0, reach: OnHost }

	## Fill a receiving file handle with metadata decoded from a payload.
	placed_file : File, { name : Str, mime : Str, size : U64, start : U64, len : U64 } -> Try(File, [Malformed])
	placed_file = |source, { name, mime, size, start, len }|
		if HandleWire.kind(source.blob) != FileInternal.kind or start > size or len > size - start {
			Err(Malformed)
		} else {
			Ok({ ..source, name, mime, size, start, len })
		}

	## The file facts carried alongside a handle.
	file_parts : File -> { name : Str, mime : Str, size : U64, start : U64, len : U64 }
	file_parts = |file| { name: file.name, mime: file.mime, size: file.size, start: file.start, len: file.len }

	## Resolve the handle and its range for a host service request.
	file_ref : File -> { token : U64, start : U64, len : U64 }
	file_ref = |file| { token: file.blob.token(), start: file.start, len: file.len }

	## The handle and byte range a host service receives for a file.
	file_range : File -> { handle : EngineHost.HostHandle, start : U64, len : U64 }
	file_range = |file| { handle: file.blob, start: file.start, len: file.len }

	## Decode a worker answer: `count:u32`, one record per handle in order,
	## then the task's output bytes. The host writes a file's snapshot
	## (`size:u64 name:str mime:str`) for a file, and no record for a handle
	## of any other kind, which has moved to the page. The output itself
	## carries every fact the page's file uses, so a snapshot is checked and
	## skipped; the handles come back in order for the output's parser.
	decode_worker_answer : List(U8), List(EngineHost.HostHandle) -> Try({ output : List(U8), handles : List(EngineHost.HostHandle) }, WireError)
	decode_worker_answer = |bytes, handles| {
		count = get_u32({ bytes, offset: 0 }) ? |_| TruncatedRecord
		if count.value.to_u64() != handles.len() or handles.len() > 64 {
			return Err(WorkerHandleCountMismatch)
		}
		var $rest = count.rest
		for handle in handles {
			if HandleWire.kind(handle) == FileInternal.kind {
				$rest = decode_snapshot($rest, handle)?.rest
			}
		}
		Ok({ output: bytes.drop_first($rest.offset), handles })
	}

	## Read a file's snapshot (`size:u64 name:str mime:str`) at `offset`, and give the
	## offset behind it.
	read_snapshot : List(U8), U64, EngineHost.HostHandle -> Try({ file : File, end : U64 }, WireError)
	read_snapshot = |bytes, offset, handle| {
		{ file, rest } = decode_snapshot({ bytes, offset }, handle)?
		Ok({ file, end: rest.offset })
	}

	## Listener payload kind for files delivered by a native picker or drop event.
	event_kind : U8
	event_kind = 2
}

Reach : HandleWire.Reach

ask_file : FileInternal.File, { kind : U16, payload : List(U8), read : EngineHost.ServiceOutcome -> Try(value, FileInternal.FileError) } -> Effect.Ask(value, FileInternal.FileError)
ask_file = |file, { kind, payload, read }| Effect.ask(
	{
		kind,
		payload,
		handles: [file.blob],
		policy: { dispose: Cancel, supersede: Cancel, keep_current: Allow, delivery: OneShot, exclusive: 0 },
		local_refusal: None,
	},
	read,
)

Cursor : { bytes : List(U8), offset : U64 }

## A payload that begins with `lead` and the file's range. It has room for
## the `more` bytes that the caller appends, so it is allocated once.
# TODO(concat-reserve)
range_payload : List(U8), FileInternal.File, U64 -> List(U8)
range_payload = |lead, file, more| ServiceWire.put_u64(ServiceWire.put_u64(lead.reserve(16 + more), file.start), file.len)

take : Cursor, U64 -> Try({ part : List(U8), rest : Cursor }, [TruncatedRecord])
take = |cursor, count| {
	if cursor.offset > cursor.bytes.len() or count > cursor.bytes.len() - cursor.offset {
		return Err(TruncatedRecord)
	}
	Ok({
		part: cursor.bytes.sublist({ start: cursor.offset, len: count }),
		rest: { ..cursor, offset: cursor.offset + count },
	})
}

get_u32 : Cursor -> Try({ value : U32, rest : Cursor }, [TruncatedRecord])
get_u32 = |cursor| match cursor.bytes.drop_first(cursor.offset) {
	[a, b, c, d, ..] => {
		value = a.to_u32() + b.to_u32().shl_wrap(8) + c.to_u32().shl_wrap(16) + d.to_u32().shl_wrap(24)
		Ok({ value, rest: { ..cursor, offset: cursor.offset + 4 } })
	}
	_ => Err(TruncatedRecord)
}

get_u64 : Cursor -> Try({ value : U64, rest : Cursor }, [TruncatedRecord])
get_u64 = |cursor| {
	low = get_u32(cursor)?
	high = get_u32(low.rest)?
	Ok({ value: low.value.to_u64() + high.value.to_u64().shl_wrap(32), rest: high.rest })
}

get_text : Cursor -> Try({ value : Str, rest : Cursor }, [TruncatedRecord, InvalidUtf8])
get_text = |cursor| {
	length = get_u32(cursor) ? |_| TruncatedRecord
	piece = take(length.rest, length.value.to_u64()) ? |_| TruncatedRecord
	value = Str.from_utf8(piece.part) ? |_| InvalidUtf8
	Ok({ value, rest: piece.rest })
}

decode_snapshot : Cursor, EngineHost.HostHandle -> Try({ file : FileInternal.File, rest : Cursor }, FileInternal.WireError)
decode_snapshot = |cursor, blob| {
	if HandleWire.kind(blob) != FileInternal.kind {
		return Err(WrongHandleKind)
	}
	size = get_u64(cursor) ? |_| TruncatedRecord
	name = get_text(size.rest) ? |err| match err {
		TruncatedRecord => TruncatedRecord
		InvalidUtf8 => InvalidUtf8
	}
	mime = get_text(name.rest) ? |err| match err {
		TruncatedRecord => TruncatedRecord
		InvalidUtf8 => InvalidUtf8
	}
	Ok({
		file: FileInternal.blob_snapshot(blob, { name: name.value, mime: mime.value, size: size.value }),
		rest: mime.rest,
	})
}

bad_answer : Str -> value
bad_answer = |reason| crash "contract: file service result: ${reason}"

file_answer : U16, (List(U8) -> Try(value, FileInternal.FileError)) -> (EngineHost.ServiceOutcome -> Try(value, FileInternal.FileError))
file_answer = |expected, decode| |outcome| match outcome {
	Refused => Err(Refused)
	Answered({ tag: 13, payload: [1], handles: [] }) => Err(Unreadable)
	Answered({ tag: 13, payload: [2], handles: [] }) => Err(TooLarge)
	Answered({ tag: 13, payload: [3], handles: [] }) => Err(Unavailable)
	Answered({ tag: 13, payload: [4], handles: [] }) => Err(Refused)
	Answered({ tag, payload, handles: [] }) if tag == expected => decode(payload)
	_ => bad_answer("wrong outcome for a file read")
}

## A list of digests, whether or not it is the last.
digests_answer : U64 -> (EngineHost.ServiceOutcome -> Try(List(FileInternal.Digested), [Refused]))
digests_answer = |asked| |outcome| match outcome {
	Refused => Err(Refused)
	Answered({ tag: 18, payload, handles: [] }) | Update({ tag: 18, payload, handles: [] }) => Ok(decode_digests(payload, asked))
	_ => bad_answer("wrong outcome for digests")
}

## For each file its place in the list, then 0 and 32 bytes, or a reason. A digest
## is a part of the answer and has no copy of its own.
decode_digests : List(U8), U64 -> List(FileInternal.Digested)
decode_digests = |bytes, asked| {
	var $results = List.with_capacity(bytes.len() // 37)
	var $at = 0.U64
	while $at < bytes.len() {
		{ value, rest } = get_u32({ bytes, offset: $at }) ?? bad_answer("a digest needs its place")
		index = value.to_u64()
		if index >= asked {
			return bad_answer("a digest is of file ${index.to_str()} of ${asked.to_str()}")
		}
		start = rest.offset + 1
		digest = match bytes.get(rest.offset) {
			Ok(0) if start + 32 <= bytes.len() => Ok(bytes.sublist({ start, len: 32 }))
			Ok(1) => Err(Unreadable)
			Ok(2) => Err(TooLarge)
			_ => bad_answer("a digest needs 32 bytes or a known reason")
		}
		$results = $results.append({ index, digest })
		$at = if (digest.is_ok()) start + 32 else start
	}
	$results
}

expect {
	digest = List.repeat(7.U8, 32)
	answer = [2, 0, 0, 0, 1, 0, 0, 0, 0, 0].concat(digest).concat([1, 0, 0, 0, 2])
	results = [{ index: 2, digest: Err(Unreadable) }, { index: 0, digest: Ok(digest) }, { index: 1, digest: Err(TooLarge) }]
	read = digests_answer(3)
	read(Update({ tag: 18, payload: answer, handles: [] })) == Ok(results)
		and read(Answered({ tag: 18, payload: [], handles: [] })) == Ok([])
		and read(Refused) == Err(Refused)
}

stored_request = |kind, payload, handles| {
	kind,
	payload,
	handles,
	policy: { dispose: Cancel, supersede: Cancel, keep_current: Allow, delivery: OneShot, exclusive: 0 },
	local_refusal: None,
}

## Every answer of the stored-file services (kinds 61 to 63), and for an asset (204).
StoredOutcome : [Done, Found(FileInternal.File), Failed([KeyTooLong, DiskFull, Unreadable, Unavailable, Missing, TooManyHandles, Refused])]

stored_outcome : EngineHost.ServiceOutcome -> StoredOutcome
stored_outcome = |outcome| match outcome {
	Refused => Failed(Refused)
	Answered({ tag: 40, payload: [], handles: [] }) => Done
	Answered({ tag: 41, payload, handles: [handle] }) => match decode_snapshot({ bytes: payload, offset: 0 }, handle) {
		Ok({ file, rest }) if rest.offset == payload.len() => Found(file)
		_ => bad_answer("a stored file needs one whole record")
	}
	Answered({ tag: 13, payload: [code], handles: [] }) => match code {
		1 => Failed(Unreadable)
		3 => Failed(Unavailable)
		5 => Failed(DiskFull)
		6 => Failed(Missing)
		7 => Failed(TooManyHandles)
		8 => Failed(KeyTooLong)
		_ => bad_answer("unknown reason for a stored file")
	}
	_ => bad_answer("wrong outcome for a stored file")
}

## Every answer about a remembered file (kinds 205 to 207). What it has in common with a stored
## file has the same bytes.
RememberedOutcome : [Done, Found(FileInternal.File), Failed([NotGranted, KeyTooLong, DiskFull, Unreadable, Unavailable, Missing, TooManyHandles, Refused, FileGone, NotSaved, NotPermitted, NoDisk(Str)])]

remembered_outcome : EngineHost.ServiceOutcome -> RememberedOutcome
remembered_outcome = |outcome| match outcome {
	Answered({ tag: 253, payload: [], handles: [] }) => Failed(NotGranted)
	Answered({ tag: 13, payload: [9], handles: [] }) => Failed(FileGone)
	Answered({ tag: 13, payload: [10], handles: [] }) => Failed(NotSaved)
	Answered({ tag: 13, payload: [11], handles: [] }) => Failed(NotPermitted)
	Answered({ tag: 13, payload: [12, .. as name], handles: [] }) => match ServiceWire.get_str(name, 0) {
		Ok((disk, end)) if end == name.len() => Failed(NoDisk(disk))
		_ => bad_answer("a missing disk needs its name")
	}
	_ => match stored_outcome(outcome) {
		Done => Done
		Found(file) => Found(file)
		Failed(KeyTooLong) => Failed(KeyTooLong)
		Failed(DiskFull) => Failed(DiskFull)
		Failed(Unreadable) => Failed(Unreadable)
		Failed(Unavailable) => Failed(Unavailable)
		Failed(Missing) => Failed(Missing)
		Failed(TooManyHandles) => Failed(TooManyHandles)
		Failed(Refused) => Failed(Refused)
	}
}

## Whether a name can be a file's: one part of a path, in at most 255 bytes.
is_file_name : Str -> Bool
is_file_name = |name| {
	bytes = name.to_utf8()
	!bytes.is_empty() and name != "." and name != ".." and bytes.len() <= 255 and !bytes.any(|b| b == '/' or b == ':' or b == 0)
}

save_outcome : EngineHost.ServiceOutcome -> Try(FileInternal.SaveResult, FileInternal.SaveError)
save_outcome = |outcome| match outcome {
	Refused => Err(Refused)
	Answered({ tag: 42, payload: [], handles: [] }) => Ok(Canceled)
	Answered({ tag: 41, payload, handles: [handle] }) => match decode_snapshot({ bytes: payload, offset: 0 }, handle) {
		Ok({ file, rest }) if rest.offset == payload.len() => Ok(Saved(file))
		_ => bad_answer("a saved file needs one whole record")
	}
	Answered({ tag: 13, payload: [code], handles: [] }) => match code {
		1 => Err(Unreadable)
		3 => Err(Unavailable)
		5 => Err(DiskFull)
		7 => Err(TooManyHandles)
		9 => Err(AccessDenied)
		_ => bad_answer("unknown reason for a save")
	}
	Answered({ tag: 253, payload: [], handles: [] }) => Err(NotGranted)
	_ => bad_answer("wrong outcome for a save")
}

## The handle kind of a `DropPlace`.
drop_kind : U8
drop_kind = 91

drop_outcome : EngineHost.ServiceOutcome -> Try({}, FileInternal.FinishDropError)
drop_outcome = |outcome| match outcome {
	Refused => Err(Refused)
	Answered({ tag: 29, payload: [], handles: [] }) => Ok({})
	Answered({ tag: 30, payload: [], handles: [] }) => Err(DropOver)
	Answered({ tag: 13, payload: [code], handles: [] }) => match code {
		1 => Err(Unreadable)
		3 | 7 => Err(Unavailable)
		5 => Err(DiskFull)
		9 => Err(AccessDenied)
		_ => bad_answer("unknown reason for a dragged file")
	}
	Answered({ tag: 253, payload: [], handles: [] }) => Err(NotGranted)
	_ => bad_answer("wrong outcome for a dragged file")
}

expect FileInternal.drag_name("Ada/Bob: 1.vcf") == "Ada-Bob- 1.vcf"
expect FileInternal.drag_name("..") == "Untitled"

quick_look_outcome : EngineHost.ServiceOutcome -> Try([Closed], FileInternal.QuickLookError)
quick_look_outcome = |outcome| match outcome {
	Refused => Err(Refused)
	Answered({ tag: 32, payload: [], handles: [] }) => Ok(Closed)
	Answered({ tag: 33, payload: [1], handles: [] }) => Err(FileGone)
	Answered({ tag: 33, payload: [2], handles: [] }) => Err(Unavailable)
	Answered({ tag: 253, payload: [], handles: [] }) => Err(NotGranted)
	_ => bad_answer("wrong outcome for a preview")
}

expect {
	failed = |code| quick_look_outcome(Answered({ tag: 33, payload: [code], handles: [] }))
	quick_look_outcome(Answered({ tag: 32, payload: [], handles: [] })) == Ok(Closed)
		and [failed(1), failed(2)] == [Err(FileGone), Err(Unavailable)]
		and quick_look_outcome(Answered({ tag: 253, payload: [], handles: [] })) == Err(NotGranted)
		and quick_look_outcome(Refused) == Err(Refused)
}

## What each answer to a save means.
expect {
	handle = EngineHost.handle_from_box(Box.box(16842752.U64))
	saved = save_outcome(Answered({ tag: 41, payload: ServiceWire.put_str(ServiceWire.put_str(ServiceWire.put_u64([], 3), "a.txt"), "text/plain"), handles: [handle] }))
	failed = |code| match save_outcome(Answered({ tag: 13, payload: [code], handles: [] })) {
		Err(why) => why
		Ok(_) => InvalidName
	}
	(
		match saved {
			Ok(Saved(file)) => file.name == "a.txt" and file.size == 3 and file.len == 3 and file.mime == "text/plain"
			_ => Bool.False
		}
	)
		and (
			match save_outcome(Answered({ tag: 42, payload: [], handles: [] })) {
				Ok(Canceled) => Bool.True
				_ => Bool.False
			}
		)
		and [1, 3, 5, 7, 9].map(failed) == [Unreadable, Unavailable, DiskFull, TooManyHandles, AccessDenied]
}

extension_byte : U8 -> Bool
extension_byte = |byte| (byte >= 'a' and byte <= 'z') or (byte >= '0' and byte <= '9') or byte == '-' or byte == '_'

## Which endings a filter can have.
expect {
	taken = ["csv", "7z", "a", "json-ld", "my_ext", Str.repeat("a", 31)]
	refused = ["", ".csv", "CSV", "tar.gz", "a b", "a/b", "*", "a\n", "é", Str.repeat("a", 32)]
	taken.all(|text| FileInternal.FileExtension.from_str(text).is_ok()) and refused.all(|text| FileInternal.FileExtension.from_str(text).is_err())
}

## A quoted ending and the kinds go in one list, and each is a line for the host.
expect FileInternal.filter_words(["csv", Audio, Image, Video]) == ".csv\naudio\nimage\nvideo" and FileInternal.filter_words([]) == ""

## Which names a save sends to the host.
expect {
	names = ["a", "a.txt", ".hidden", Str.repeat("a", 255), "é", "", ".", "..", Str.repeat("a", 256), "a/b", "a:b", "a\u(0)b"]
	names.map(is_file_name) == [True, True, True, True, True, False, False, False, False, False, False, False]
}

chunk_bytes : U64
chunk_bytes = 65_536

read_within! : FileInternal.File, U64, U64 => Try(List(U8), [Unreadable])
read_within! = |file, start, len| match file.reach {
	InJob(boxed) => {
		effects = Box.unbox(boxed)
		if ((effects.read!)(file.blob.token(), file.start + start, len) == 0) read_bytes!(effects) else Err(Unreadable)
	}
	OnHost => crash "contract: File.read! on \"${file.name}\" outside a worker job"
}

digest! : FileInternal.File, Str, { before : U64, total : U64, reports : U8 } => Try(List(U8), [Unreadable])
digest! = |file, name, { before, total, reports }| match file.reach {
	InJob(boxed) => {
		effects = Box.unbox(boxed)
		match (effects.digest!)(file.blob.token(), file.start, file.len, before, total, reports) {
			0 => read_bytes!(effects)
			144 => crash "contract: File.sha256_with_progress! ran in a streaming task or a preparation, which can't say how far it has come; use File.sha256!"
			_ => Err(Unreadable)
		}
	}
	OnHost => crash "contract: File.${name} on \"${file.name}\" outside a worker job"
}

## What the job asked for last, once it has come.
read_bytes! : FileInternal.JobEffects => Try(List(U8), [Unreadable])
read_bytes! = |effects| {
	status = (effects.wait_read!)()
	bytes = (effects.read_bytes!)()
	if (status == 0) Ok(bytes) else Err(Unreadable)
}

builder_refused : FileInternal.Builder, Str, U8 -> a
builder_refused = |builder, operation, status| match status {
	2 => crash "contract: Builder.${operation} on \"${builder.name}\" used a finished builder or invalid file"
	3 => crash "contract: Builder.${operation} on \"${builder.name}\" used a builder from an earlier worker call"
	_ => crash "internal: Builder.${operation} received unexpected host status ${status.to_str()}"
}

## A file's spans cover it in order, the last one shorter; a range's spans are
## relative to the range; a zero chunk and an out-of-bounds range are refused.
expect {
	file = |len| match FileInternal.placed_file(FileInternal.held_file(EngineHost.handle_from_box(Box.box(16842752.U64))), { name: "log", mime: "", size: 10, start: 0, len }) {
		Ok(placed) => placed
		Err(Malformed) => crash "spans expect: the file lies within its size"
	}
	actual =
		\\ten by four: ${Str.inspect(file(10).spans(4))}
		\\ten by ten: ${Str.inspect(file(10).spans(10))}
		\\ten by twenty: ${Str.inspect(file(10).spans(20))}
		\\empty: ${Str.inspect(file(0).spans(4))}
		\\range: ${Str.inspect(file(10).slice({ start: 3, len: 5 }).map_ok(|range| range.spans(2)))}
		\\zero: ${Str.inspect(file(10).spans(0))}
		\\outside: ${Str.inspect(file(10).slice({ start: 8, len: 3 }).map_ok(|range| range.size()))}
	expected =
		\\ten by four: Ok([{ len: 4, start: 0 }, { len: 4, start: 4 }, { len: 2, start: 8 }])
		\\ten by ten: Ok([{ len: 10, start: 0 }])
		\\ten by twenty: Ok([{ len: 10, start: 0 }])
		\\empty: Ok([{ len: 0, start: 0 }])
		\\range: Ok(Ok([{ len: 2, start: 0 }, { len: 2, start: 2 }, { len: 1, start: 4 }]))
		\\zero: Err(ZeroChunk)
		\\outside: Err(OutsideFile)
	actual == expected
}

## A file in a job carries the job's effects, and nothing else about it changes.
expect {
	effects : FileInternal.JobEffects
	effects = {
		read!: |_, _, _| 0,
		wait_read!: || 0,
		read_bytes!: || [],
		digest!: |_, _, _, _, _, _| 0,
		size!: |_| 0,
		mint!: || Box.box(0),
		open!: |_, _, _| 0,
		append!: |_, _| 0,
		append_file!: |_, _, _, _| 0,
		finish!: |_| 0,
	}
	parts = { name: "a.txt", mime: "text/plain", size: 9, start: 2, len: 5 }
	handle = EngineHost.handle_from_box(Box.box(16842755.U64))
	in_job = FileInternal.placed_file({ ..FileInternal.held_file(handle), reach: InJob(Box.box(effects)) }, parts) ?? crash "in range"
	on_host = FileInternal.placed_file(FileInternal.held_file(handle), parts) ?? crash "in range"
	actual = { equal: in_job == on_host, inspected: Str.inspect(in_job) == Str.inspect(on_host), wire: FileInternal.file_ref(in_job) == FileInternal.file_ref(on_host), parts: FileInternal.file_parts(in_job) == parts }
	actual == { equal: Bool.True, inspected: Bool.True, wire: Bool.True, parts: Bool.True }
}

## File task failures decode to their own result, a host refusal included.
expect {
	read = file_answer(18, |bytes| Ok(bytes))
	[1, 2, 3, 4].map(|code| read(Answered({ tag: 13, payload: [code], handles: [] })))
		== [Err(Unreadable), Err(TooLarge), Err(Unavailable), Err(Refused)]
		and read(Refused) == Err(Refused)
		and read(Answered({ tag: 18, payload: [7], handles: [] })) == Ok([7])
}

## Each answer of the stored-file services has one meaning, and a file needs
## its whole record.
expect {
	handle = EngineHost.handle_from_box(Box.box(16842752.U64))
	record = ServiceWire.put_str(ServiceWire.put_str(ServiceWire.put_u64([], 3), "a.txt"), "text/plain")
	found = match stored_outcome(Answered({ tag: 41, payload: record, handles: [handle] })) {
		Found(file) => file.name() == "a.txt" and file.mime() == "text/plain" and file.size() == 3
		_ => False
	}
	codes = [1, 3, 5, 6, 7, 8].map(|code| stored_outcome(Answered({ tag: 13, payload: [code], handles: [] })))
	shown = codes.map(
		|outcome| match outcome {
			Failed(reason) => Str.inspect(reason)
			_ => "not a failure"
		},
	)
	done = match stored_outcome(Answered({ tag: 40, payload: [], handles: [] })) {
		Done => True
		_ => False
	}
	found and done and shown == ["Unreadable", "Unavailable", "DiskFull", "Missing", "TooManyHandles", "KeyTooLong"]
}

## A remembered file has the answers of a stored one and its own, and a missing disk has a name.
expect {
	answers = [[8], [9], [10], [11], ServiceWire.put_str([12], "Songs")]
	shown = answers.map(
		|payload| match remembered_outcome(Answered({ tag: 13, payload, handles: [] })) {
			Failed(reason) => Str.inspect(reason)
			_ => "not a failure"
		},
	)
	denied = match remembered_outcome(Answered({ tag: 253, payload: [], handles: [] })) {
		Failed(NotGranted) => True
		_ => False
	}
	denied and shown == ["KeyTooLong", "FileGone", "NotSaved", "NotPermitted", "NoDisk(\"Songs\")"]
}
