import engine.EngineHost
import engine.WireCodec
import Effect
import Effects
import FileInternal
import FolderHost
import HandleWire
import ServiceWire

## Folders that the user gives the app, and what a worker job does with them.
FolderInternal := [].{

	## A folder that the user gave the app, or one inside it. The app reaches
	## what is in it and nothing else. It is held open, so it stays the same
	## folder when the user renames or moves it. Keep it as long as it is needed.
	##
	## Send it to a worker task to list it and to open what is inside: only a
	## task's job can. The page, the jobs and all listings of the app hold at
	## most 256 folders open together.
	Folder :: { handle : EngineHost.HostHandle, name : Str }.{

		## The folder's name, without the path to it.
		name : Folder -> Str
		name = |folder| folder.name

		## What is in the folder, in pieces of at most 256 entries and in the
		## order of the disk, so sort the names yourself if order matters. The
		## job never holds more than one piece. An error is the last item. Each
		## read starts at the beginning, and one that stops early leaves
		## nothing to close.
		##
		## An entry that stays as it is while the folder is read comes exactly
		## once, except perhaps on a network volume. One that is added, removed
		## or renamed meanwhile may be missing or come under both names.
		entries : Folder, EntriesProps -> Stream(Try(Entries, ListError))
		entries = |folder, EntriesProps.({ hidden })| Stream.custom(
			Start,
			Err(Unknown),
			|state| {
				(answer, number) = match state {
					Start => (FolderHost.entries!(folder.handle.token(), if (hidden == List) 1 else 0), 0)
					Next({ handle, number: at }) => (FolderHost.more!(handle.token(), at), at)
					Ended => return Err(NoMore)
				}
				match listed(answer) {
					Ok(Piece(bytes)) => {
						(next, body) = match state {
							Next({ handle, .. }) => (Next({ handle, number: number + 1 }), bytes)
							_ => (Next({ handle: held!(bytes), number: 1 }), bytes.drop_first(8))
						}
						Ok((Ok(decode_entries(body)), next))
					}
					Ok(End) => Err(NoMore)
					Err(problem) => Ok((Err(problem), Ended))
				}
			},
		)

		## Open a file in this folder, or in a folder inside it, such as
		## `folder.open_file!("notes/today.txt")`. Give the names as `entries`
		## gave them. No part of the path may be a link.
		open_file! : Folder, Str => Try(FileInternal.File, OpenError)
		open_file! = |folder, path| {
			bytes = opened(FolderHost.open!(folder.handle.token(), [0].concat(path.to_utf8())))?
			box = FolderHost.boxed!(number(bytes, 0))
			size = number(bytes, 8)
			(called, after) = text(bytes, 16)
			(mime, _) = text(bytes, after)
			Ok(FileInternal.stored_in_job(Effects.job, box, { name: called, mime, size }))
		}

		## Open a folder inside this one, as `open_file!` opens a file.
		open_folder! : Folder, Str => Try(Folder, OpenError)
		open_folder! = |folder, path| {
			bytes = opened(FolderHost.open!(folder.handle.token(), [1].concat(path.to_utf8())))?
			(called, _) = text(bytes, 8)
			Ok({ handle: held!(bytes), name: called })
		}

		## Whether both are copies of one folder that was chosen or opened once.
		## Two choices of the same folder are not equal.
		is_eq : Folder, Folder -> Bool
		is_eq = |a, b| a.handle.is_eq(b.handle)

		## The folder's name in diagnostic output.
		to_inspect : Folder -> Str
		to_inspect = |folder| "Folder(${Str.inspect(folder.name)})"

		encoder_for : encoding -> (Folder, state -> Try(state, err))
			where [encoding.encode_handle : encoding, { attachment : HandleWire.Attachment, metadata : List(WireCodec.Field) }, state -> Try(state, err)]
		encoder_for = |encoding| {
			Encoding : encoding
			|folder, state| Encoding.encode_handle(encoding, { attachment: HandleWire.attach(folder.handle, []), metadata: [Text(folder.name)] }, state)
		}

		parser_for : encoding -> (state -> Try({ value : Folder, rest : state }, err))
			where [encoding.parse_handle : encoding, { fields : List(WireCodec.FieldKind), state : state } -> Try({ value : { attachment : HandleWire.Attachment, metadata : List(WireCodec.Field) }, rest : state }, err), encoding.invalid_value : encoding, state -> err]
		parser_for = |encoding| {
			Encoding : encoding
			|state| {
				{ value: { attachment, metadata }, rest } = Encoding.parse_handle(encoding, { fields: [Text], state })?
				{ handle, reach: _ } = HandleWire.take(attachment, FolderInternal.kind) ? |_| Encoding.invalid_value(encoding, rest)
				match metadata {
					[Text(called)] => Ok({ value: { handle, name: called }, rest })
					_ => Err(Encoding.invalid_value(encoding, rest))
				}
			}
		}
	}

	## The host's kind for a folder, `HandleKind.folder`.
	kind : U8
	kind = 89

	## The folder behind a handle that the user gave, with the name from its record.
	held : EngineHost.HostHandle, Str -> Folder
	held = |handle, name| { handle, name }

	## `hidden`: whether the hidden entries are listed or only counted.
	EntriesProps := { hidden : [Skip, List] ?? Skip }

	## One piece of a listing. `hidden` counts the entries that `Skip` left out,
	## and `unreadable` those that the disk could not describe or whose names
	## are not UTF-8. Tell the user when that is not zero.
	Entries : { list : List(Entry), unreadable : U64, hidden : U64 }

	## A package, such as an app, is a folder. A link is listed and never
	## followed. `Other` is a device or a socket.
	Entry : { name : Str, kind : [File({ size : U64 }), Folder, Link, Other], is_hidden : Bool }

	## Why a listing ended before its end. `NotPermitted`: the system allows
	## no access. `NotFound`: the folder was deleted.
	## `AlreadyRead`: a copy of this stream has read on, and a listing gives
	## each piece once. `NotListable`: the disk's format can't be listed.
	## `TooManyHandles`: the app has 256 folders open, or the job 16 listings. `Unavailable`: the disk failed.
	ListError : [NotPermitted, NotFound, TooManyHandles, AlreadyRead, NotListable, Unavailable]

	## Why a path was not opened. `InvalidPath`: it is empty, over 4,096 bytes
	## of UTF-8, starts or ends with `/`, or has an empty part, a part that is
	## `.` or `..`, or a zero byte. `IsLink`: a part of it is a link.
	## `TooManyHandles`: the app or the job holds as many files or folders as it can.
	## `Unavailable`: the disk failed.
	OpenError : [InvalidPath, NotFound, IsLink, NotAFile, NotAFolder, NotPermitted, TooManyHandles, Unavailable]

	PickFolderResult : [PickedFolder(Folder), Canceled]
	PickFolderError : [NotGranted, NotPermitted, TooManyHandles, Unavailable, Refused]

	## For the platform's `Files.folder_changes`.
	changes : Folder -> Effect.Ask([Changed, Gone], [NotGranted, Unavailable, Refused])
	changes = |folder| EngineHost.service_ask(FileInternal.changes_request(folder.handle), changes_outcome)

	## For the platform's `Files.pick_folder`.
	pick_folder : () -> Effect.Ask(PickFolderResult, PickFolderError)
	pick_folder = || EngineHost.service_ask(
		{
			kind: 60,
			payload: [],
			handles: [],
			policy: { dispose: Cancel, supersede: Cancel, keep_current: Allow, delivery: OneShot, exclusive: 0 },
			local_refusal: None,
		},
		pick_outcome,
	)
}

