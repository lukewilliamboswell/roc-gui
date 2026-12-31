import engine.EngineHost
import Effect
import FileInternal
import GrantHost
import ServiceWire

## Open URLs or files in the user's default desktop applications, or reveal a
## file in the file manager.
##
## Requests continue even if the originating view unmounts (so a button can
## trigger an action and close its dialog). Desktop launchers do not report
## downstream results, so `Ok` means the request was handed off to the OS.
#
# Follows `platform/Workspace.roc` of roc-native-macos (e8f4e65, Copyright
# © 2026 Luke Boswell, UPL 1.0).
Workspace := [].{

	## Open a URL in its default application (for example, a web link in the
	## user's browser). Requires the URL scheme in `Grants.open_urls`.
	##
	## - `NotGranted`: the scheme is not listed in `Grants.open_urls`.
	## - `InvalidUrl`: not an absolute URL, missing host, contains non-ASCII or
	##   disallowed characters (percent-encode spaces and non-ASCII first, e.g.
	##   `mailto:ada@example.com?subject=Two%20words`), or exceeds 4,096 bytes.
	## - `Refused`: the page hit its `max_inflight` request limit (requests
	##   posted through a `Signals` outbox queue instead).
	open_url : Str -> Effect.Ask({}, [NotGranted, InvalidUrl, Refused])
	open_url = |url|
		if is_url(url) {
			EngineHost.service_ask(request(url_kind, ServiceWire.put_str([], url), [], None), url_outcome)
		} else {
			EngineHost.service_ask(request(url_kind, [], [], Refused([])), |_| Err(InvalidUrl))
		}

	## Open a user-chosen file in its default application. Requires
	## `Grants.open_files`. A sliced range opens the underlying full file.
	##
	## - `FileGone`: the file was deleted, replaced, or modified after opening.
	## - `NotSaved`: the file was created by a worker job, `Files.stored`, or
	##   `Files.asset` and does not exist as a user file. Save it with
	##   `Files.save_file` first and open the returned handle.
	## - `Unavailable`: running in a web browser, which cannot launch local apps.
	open_file : FileInternal.File -> Effect.Ask({}, [NotGranted, FileGone, NotSaved, Unavailable, Refused])
	open_file = |file| EngineHost.service_ask(request(file_kind, [], [handle(file)], None), file_outcome)

	## Reveal a user-chosen file in the system file manager. Requires
	## `Grants.files`. Returns the same errors as `open_file`.
	show_in_folder : FileInternal.File -> Effect.Ask({}, [NotGranted, FileGone, NotSaved, Unavailable, Refused])
	show_in_folder = |file| EngineHost.service_ask(request(show_kind, [], [handle(file)], None), file_outcome)
}

max_url : U64
max_url = 4_096

url_kind : U16
url_kind = 228

file_kind : U16
file_kind = 229

show_kind : U16
show_kind = 230

## What nobody waits for any more still happens.
request = |kind, payload, handles, local_refusal| {
	kind,
	payload,
	handles,
	policy: { dispose: Keep, supersede: Cancel, keep_current: Allow, delivery: OneShot, exclusive: 0 },
	local_refusal,
}

handle = |file| FileInternal.file_range(file).handle

## Whether the text has the form of an absolute URL, in the characters that RFC 3986
## allows. The host reads the URL itself.
is_url : Str -> Bool
is_url = |text| {
	bytes = text.to_utf8()
	match text.split_first(":") {
		Ok({ before, .. }) => GrantHost.is_scheme(before) and bytes.len() <= max_url and bytes.all(is_url_byte)
		Err(_) => Bool.False
	}
}

is_url_byte : U8 -> Bool
is_url_byte = |byte| byte > ' ' and byte < 127 and !['"', '<', '>', '\\', '^', '`', '{', '|', '}'].contains(byte)

bad_answer : Str -> value
bad_answer = |what| crash "contract: wrong outcome for ${what}"

url_outcome : EngineHost.ServiceOutcome -> Try({}, [NotGranted, InvalidUrl, Refused])
url_outcome = |outcome| match outcome {
	Refused => Err(Refused)
	Answered({ tag: 260, payload: [], handles: [] }) => Ok({})
	Answered({ tag: 261, payload: [1], handles: [] }) => Err(InvalidUrl)
	Answered({ tag: 253, payload: [], handles: [] }) => Err(NotGranted)
	_ => bad_answer("a URL to open")
}

file_outcome : EngineHost.ServiceOutcome -> Try({}, [NotGranted, FileGone, NotSaved, Unavailable, Refused])
file_outcome = |outcome| match outcome {
	Refused => Err(Refused)
	Answered({ tag: 260, payload: [], handles: [] }) => Ok({})
	Answered({ tag: 261, payload: [2], handles: [] }) => Err(Unavailable)
	Answered({ tag: 261, payload: [3], handles: [] }) => Err(FileGone)
	Answered({ tag: 261, payload: [4], handles: [] }) => Err(NotSaved)
	Answered({ tag: 253, payload: [], handles: [] }) => Err(NotGranted)
	_ => bad_answer("a file to open")
}

expect [
	"https://example.com/a?b=c#d",
	"mailto:ada@example.com?subject=Two%20words",
	"HTTPS://EXAMPLE.COM",
	"x-example.settings:display.Colour",
].all(is_url)

expect ![
	"",
	"example.com",
	":a",
	"1a:b",
	"https://example.com/two words",
	"https://example.com/é",
	"https://example.com/\n",
	"https://example.com/\"",
	"ht tp://example.com",
].any(is_url)

## The limit counts bytes.
expect {
	long = |count| "https://a/".concat(Str.repeat("b", count))
	is_url(long(4_086)) and !is_url(long(4_087))
}

## What each answer means.
expect {
	failed = |code| Answered({ tag: 261, payload: [code], handles: [] })
	denied = Answered({ tag: 253, payload: [], handles: [] })
	done = Answered({ tag: 260, payload: [], handles: [] })
	(url_outcome(done) == Ok({})
		and url_outcome(failed(1)) == Err(InvalidUrl)
		and url_outcome(denied) == Err(NotGranted)
		and url_outcome(Refused) == Err(Refused)
		and file_outcome(done) == Ok({})
		and [2, 3, 4].map(|code| file_outcome(failed(code))) == [Err(Unavailable), Err(FileGone), Err(NotSaved)]
		and file_outcome(denied) == Err(NotGranted))
}
