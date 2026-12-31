import engine.EngineHost
import Effect
import FileInternal
import ServiceWire

## Copy text or PNG images to the system clipboard. Requires `Grants.clipboard`.
##
## Every copy replaces the previous clipboard contents. Copies continue even if
## the originating view unmounts (so a Copy button can close its dialog). `Ok`
## confirms the data was written to the clipboard.
Clipboard := [].{

	## Failure modes for `copy_text`:
	## - `TooLarge`: text exceeds 1 MiB (1,048,576 UTF-8 bytes).
	## - `NotGranted`: `Grants.clipboard` is missing or was revoked.
	## - `Replaced`: another copy overwrote the clipboard before completion.
	## - `Unavailable`: no active window can access the clipboard.
	## - `Refused`: the page hit its `max_inflight` request limit (requests sent
	##   through `Signals.on_post` queue instead).
	CopyError : [NotGranted, TooLarge, Replaced, Unavailable, Refused]

	## Failure modes for `copy_png`:
	## - `TooLarge`: file exceeds 32 MiB (33,554,432 bytes).
	## - `InvalidImage`: bytes do not start with a valid PNG header.
	## - `Unreadable`: the file changed on disk after it was opened.
	## - `Replaced`: another copy overwrote the clipboard while reading the file.
	## - Other variants match `CopyError`.
	CopyPngError : [NotGranted, TooLarge, InvalidImage, Unreadable, Replaced, Unavailable, Refused]

	## Copy plain UTF-8 text (up to 1 MiB).
	copy_text : Str -> Effect.Ask({}, CopyError)
	copy_text = |text| ask_text(text, [0], text.count_utf8_bytes() <= max_text)

	## Copy a PNG image (up to 32 MiB) from a file handle or slice. The file is
	## read off the UI thread.
	copy_png : FileInternal.File -> Effect.Ask({}, CopyPngError)
	copy_png = |file| {
		{ handle, start, len } = FileInternal.file_range(file)
		if len > max_png {
			EngineHost.service_ask(request(png_kind, [], [], Refused([])), |_| Err(TooLarge))
		} else {
			EngineHost.service_ask(request(png_kind, png_payload(start, len), [handle], None), png_outcome)
		}
	}
}

max_text : U64
max_text = 1_048_576

max_png : U64
max_png = 33_554_432

text_kind : U16
text_kind = 19

png_kind : U16
png_kind = 64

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
		EngineHost.service_ask(request(text_kind, text_payload(text, form), [], None), text_outcome)
	} else {
		EngineHost.service_ask(request(text_kind, [], [], Refused([])), |_| Err(TooLarge))
	}

## The text, then 0, or 1 and the HTML.
text_payload : Str, List(U8) -> List(U8)
text_payload = |text, form| ServiceWire.put_str([], text).concat(form)

## The 1 says that a file has the picture.
png_payload : U64, U64 -> List(U8)
png_payload = |start, len| ServiceWire.put_u64(ServiceWire.put_u64([1], start), len)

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

## The bytes that the host reads.
expect text_payload("hé", [0]) == [3, 0, 0, 0, 104, 195, 169, 0]
expect text_payload("a", ServiceWire.put_str([1], "<b>")) == [1, 0, 0, 0, 97, 1, 3, 0, 0, 0, 60, 98, 62]
expect png_payload(258, 3) == [1, 2, 1, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0]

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
		and png_outcome(denied) == Err(NotGranted))
}