changes_outcome : EngineHost.ServiceOutcome -> Try([Changed, Gone], [NotGranted, Unavailable, Refused])
changes_outcome = |outcome| match outcome {
	Refused => Err(Refused)
	Answered({ tag: 77, payload: [1], handles: [] }) | Update({ tag: 77, payload: [1], handles: [] }) => Ok(Changed)
	Answered({ tag: 77, payload: [0], handles: [] }) | Update({ tag: 77, payload: [0], handles: [] }) => Ok(Gone)
	Answered({ tag: 13, payload: [3], handles: [] }) => Err(Unavailable)
	Answered({ tag: 253, payload: [], handles: [] }) => Err(NotGranted)
	_ => crash "contract: wrong outcome for the changes of a folder"
}

## Where a listing is. Its handle closes it when the last copy goes.
State : [Start, Next({ handle : EngineHost.HostHandle, number : U64 }), Ended]

held! : List(U8) => EngineHost.HostHandle
held! = |bytes| EngineHost.handle_from_box(FolderHost.boxed!(number(bytes, 0)))

opened : List(U8) -> Try(List(U8), FolderInternal.OpenError)
opened = |answer| match answer {
	[0, .. as rest] => Ok(rest)
	[180] => Err(InvalidPath)
	[181] => Err(NotFound)
	[182] => Err(IsLink)
	[183] => Err(NotAFile)
	[184] => Err(NotAFolder)
	[185] => Err(NotPermitted)
	[186] => Err(TooManyHandles)
	[187] => Err(Unavailable)
	[254] => crash "contract: a folder is opened only in a worker task's job"
	_ => crash "contract: unknown answer for a path in a folder"
}

listed : List(U8) -> Try([Piece(List(U8)), End], FolderInternal.ListError)
listed = |answer| match answer {
	[0, .. as rest] => Ok(Piece(rest))
	[190] => Ok(End)
	# The folder that is held is itself no link, so these are failures of the disk.
	[180] | [182] | [183] | [184] | [187] => Err(Unavailable)
	[181] => Err(NotFound)
	[185] => Err(NotPermitted)
	[186] => Err(TooManyHandles)
	[188] => Err(AlreadyRead)
	[189] => Err(NotListable)
	[254] => crash "contract: a folder is listed only in a worker task's job"
	_ => crash "contract: unknown answer for a listing"
}

