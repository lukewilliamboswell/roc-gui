import engine.Engine as Upstream
import engine.EngineHost
import Effect
import FileInternal
import FolderInternal
import HandleWire
import ServiceWire

## What the user gives the app in one pick, drop or paste, and how it gets to a handler.
GivenInternal := [].{

	## What the user gave in one pick, drop or paste. `folders` is for a drop zone or a
	## `Ui.paste_files` with `folders: Take`, and is empty everywhere else. `refused` counts
	## the other things that did not arrive: folders where none are taken, files that
	## cannot be read, pictures that are too large, and what there is no room for: the page may hold 4,096 files and
	## folders together, and gets folders until the app has 192 open. Tell the user when it is not zero.
	Received : { files : List(FileInternal.File), folders : List(FolderInternal.Folder), refused : U64 }

	## A handler for a file picker, drop or paste event.
	FilesHandler(ctx) : Upstream.HandlerOf(ctx, Received)

	## Listen for files chosen in a file picker or dropped on the app.
	on_files : [Change, Drop, Paste], FilesHandler(ctx) -> Upstream.Attr(ctx)
	on_files = |event, handler| {
		name : Upstream.EventType
		name = match event {
			Change => "change"
			Drop => "drop"
			Paste => "paste"
		}
		# EngineHost.on_handles requires a Str error in its decode callback.
		EngineHost.on_handles(
			{
				event: name,
				kind: FileInternal.event_kind,
				policy: { prevent: False, stop: False },
				decode: |bytes, handles| GivenInternal.decode(bytes, handles).map_err(FileInternal.format_wire_error),
			},
			handler,
		)
	}

	PickFilesResult : [PickedFiles(Received), Canceled]
	PickFilesError : [NotGranted, Unavailable, Refused]

	## For the platform's `Files.pick_files`.
	pick_files : FileInternal.PickFilesProps -> Effect.Ask(PickFilesResult, PickFilesError)
	pick_files = |props| EngineHost.service_ask(
		{
			kind: 59,
			payload: pick_payload(props),
			handles: [],
			policy: { dispose: Cancel, supersede: Cancel, keep_current: Allow, delivery: OneShot, exclusive: 0 },
			local_refusal: None,
		},
		pick_outcome,
	)

	## Read `count:u32 refused:u32` and a record for each handle in order, with nothing after
	## them: `size:u64 name:str mime:str` for a file and `name:str` for a folder.
	decode : List(U8), List(EngineHost.HostHandle) -> Try(Received, FileInternal.WireError)
	decode = |bytes, handles| {
		count = ServiceWire.get_u32(bytes, 0) ? |_| TruncatedRecord
		refused = ServiceWire.get_u32(bytes, 4) ? |_| TruncatedRecord
		if count.to_u64() != handles.len() {
			return Err(HandleCountMismatch)
		}
		var $at = 8
		var $files = List.with_capacity(handles.len())
		var $folders = []
		for handle in handles {
			if HandleWire.kind(handle) == FolderInternal.kind {
				(name, end) = ServiceWire.get_str(bytes, $at) ? |err| match err {
					InvalidUtf8 => InvalidUtf8
					_ => TruncatedRecord
				}
				$folders = $folders.append(FolderInternal.held(handle, name))
				$at = end
			} else {
				{ file, end } = FileInternal.read_snapshot(bytes, $at, handle)?
				$files = $files.append(file)
				$at = end
			}
		}
		if ($at == bytes.len()) Ok({ files: $files, folders: $folders, refused: refused.to_u64() }) else Err(TrailingBytes)
	}
}

## `multiple:u8 filters:str`, as a file button's attributes.
pick_payload : FileInternal.PickFilesProps -> List(U8)
pick_payload = |FileInternal.PickFilesProps.({ selection, filters })| {
	several = match selection {
		SingleFile => 0
		MultipleFiles => 1
	}
	ServiceWire.put_str([several], FileInternal.filter_words(filters))
}

expect pick_payload({}) == [0, 0, 0, 0, 0]
expect pick_payload({ selection: MultipleFiles, filters: ["csv", Audio] }) == ServiceWire.put_str([1], ".csv\naudio")

pick_outcome : EngineHost.ServiceOutcome -> Try(GivenInternal.PickFilesResult, GivenInternal.PickFilesError)
pick_outcome = |outcome| match outcome {
	Refused => Err(Refused)
	Answered({ tag: 253, payload: [], handles: [] }) => Err(NotGranted)
	Answered({ tag: 13, payload: [3], handles: [] }) => Err(Unavailable)
	Answered({ tag: 42, payload: [], handles: [] }) => Ok(Canceled)
	Answered({ tag: 75, payload, handles }) => match GivenInternal.decode(payload, handles) {
		Ok(received) => Ok(PickedFiles(received))
		Err(_) => crash "contract: the files of a pick do not fit their record"
	}
	_ => crash "contract: wrong outcome for a pick of files"
}

## What each answer to a pick means. Files that can't be read are only counted.
expect {
	handle = |number| EngineHost.handle_from_box(Box.box(16842752 + number))
	file = |bytes, name| ServiceWire.put_str(ServiceWire.put_str(ServiceWire.put_u64(bytes, 3), name), "")
	head = |count, refused| ServiceWire.put_u32(ServiceWire.put_u32([], count), refused)
	picked = |answer| match pick_outcome(answer) {
		Ok(PickedFiles({ files, refused, .. })) => { names: files.map(|one| one.name()), refused }
		_ => { names: ["none"], refused: 0 }
	}
	picked(Answered({ tag: 75, payload: file(file(head(2, 1), "b.txt"), "a.txt"), handles: [handle(0), handle(1)] })) == { names: ["b.txt", "a.txt"], refused: 1 }
		and picked(Answered({ tag: 75, payload: head(0, 2), handles: [] })) == { names: [], refused: 2 }
		and (
			match pick_outcome(Answered({ tag: 42, payload: [], handles: [] })) {
				Ok(Canceled) => Bool.True
				_ => Bool.False
			}
		)
		and [Refused, Answered({ tag: 253, payload: [], handles: [] }), Answered({ tag: 13, payload: [3], handles: [] })].map(
			|outcome| match pick_outcome(outcome) {
				Err(why) => Str.inspect(why)
				Ok(_) => "no error"
			},
		)
			== ["Refused", "NotGranted", "Unavailable"]
}

## Files and folders of one drop.
expect {
	file = |bytes, name| ServiceWire.put_str(ServiceWire.put_str(ServiceWire.put_u64(bytes, 3), name), "")
	head = ServiceWire.put_u32(ServiceWire.put_u32([], 2), 1)
	whole = ServiceWire.put_str(file(head, "a.txt"), "Release")
	handles = [EngineHost.handle_from_box(Box.box(16842752)), EngineHost.handle_from_box(Box.box(0x1590001))]
	read = match GivenInternal.decode(whole, handles) {
		Ok({ files, folders, refused }) => (files.map(|one| one.name()), folders.map(|one| one.name()), refused)
		Err(_) => ([], [], 0)
	}
	read == (["a.txt"], ["Release"], 1)
		and [whole.append(0), whole.drop_last(1), head].all(|bytes| GivenInternal.decode(bytes, handles).is_err())
}
