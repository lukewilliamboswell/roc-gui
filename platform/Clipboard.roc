import engine.EngineHost
import Effect
import FileInternal
import ServiceWire

## Copy text, HTML, a picture or files to the clipboard, for the person to paste
## in any app. Every copy replaces what was there, and stays when the app quits.
## The app lists `Grants.clipboard`.
##
## `Ok` means that the copy was on the clipboard. The copy goes on when the
## view that asked for it is removed, so a Copy button can also close its sheet.
Clipboard := [].{

	## Why a text is not on the clipboard. `TooLarge`: a text or HTML is over
	## 1 MiB (1,048,576 bytes of UTF-8). `NotGranted`: the app's grants do not
	## list `Grants.clipboard`. `Unavailable`: macOS refused what was written,
	## and the clipboard can be empty now. After any other error it still
	## has what it had. `Replaced`: the copy waited for a free request, and
	## something else was copied meanwhile, here or in another app. `Refused`:
	## the page has too many requests in flight. A copy that `Engine.on_post`
	## sends waits instead.
	CopyError : [NotGranted, TooLarge, Replaced, Unavailable, Refused]

	## Why a picture is not on the clipboard. `TooLarge`: it is over 32 MiB
	## (33,554,432 bytes). `InvalidImage`: the file doesn't begin as a PNG does.
	## `Unreadable`: the file, or one that it came from, changed since the app
	## received it. `Replaced`: something else was copied, here or in another app,
	## before the file had been read. The others are those of `CopyError`.
	CopyPngError : [NotGranted, TooLarge, InvalidImage, Unreadable, Replaced, Unavailable, Refused]

	## Why files are not on the clipboard. `NoFiles` and `TooManyFiles`: a copy
	## takes 1 to 256. `NotWholeFile`: one is a range that `slice` made.
	## `FileGone`: one was changed, deleted or replaced since the app received
	## it. `NotSaved`: a worker job built one, `Files.stored` or `Files.asset` gave it, or it is
	## a pasted picture or a promised file, so the person has no such file. Save it with `Files.save_file`, and copy the file
	## in its answer. `Replaced` is as for a picture, and the others are those of
	## `CopyError`.
	CopyFilesError : [NotGranted, NoFiles, TooManyFiles, NotWholeFile, FileGone, NotSaved, Replaced, Unavailable, Refused]

	## Copy plain text.
	copy_text : Str -> Effect.Ask({}, CopyError)
	copy_text = |text| ask_text(text, [0], text.count_utf8_bytes() <= max_text)

	## Copy one text in two forms. An app that shows formatted text pastes
	## `html`, and others paste `text`.
	copy_html : { html : Str, text : Str } -> Effect.Ask({}, CopyError)
	copy_html = |{ html, text }| {
		fits = text.count_utf8_bytes() <= max_text and html.count_utf8_bytes() <= max_text
		ask_text(text, if (fits) ServiceWire.put_str([1], html) else [], fits)
	}

	## Copy a picture from a PNG file, or a range of one, such as a file that a
	## worker job built or one that the app stored. The file is read off the main thread. Apps that want a
	## TIFF get one from macOS.
	copy_png : FileInternal.File -> Effect.Ask({}, CopyPngError)
	copy_png = |file| {
		{ handle, start, len } = FileInternal.file_range(file)
		if len > max_png {
			Effect.ask(request(png_kind, [], [], Refused([])), |_| Err(TooLarge))
		} else {
			Effect.ask(request(png_kind, png_payload(start, len), [handle], None), png_outcome)
		}
	}

	## Copy files, which Finder pastes as copies of them.
	copy_files : List(FileInternal.File) -> Effect.Ask({}, CopyFilesError)
	copy_files = |files| match validate_files(files) {
		Err(why) => Effect.ask(request(files_kind, [], [], Refused([])), |_| Err(why))
		Ok({}) => Effect.ask(request(files_kind, [], files.map(|file| FileInternal.file_range(file).handle), None), files_outcome)
	}
}

max_text : U64
max_text = 1_048_576

max_png : U64
max_png = 33_554_432

max_files : U64
max_files = 256

text_kind : U16
text_kind = 19

png_kind : U16
png_kind = 64

files_kind : U16
files_kind = 261

## A copy that nobody waits for any more still happens, and a newer one from the
## same place replaces it.
request = |kind, payload, handles, local_refusal| {
	kind,
	payload,
	handles,
	policy: { dispose: Keep, supersede: Cancel, keep_current: Allow, delivery: OneShot, exclusive: 0 },
	local_refusal,
}

ask_text : Str, List(U8), Bool -> Effect.Ask({}, Clipboard.CopyError)
ask_text = |text, form, fits|
	if fits {
		Effect.ask(request(text_kind, text_payload(text, form), [], None), text_outcome)
	} else {
		Effect.ask(request(text_kind, [], [], Refused([])), |_| Err(TooLarge))
	}

## The text, then 0, or 1 and the HTML.
text_payload : Str, List(U8) -> List(U8)
text_payload = |text, form| ServiceWire.put_str([], text).concat(form)

