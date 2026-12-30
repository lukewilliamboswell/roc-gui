import engine.EngineHost
import engine.WireCodec
import FileInternal
import HandleWire
import ServiceWire
import WorkerRuntime

## The worker codec for macOS. The generic CBOR codec knows only
## handles and the scope the receiving instance supplies; `HandleWire`
## says what that scope is, for a handle of any kind.
FileWire := [].{

	## The receiving context the worker codec uses to interpret an
	## attached handle, of any kind.
	Scope : HandleWire.Scope

	## The codec constraints for encoding and decoding a value with handle attachments.
	a.Sendable :
		where [
			a.encoder_for : WireCodec.Format -> (a, WireCodec.Enc(HandleWire.Scope) -> Try(WireCodec.Enc(HandleWire.Scope), [])),
			a.parser_for : WireCodec.Format -> (WireCodec.State(HandleWire.Scope) -> Try({ value : a, rest : WireCodec.State(HandleWire.Scope) }, WireCodec.Error)),
		]

	## Encode a value for a worker message: its bytes, and the handles it
	## holds in the order the bytes refer to them, each with its kind's
	## request record. `ForLookup` is for an input that the host looks up by
	## its bytes, so that equal inputs have equal bytes.
	encode_with_handles : Str, a, WireCodec.KeyOrder -> Try({ bytes : List(U8), handles : List(HandleWire.Held) }, [TooDeep, NanKeys])
		where [a.Sendable]
	encode_with_handles = |name, value, order| WireCodec.encode_with_handles(name, value, order, HandleWire.no_scope).map_ok(|{ bytes, handles }| { bytes, handles: handles.map(HandleWire.held) })

	## Decode a worker message's value with the handles the receiving
	## instance holds for it (`HandleWire.in_job`, `HandleWire.on_page`).
	decode_with_held : List(U8), List(HandleWire.Attachment) -> Try(a, WireCodec.Error)
		where [a.Sendable]
	decode_with_held = |bytes, handles| WireCodec.decode_with_handles(bytes, handles, HandleWire.no_scope)
}

## A payload and the handles beside it, for a value within the bound.
held : a -> { bytes : List(U8), handles : List(HandleWire.Held) } where [a.FileWire.Sendable]
held = |value| match FileWire.encode_with_handles("wire unit", value, AsGiven) {
	Ok(encoded) => encoded
	Err(TooDeep) => crash "internal: a platform test's value is nested past the bound"
	Err(NanKeys) => crash "internal: a platform test's value holds two NaN keys in one dictionary"
}

## The handles of a message as the page receives them back.
returned : List(HandleWire.Held) -> List(HandleWire.Attachment)
returned = |handles| HandleWire.on_page(handles.map(|h| h.handle))

## A chain of tags with two payloads, each holding a file.
Paired := [Pair(Paired, FileInternal.File), Unpaired].{
	parser_for : _
	encoder_for : _
	is_eq : _
}

## A chain of one-payload tags holding a file at its end.
Filed := [In(Filed), Doc(FileInternal.File)].{
	parser_for : _
	encoder_for : _
	is_eq : _
}

## `levels` nested `Pair`s, each holding `file`.
paired : U64, FileInternal.File -> Paired
paired = |levels, file| {
	var $value = Paired.Unpaired
	for _ in (0.U64).until(levels) {
		$value = Paired.Pair($value, file)
	}
	$value
}

## A file inside `levels` nested `In`s and its own `Doc`.
filed : U64, FileInternal.File -> Filed
filed = |levels, file| {
	var $value = Filed.Doc(file)
	for _ in (0.U64).until(levels) {
		$value = Filed.In($value)
	}
	$value
}

## Files travel beside the payload as handles: decoding with the handle list
## gives each file the handle at its place with the name, type and range the
## payload carries, and a payload naming a file that is not there, or a
## range outside its file, is refused.
expect {
	a = file_at(1, { name: "a.bin", mime: "", size: 10, start: 4, len: 3 })
	b = file_at(2, { name: "b.txt", mime: "text/plain", size: 0, start: 0, len: 0 })
	sent = held({ note: "x", docs: [a, b] })
	back : Try({ note : Str, docs : List(FileInternal.File) }, WireCodec.Error)
	back = FileWire.decode_with_held(sent.bytes, returned(sent.handles))
	missing : Try({ note : Str, docs : List(FileInternal.File) }, WireCodec.Error)
	missing = FileWire.decode_with_held(sent.bytes, returned(sent.handles.take_first(1)))
	outside = FileInternal.placed_file(FileInternal.held_file(token_handle(0x1010003)), { name: "c", mime: "", size: 4, start: 2, len: 3 })
	records = sent.handles.map(|h| h.record)
	back == Ok({ note: "x", docs: [a, b] }) and missing.is_err() and outside.is_err() and records == [ServiceWire.put_u64(ServiceWire.put_u64([], 4), 3), ServiceWire.put_u64(ServiceWire.put_u64([], 0), 0)]
}

## Each file a payload holds is one entry of the list beside its bytes, in
## a record with an absent optional field too: the encoder that came before
## CBOR listed such a record's files twice, so 9 of them made 18 entries and
## an answer of 9 to 16 was refused at the 16-file bound of the time. Now
## 9 and 64 files make 9 and 64 entries, an answer of 64 is within the
## bound (65 is past it, which the worker layer answers as
## `TooManyFiles`), and two occurrences of one file are still two entries.
expect {
	file = |token| file_at(token, { name: "f${token.to_str()}", mime: "", size: 8, start: 0, len: 8 })
	docs = |count| {
		var $docs = []
		for token in (1.U64).until(count + 1) {
			$docs = $docs.append({ doc: file(token), note: Err(Missing) })
		}
		$docs
	}
	listed = |count| {
		value : List({ doc : FileInternal.File, note : Try(Str, [Missing]) })
		value = docs(count)
		sent = held(value)
		back : Try(List({ doc : FileInternal.File, note : Try(Str, [Missing]) }), WireCodec.Error)
		back = FileWire.decode_with_held(sent.bytes, returned(sent.handles))
		if (back == Ok(value)) sent.handles else []
	}
	twice = held([file(1), file(1)])
	answered = WorkerRuntime.task_answer("wire unit", [], listed(64))
	listed(9).len() == 9 and listed(64).len() == 64 and listed(65).len() == 65 and twice.handles.len() == 2 and answered.len() == 4 + 8 * 64
}

