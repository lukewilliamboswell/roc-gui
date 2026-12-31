import engine.EngineHost
import Effect
import FileInternal
import GrantHost
import ServiceWire

## Hand a link or a file to the program that the desktop chooses for it, or show
## where a file is.
##
## A request goes on when the view that made it is removed, so a button can also
## close its dialog. The desktop says nothing about what became of a request, so
## `Ok` means that it was asked.
##
## Follows `platform/Workspace.roc` of roc-native-macos (e8f4e65, Copyright
## © 2026 Luke Boswell, UPL 1.0).
Workspace := [].{

	## Open a URL in its default program, such as a web page in the person's browser. The
	## app lists the scheme in `Grants.open_urls`.
	##
	## `NotGranted`: the grant does not list the scheme. `InvalidUrl`: this is no
	## absolute URL, a web address has no host, or it is over 4,096 bytes. Encode a space or a letter outside of
	## ASCII first, as in `mailto:ada@example.com?subject=Two%20words`. `Refused`: the page has
	## too many requests in flight. One that is posted from the store waits instead.
	open_url : Str -> Effect.Ask({}, [NotGranted, InvalidUrl, Refused])
	open_url = |url|
		if is_url(url) {
			EngineHost.service_ask(request(url_kind, ServiceWire.put_str([], url), [], None), url_outcome)
		} else {
			EngineHost.service_ask(request(url_kind, [], [], Refused([])), |_| Err(InvalidUrl))
		}

	## Open a file in its default program, as a double-click in a file manager does. The app
	## lists `Grants.open_files`. A range that `slice` made stands for its whole file.
	##
	## `FileGone`: the file was deleted, replaced or changed since the app received it.
	## `NotSaved`: a worker job built the file, or `Files.stored` or `Files.asset` gave it, so
	## the person has no such file. Save it with `Files.save_file`, and open the file in its
	## answer. `Unavailable`: the app runs in a browser, which tells no page where a file is.
	open_file : FileInternal.File -> Effect.Ask({}, [NotGranted, FileGone, NotSaved, Unavailable, Refused])
	open_file = |file| EngineHost.service_ask(request(file_kind, [], [handle(file)], None), file_outcome)

	## Show a file in the person's file manager. The app lists `Grants.files`. The errors are
	## those of `open_file`.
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