## The 1 says that a file has the picture.
png_payload : U64, U64 -> List(U8)
png_payload = |start, len| ServiceWire.put_u64(ServiceWire.put_u64([1], start), len)

validate_files : List(FileInternal.File) -> Try({}, [NoFiles, TooManyFiles, NotWholeFile])
validate_files = |files|
	if files.is_empty() {
		Err(NoFiles)
	} else if files.len() > max_files {
		Err(TooManyFiles)
	} else if files.any(is_part) {
		Err(NotWholeFile)
	} else {
		Ok({})
	}

is_part : FileInternal.File -> Bool
is_part = |file| {
	{ start, len, size, .. } = FileInternal.file_parts(file)
	start != 0 or len != size
}

bad_answer : Str -> value
bad_answer = |what| crash "contract: wrong outcome for a copy of ${what}"

text_outcome : EngineHost.ServiceOutcome -> Try({}, Clipboard.CopyError)
text_outcome = |outcome| match outcome {
	Refused => Err(Refused)
	Answered({ tag: 265, payload: [], handles: [] }) => Ok({})
	Answered({ tag: 266, payload: [1], handles: [] }) => Err(Unavailable)
	Answered({ tag: 266, payload: [6], handles: [] }) => Err(Replaced)
	Answered({ tag: 253, payload: [], handles: [] }) => Err(NotGranted)
	_ => bad_answer("text")
}

png_outcome : EngineHost.ServiceOutcome -> Try({}, Clipboard.CopyPngError)
png_outcome = |outcome| match outcome {
	Refused => Err(Refused)
	Answered({ tag: 265, payload: [], handles: [] }) => Ok({})
	Answered({ tag: 266, payload: [1], handles: [] }) => Err(Unavailable)
	Answered({ tag: 266, payload: [2], handles: [] }) => Err(InvalidImage)
	Answered({ tag: 266, payload: [3], handles: [] }) => Err(Unreadable)
	Answered({ tag: 266, payload: [6], handles: [] }) => Err(Replaced)
	Answered({ tag: 253, payload: [], handles: [] }) => Err(NotGranted)
	_ => bad_answer("a picture")
}

files_outcome : EngineHost.ServiceOutcome -> Try({}, Clipboard.CopyFilesError)
files_outcome = |outcome| match outcome {
	Refused => Err(Refused)
	Answered({ tag: 265, payload: [], handles: [] }) => Ok({})
	Answered({ tag: 266, payload: [1], handles: [] }) => Err(Unavailable)
	Answered({ tag: 266, payload: [4], handles: [] }) => Err(FileGone)
	Answered({ tag: 266, payload: [5], handles: [] }) => Err(NotSaved)
	Answered({ tag: 266, payload: [6], handles: [] }) => Err(Replaced)
	Answered({ tag: 253, payload: [], handles: [] }) => Err(NotGranted)
	_ => bad_answer("files")
}

## The bytes that the host reads.
expect text_payload("hé", [0]) == [3, 0, 0, 0, 104, 195, 169, 0]
expect text_payload("a", ServiceWire.put_str([1], "<b>")) == [1, 0, 0, 0, 97, 1, 3, 0, 0, 0, 60, 98, 62]
expect png_payload(258, 3) == [1, 2, 1, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0]

## A copy takes 1 to 256 whole files.
expect {
	whole = FileInternal.blob_snapshot(EngineHost.handle_from_box(Box.box(16842752.U64)), { name: "a.txt", mime: "text/plain", size: 9 })
	part = whole.slice({ start: 1, len: 8 }) ?? whole
	short = whole.slice({ start: 0, len: 8 }) ?? whole
	(validate_files([]) == Err(NoFiles)
		and validate_files(List.repeat(whole, 256)) == Ok({})
		and validate_files(List.repeat(whole, 257)) == Err(TooManyFiles)
		and validate_files([whole, part]) == Err(NotWholeFile)
		and validate_files([short]) == Err(NotWholeFile))
}

## What each answer means.
expect {
	failed = |code| Answered({ tag: 266, payload: [code], handles: [] })
	denied = Answered({ tag: 253, payload: [], handles: [] })
	done = Answered({ tag: 265, payload: [], handles: [] })
	(text_outcome(done) == Ok({})
		and text_outcome(failed(1)) == Err(Unavailable)
		and text_outcome(failed(6)) == Err(Replaced)
		and text_outcome(denied) == Err(NotGranted)
		and text_outcome(Refused) == Err(Refused)
		and png_outcome(done) == Ok({})
		and [1, 2, 3, 6].map(|code| png_outcome(failed(code))) == [Err(Unavailable), Err(InvalidImage), Err(Unreadable), Err(Replaced)]
		and png_outcome(denied) == Err(NotGranted)
		and files_outcome(done) == Ok({})
		and [1, 4, 5, 6].map(|code| files_outcome(failed(code))) == [Err(Unavailable), Err(FileGone), Err(NotSaved), Err(Replaced)]
		and files_outcome(denied) == Err(NotGranted))
}