## An attached resource counts as one level of its own. It fits inside
## 127 counted levels, and a leaf inside 128 is refused.
expect {
	file = file_at(1, { name: "a.bin", mime: "", size: 2, start: 0, len: 2 })
	filed_at = held(filed(126, file))
	filed_back : Try(Filed, WireCodec.Error)
	filed_back = FileWire.decode_with_held(filed_at.bytes, returned(filed_at.handles))
	paired_at = held(paired(127, file))
	paired_back : Try(Paired, WireCodec.Error)
	paired_back = FileWire.decode_with_held(paired_at.bytes, returned(paired_at.handles))
	actual =
		\\filed: ${Str.inspect([filed_back == Ok(filed(126, file)), filed_at.handles.len() == 1, FileWire.encode_with_handles("wire unit", filed(127, file), AsGiven) == Err(TooDeep)])}
		\\paired: ${Str.inspect([paired_back == Ok(paired(127, file)), paired_at.handles.len() == 127, FileWire.encode_with_handles("wire unit", paired(128, file), AsGiven) == Err(TooDeep)])}
	expected =
		\\filed: [True, True, True]
		\\paired: [True, True, True]
	actual == expected
}

## A file of the given token's handle on the page, with checked parts.
file_at : U64, { name : Str, mime : Str, size : U64, start : U64, len : U64 } -> FileInternal.File
file_at = |token, parts| match FileInternal.placed_file(FileInternal.held_file(token_handle(0x1010000 + token)), parts) {
	Ok(f) => f
	Err(_) => crash "a range outside its file"
}

## A handle naming `token`, as the host hands one over.
token_handle : U64 -> EngineHost.HostHandle
token_handle = |token| EngineHost.handle_from_box(Box.box(token))

## A test-only handle kind besides file.
probe_kind : U8
probe_kind = 2

## A handle type of the probe kind, written as a future handle type (a
## connection, a process) is: opaque and `Wire.Sendable`, declaring its kind
## and its codec, with no request record. Nothing else in the platform names
## it, which is what these tests show.
Probe :: { handle : EngineHost.HostHandle }.{

	encoder_for : encoding -> (Probe, state -> Try(state, err))
		where [encoding.encode_handle : encoding, { attachment : HandleWire.Attachment, metadata : List(WireCodec.Field) }, state -> Try(state, err)]
	encoder_for = |encoding| {
		Encoding : encoding
		|probe, encoder_state| Encoding.encode_handle(encoding, { attachment: HandleWire.attach(probe.handle, []), metadata: [] }, encoder_state)
	}

	parser_for : encoding -> (state -> Try({ value : Probe, rest : state }, err))
		where [encoding.parse_handle : encoding, { fields : List(WireCodec.FieldKind), state : state } -> Try({ value : { attachment : HandleWire.Attachment, metadata : List(WireCodec.Field) }, rest : state }, err), encoding.invalid_value : encoding, state -> err]
	parser_for = |encoding| {
		Encoding : encoding
		|parser_state| {
			{ value: { attachment, metadata: _ }, rest } = Encoding.parse_handle(encoding, { fields: [], state: parser_state })?
			{ handle, reach: _ } = HandleWire.take(attachment, probe_kind) ? |_| Encoding.invalid_value(encoding, rest)
			Ok({ value: { handle }, rest })
		}
	}

	is_eq : Probe, Probe -> Bool
	is_eq = |a, b| a.handle.is_eq(b.handle)
}

## A handle of another kind travels beside a file with no request record,
## comes back in an answer with no snapshot, and decodes to the same value;
## a parser handed a handle of the wrong kind refuses the payload.
expect {
	doc = file_at(5, { name: "a.bin", mime: "", size: 10, start: 4, len: 3 })
	probe = Probe.{ handle: token_handle(0x2020001) }
	value = { doc, probe }
	sent = held(value)
	records = sent.handles.map(|h| h.record)
	# The job answers with both; the host writes the file's snapshot and
	# nothing for the probe, which moved to the page.
	answer = WorkerRuntime.task_answer("wire unit", sent.bytes, sent.handles)
	snapshot = ServiceWire.put_str(ServiceWire.put_str(ServiceWire.put_u64(ServiceWire.put_u32([], 2), 10), "a.bin"), "")
	page = FileInternal.decode_worker_answer(snapshot.concat(sent.bytes), sent.handles.map(|h| h.handle))
	back : Try({ doc : FileInternal.File, probe : Probe }, WireCodec.Error)
	back = match page {
		Ok({ output, handles }) => FileWire.decode_with_held(output, HandleWire.on_page(handles))
		Err(_) => crash "the answer decodes"
	}
	swapped : Try({ doc : FileInternal.File, probe : Probe }, WireCodec.Error)
	swapped = FileWire.decode_with_held(sent.bytes, returned(sent.handles.drop_first(1).concat(sent.handles.take_first(1))))
	records == [ServiceWire.put_u64(ServiceWire.put_u64([], 4), 3), []]
		and answer.len() == 4 + 16 + sent.bytes.len()
		and back == Ok(value)
		and swapped.is_err()
}