number : List(U8), U64 -> U64
number = |bytes, at| ServiceWire.get_u64(bytes, at) ?? crash "contract: missing number of a folder"

count : List(U8), U64 -> U64
count = |bytes, at| (ServiceWire.get_u32(bytes, at) ?? crash "contract: missing count of a folder").to_u64()

text : List(U8), U64 -> (Str, U64)
text = |bytes, at| ServiceWire.get_str(bytes, at) ?? crash "contract: malformed text of a folder"

## `unreadable:u32 hidden:u32 count:u32 (name:str kind:u8 is_hidden:u8 size:u64?)*count`
decode_entries : List(U8) -> FolderInternal.Entries
decode_entries = |bytes| {
	size = count(bytes, 8)
	var $list = List.with_capacity(size)
	var $at = 12.U64
	while $list.len() < size {
		(name, after) = text(bytes, $at)
		is_hidden = bytes.get(after + 1) == Ok(1)
		(kind, next) = match bytes.get(after) {
			Ok(0) => (File({ size: number(bytes, after + 2) }), after + 10)
			Ok(1) => (Folder, after + 2)
			Ok(2) => (Link, after + 2)
			Ok(3) => (Other, after + 2)
			_ => crash "contract: unknown kind of entry"
		}
		$list = $list.append({ name, kind, is_hidden })
		$at = next
	}
	if $at != bytes.len() {
		crash "contract: trailing bytes in folder listing"
	}
	{ list: $list, unreadable: count(bytes, 0), hidden: count(bytes, 4) }
}

pick_outcome : EngineHost.ServiceOutcome -> Try(FolderInternal.PickFolderResult, FolderInternal.PickFolderError)
pick_outcome = |outcome| match outcome {
	Refused => Err(Refused)
	Answered({ tag: 253, payload: [], handles: [] }) => Err(NotGranted)
	Answered({ tag: 42, payload: [], handles: [] }) => Ok(Canceled)
	Answered({ tag: 76, payload, handles: [handle] }) if HandleWire.kind(handle) == FolderInternal.kind => {
		(name, end) = text(payload, 0)
		if end != payload.len() {
			crash "contract: trailing bytes in chosen folder name"
		}
		Ok(PickedFolder(FolderInternal.held(handle, name)))
	}
	Answered({ tag: 13, payload: [code], handles: [] }) => match code {
		3 => Err(Unavailable)
		7 => Err(TooManyHandles)
		9 => Err(NotPermitted)
		_ => crash "contract: unknown reason for a choice of a folder"
	}
	_ => crash "contract: wrong outcome for a choice of a folder"
}

## A piece as the host writes it.
expect {
	entry = |bytes, name, kind, hidden| ServiceWire.put_str(bytes, name).append(kind).append(hidden)
	head = [] |> ServiceWire.put_u32(1) |> ServiceWire.put_u32(2) |> ServiceWire.put_u32(4)
	bytes = head |> entry("é", 0, 0) |> ServiceWire.put_u64(7) |> entry("sub", 1, 0) |> entry(".l", 2, 1) |> entry("s", 3, 0)
	decode_entries(bytes) == {
		list: [
			{ name: "é", kind: File({ size: 7 }), is_hidden: False },
			{ name: "sub", kind: Folder, is_hidden: False },
			{ name: ".l", kind: Link, is_hidden: True },
			{ name: "s", kind: Other, is_hidden: False },
		],
		unreadable: 1,
		hidden: 2,
	}
}

## Each answer that a path and a listing can give.
expect [180, 181, 182, 183, 184, 185, 186, 187].map(|status| opened([status])) == [InvalidPath, NotFound, IsLink, NotAFile, NotAFolder, NotPermitted, TooManyHandles, Unavailable].map(|why| Err(why))

expect [181, 185, 186, 187, 188, 189].map(|status| listed([status])) == [NotFound, NotPermitted, TooManyHandles, Unavailable, AlreadyRead, NotListable].map(|why| Err(why))

expect listed([190]) == Ok(End) and listed([0, 5]) == Ok(Piece([5]))

## What each answer to a choice of a folder means.
expect {
	folder = |token| pick_outcome(Answered({ tag: 76, payload: ServiceWire.put_str([], "Release"), handles: [EngineHost.handle_from_box(Box.box(token))] }))
	picked = match folder(0x1590001) {
		Ok(PickedFolder(one)) => Str.inspect(one)
		_ => "none"
	}
	refused = [Refused, Answered({ tag: 253, payload: [], handles: [] }), Answered({ tag: 13, payload: [3], handles: [] }), Answered({ tag: 13, payload: [7], handles: [] }), Answered({ tag: 13, payload: [9], handles: [] })].map(
		|outcome| match pick_outcome(outcome) {
			Err(why) => Str.inspect(why)
			Ok(_) => "no error"
		},
	)
	picked == "Folder(\"Release\")" and refused == ["Refused", "NotGranted", "Unavailable", "TooManyHandles", "NotPermitted"]
}
