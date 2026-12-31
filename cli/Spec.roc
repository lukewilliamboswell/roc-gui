import Sexp

## Behaviour specifications: one `(test "name" (setup …) (steps …))` form in
## `specs/<name>.scm` beside the application it exercises.
##
## The grammar follows `cli/Spec.roc` of roc-native-macos (e8f4e65, Copyright
## © 2026 Luke Boswell, UPL 1.0), with this platform's roles and steps.
##
## Everything here is pure. `parse` checks a file and `lower` writes the
## host's step lines, which `crates/view/src/steps.rs` reads.
Spec := [].{

	## A locator: what to find, outermost first. `(within A B)` is A's parts
	## and then B's: B is looked for inside the one element that A finds.
	Loc : List({ role : Str, name : [Any, Named(Str)], nth : [Only, Nth(U64)] })

	## How often to repeat an action. `EachSize` is the size of the run.
	Times : [Times(U64), EachSize]

	Rule : { counter : Str, bound : [AtMost, Exactly, AtLeast], count : U64 }

	## What the cost of an action may depend on: nothing, or the run's size.
	Growth : [Constant, Linear]

	Tree : { want : Sexp, start : U64, end : U64, column : U64 }

	## A capture of one run of another application's specification, made
	## before the test. `Stopped` takes the end of the run from it.
	Recording : { name : Str, from : Str, spec : Str, size : [Whole, Size(U64), EachSize], ending : [Finished, Stopped] }

	Op : [
		Click(Loc, Times),
		Hover(Loc),
		Press(Str, Times),
		Type(Str),

		## The text, and the size of the run after it.
		TypeSize(Str),
		Scroll(Loc, I64, I64),
		Drag(Loc, I64, I64),
		DropFiles(Loc, List(Str)),
		PasteFiles(List(Str)),
		Appearance([Dark, Light]),
		Screenshot(Str),
		World(World),
		ExpectFile(Str, Str),
		ExpectClipboard(Str),
		ExpectRequest(Str, { headers : List((Str, Str)), body : Str }),
		ExpectOpened(Str),
		ExpectEnded,
		Await(Loc),
		AwaitJobs,
		ExpectVisible(Loc),
		ExpectAbsent(Loc),
		ExpectCount(Loc, U64),
		ExpectText(Loc, Str),
		ExpectValue(Loc, Str),
		ExpectDisabled(Loc, Bool),
		ExpectExpanded(Loc, Bool),
		ExpectFocused(Loc),
		ExpectTree(Loc, Tree),

		## `id` is SQL that finds the row of the first capture that the query is
		## about. `texts` is the answer, once the tool has asked for it.
		ExpectQuery(Loc, { query : Str, captures : List(Str), id : Str, texts : List(Str), least : [Whole, Part(U64)] }),
		ExpectWork(List(Rule)),
		ExpectGrowth(Growth),
	]

	## What a step does in the place of the person's desktop, their disk, the
	## clock and the servers. The host checks the paths, which are inside a
	## folder of the run, and the URLs.
	World : [
		AdvanceTime(U64),
		WriteFile(Str, Str, Times),

		## A file of the application's directory, and where it goes.
		CopyFile(Str, Str, Times),
		CopyRecording(Str, Str),
		RemoveFile(Str),
		Files(List(Str)),
		Folder(Str),
		SaveFileAt(Str),
		CancelFiles,
		CancelSaveFile,
		CloseWindow,
		Leave,
		Stay,
		StubHttp(Str, { status : U64, headers : List((Str, Str)), body : Str }),
		StubRaw(Str, Str),
		FailHttp(Str, Str),
	]

	Step : { pos : Sexp.Pos, text : Str, op : Op }

	## A specification runs once, or once at each of three sizes. An
	## application reads the size from local storage when there is a `key`.
	Sizes : [Once, Each({ key : [NoKey, Key(Str)], small : U64, medium : U64, large : U64 })]

	Parsed : {
		name : Str,

		## Tells a recording whether its specification has changed.
		digest : Str,

		## Other applications, by directory, that must behave alike.
		peers : List(Str),
		storage : List({ key : Str, value : Str, often : [Once, Repeated(Times)] }),

		## The environment variables that the application is given.
		env : List((Str, Str)),

		## What the run may reach outside of itself.
		live : List(Str),

		## Programs of the application's directory that stand in for servers.
		servers : List({ address : Str, file : Str, args : List([Word(Str), Size]) }),

		## How wide and high the window is, in place of what the application
		## asks for.
		window : [Own, Given(U64, U64)],
		sizes : Sizes,
		recordings : List(Recording),
		steps : List(Step),
	}

	## The deterministic counts that a step may bound. The host prints them
	## for `work`, and reports a name that it does not know.
	counters : List(Str)
	counters = ["turns", "commands", "command-bytes", "nodes-changed", "nodes-removed", "frame-elements", "frame-views", "frame-parts", "allocations", "allocated-bytes", "requests", "requests-open", "jobs", "jobs-faulted", "jobs-open", "job-threads", "job-allocations-open"]

	parse : Str -> Try(Parsed, Sexp.Problem)
	parse = |source| {
		root = Sexp.read(source)?
		usage = "a specification is one (test \"name\" (steps …)) form"
		(name, sections, pos) = match root {
			Form([Sym("test", _), Text(title, _), .. as rest], span) => (title, rest, span.pos)
			other => return Err({ pos: Sexp.pos_of(other), message: usage })
		}
		none = { name, digest: digest_of(root), peers: [], storage: [], env: [], live: [], servers: [], window: Own, sizes: Once, recordings: [], steps: [] }
		parsed = match sections {
			[Form([Sym("setup", _), .. as facts], _), Form([Sym("steps", _), .. as steps], _)] => {
				setup = facts.fold_try(none, fact)?
				{ ..setup, steps: steps.map_try(step)? }
			}
			[Form([Sym("steps", _), .. as steps], _)] => { ..none, steps: steps.map_try(step)? }
			[other, ..] => return Err({ pos: Sexp.pos_of(other), message: "a test holds an optional (setup …) and then one (steps …)" })
			[] => return Err({ pos, message: "this test has no (steps …)" })
		}
		if parsed.steps.is_empty() {
			return Err({ pos, message: "(steps …) holds at least one step" })
		}
		sized = parsed.sizes != Once
		if !sized and parsed.recordings.any(|recording| recording.size == EachSize) {
			return Err({ pos, message: "(recording … :size size) has the size of the run, so the setup needs (sizes SMALL MEDIUM LARGE)" })
		}
		for { pos: at, op, .. } in parsed.steps {
			used = match op {
				World(CopyRecording(recorded, _)) => [recorded]
				ExpectQuery(_, { captures, .. }) => captures
				_ => []
			}
			match used.find_first(|wanted| !parsed.recordings.any(|recording| recording.name == wanted)) {
				Ok(unknown) => return Err({ pos: at, message: "the setup has no (recording ${Sexp.quote(unknown)} …)" })
				Err(_) => {}
			}
		}
		if !sized and parsed.storage.any(|{ often, .. }| often == Repeated(EachSize)) {
			return Err({ pos, message: "(storage … :times size) needs (sizes SMALL MEDIUM LARGE)" })
		}
		if !sized and parsed.servers.any(|{ args, .. }| args.contains(Size)) {
			return Err({ pos, message: "(server … size) needs (sizes SMALL MEDIUM LARGE)" })
		}
		for { pos: at, op, .. } in parsed.steps {
			match op {
				ExpectGrowth(_) if !sized => return Err({ pos: at, message: "(expect-growth …) compares three sizes, so the setup needs (sizes SMALL MEDIUM LARGE)" })
				TypeSize(_) if !sized => return Err({ pos: at, message: "(type … size) needs (sizes SMALL MEDIUM LARGE)" })
				Click(_, EachSize) | Press(_, EachSize) | World(WriteFile(_, _, EachSize)) | World(CopyFile(_, _, EachSize)) if !sized => return Err({ pos: at, message: ":times size repeats a step as often as the run's size, so the setup needs (sizes SMALL MEDIUM LARGE)" })
				_ => {}
			}
		}
		if sized and !parsed.steps.any(
			|{ op, .. }| match op {
				ExpectGrowth(_) => Bool.True
				_ => Bool.False
			},
		) {
			return Err({ pos, message: "(sizes …) runs a test three times to compare them, so it needs an (expect-growth …) step" })
		}
		shots = parsed.steps.keep_oks(
			|{ op, .. }| match op {
				Screenshot(shot) => Ok(shot.with_ascii_lowercased())
				_ => Err(Other)
			},
		)
		if shots.any(|shot| shots.count_if(|other| other == shot) > 1) {
			return Err({ pos, message: "two screenshots have one name" })
		}
		Ok(parsed)
	}

	## The runs of a specification: no size, or its three.
	runs : Parsed -> List([Whole, Size(U64)])
	runs = |{ sizes, .. }|
		match sizes {
			Once => [Whole]
			Each({ small, medium, large, .. }) => [Size(small), Size(medium), Size(large)]
		}

	Lowered : { input : Str, lines : List({ line : U64, step : Step }) }

	## The host's step lines. Each step is preceded by its place in the file,
	## which a recording keeps in place of its text. `lines` says which line
	## each step went to, because the host answers by line. `shots` is the
	## directory for screenshots, `home` the application's own, and `kept` the
	## files of the recordings by their names.
	lower : Parsed, { file : Str, size : [Whole, Size(U64)], shots : Str, home : Str, kept : List((Str, Str)) } -> Lowered
	lower = |parsed, { file, size, shots, home, kept }| {
		stored = match (parsed.sizes, size) {
			(Each({ key: Key(key), .. }), Size(n)) => [(key, n.to_str())]
			_ => []
		}
		window = match parsed.window {
			Own => []
			Given(width, height) => [fields(["window", width.to_str(), height.to_str()])]
		}
		(suffix, times) = match size {
			Size(n) => (n.to_str(), n)
			Whole => ("-", 1)
		}
		head = [fields(["protocol", protocol]), fields(["spec", file, parsed.digest, suffix])].concat(window).concat(parsed.storage.map(|value| (value.key, stored_value(value, times))).concat(stored).map(|(key, value)| fields(["storage", key, value]))).concat(parsed.env.map(|(name, value)| fields(["env", name, value]))).concat(parsed.live.map(|effect| fields(["live-effects", effect]))).concat(
			parsed.servers.map(
				|server| fields(
					["server", server.address, "${home}/${server.file}"].concat(
						server.args.map(
							|arg| match arg {
								Word(word) => word
								Size => times.to_str()
							},
						),
					),
				),
			),
		)
		lines = parsed.steps.map_with_index(|given, index| { line: head.len() + index + 1, step: given })
		body = parsed.steps.map(|{ pos, op, .. }| "${pos.line.to_str()}:${pos.column.to_str()}\t${fields(lowered(op, times, { shots, home, kept }))}")
		{ input: Str.join_with(head.concat(body), "\n").concat("\n"), lines }
	}

	show_loc : Loc -> Str
	show_loc = |loc|
		match loc.map(show_part) {
			[] => "the window"
			[one] => one
			[first, .. as rest] => rest.fold(first, |outer, inner| "(within ${outer} ${inner})")
		}

	show_rule : Rule -> Str
	show_rule = |{ counter, bound, count }| {
		word = match bound {
			AtMost => "<="
			Exactly => "="
			AtLeast => ">="
		}
		"${counter} ${word} ${count.to_str()}"
	}
}

## `PROTOCOL` of `crates/view/src/steps.rs`, which refuses any other.
protocol : Str
protocol = "1"

digest_of : Sexp -> Str
digest_of = |root| Crypto.SHA256.hash(Sexp.render(root).to_utf8()).to_hex()

show_part = |{ role, name, nth }| {
	named = match name {
		Any => ""
		Named(text) => " ${Sexp.quote(text)}"
	}
	placed = match nth {
		Only => ""
		Nth(n) => " ${n.to_str()}"
	}
	"(${role}${named}${placed})"
}

# ------------------------------------------------------------------- setup

fact : Spec.Parsed, Sexp -> Try(Spec.Parsed, Sexp.Problem)
fact = |parsed, sexp|
	match sexp {
		Form([Sym("peers", pos), .. as items], _) =>
			if parsed.peers.is_empty() and !items.is_empty() {
				peers = items.map_try(
					|item| match item {
						Text(path, _) => Ok(path)
						other => Err({ pos: Sexp.pos_of(other), message: "a peer is an application's directory, such as \"../counter-signals\"" })
					},
				)?
				Ok({ ..parsed, peers })
			} else {
				Err({ pos, message: "(peers DIRECTORY …) comes once and names at least one application" })
			}
		Form([Sym("storage", pos), Text(key, _), Text(value, _), .. as rest], _) => {
			often = if (rest.is_empty()) Once else Repeated(times(rest, pos)?)
			Ok({ ..parsed, storage: parsed.storage.append({ key, value, often }) })
		}
		Form([Sym("env", _), Text(name, _), Text(value, _)], _) => Ok({ ..parsed, env: parsed.env.append((name, value)) })
		Form([Sym("live-effects", pos), .. as items], _) => {
			effects = items.map_try(
				|item| match item {
					Sym("tcp", _) => Ok("tcp")
					Sym("cmd", _) => Ok("cmd")
					Sym("http", _) => Ok("http")
					other => Err({ pos: Sexp.pos_of(other), message: "the effects of a specification are tcp, cmd and http" })
				},
			)?
			if (parsed.live.is_empty() and !effects.is_empty()) Ok({ ..parsed, live: effects }) else Err({ pos, message: "(live-effects EFFECT …) comes once and names tcp, cmd, http or several of them" })
		}
		Form([Sym("server", _), Text(address, _), Text(file, _), .. as rest], _) => {
			args = rest.map_try(
				|item| match item {
					Text(arg, _) => Ok(Word(arg))
					Sym("size", _) => Ok(Size)
					other => Err({ pos: Sexp.pos_of(other), message: "what a server is started with is text, such as \"slow\", or size" })
				},
			)?
			Ok({ ..parsed, servers: parsed.servers.append({ address, file, args }) })
		}
		Form([Sym("window", pos), Int(width, _), Int(height, _)], _) =>
			if [width, height].any(|side| side < 100 or side > 10_000) {
				Err({ pos, message: "a window is 100 to 10000 wide and high" })
			} else {
				Ok({ ..parsed, window: Given(natural(width), natural(height)) })
			}
		Form([Sym("sizes", pos), Text(key, _), Int(small, _), Int(medium, _), Int(large, _)], _) => sizes(parsed, pos, Key(key), small, medium, large)
		Form([Sym("sizes", pos), Int(small, _), Int(medium, _), Int(large, _)], _) => sizes(parsed, pos, NoKey, small, medium, large)
		Form([Sym("recording", _), Text(name, _), Text(from, _), Text(spec, _), .. as options], _) => {
			made = recording(sexp, { name, from, spec, options })?
			if parsed.recordings.any(|other| other.name == name) {
				return Err({ pos: Sexp.pos_of(sexp), message: "two recordings have one name" })
			}
			Ok({ ..parsed, recordings: parsed.recordings.append(made) })
		}
		other => Err({ pos: Sexp.pos_of(other), message: "a setup holds (peers DIRECTORY …), (storage KEY VALUE) or (storage KEY VALUE :times N), (env NAME VALUE), (window WIDTH HEIGHT), (live-effects EFFECT …), (server \"HOST:PORT\" \"FILE\" ARGUMENT …), (recording NAME APPLICATION SPECIFICATION) and (sizes [KEY] SMALL MEDIUM LARGE)" })
	}

recording = |sexp, { name, from, spec, options }| {
	pos = Sexp.pos_of(sexp)
	if !is_file_stem(name) {
		return Err({ pos, message: "a recording's name has letters, digits, - and _" })
	}
	plain = { name, from, spec, size: Whole, ending: Finished }
	match options {
		[] => Ok(plain)
		[Sym(":stopped", _)] => Ok({ ..plain, ending: Stopped })
		[Sym(":size", _), Sym("size", _)] => Ok({ ..plain, size: EachSize })
		[Sym(":size", _), Int(n, _)] if n > 0 => Ok({ ..plain, size: Size(natural(n)) })
		[Sym(":size", _), Int(n, _), Sym(":stopped", _)] if n > 0 => Ok({ ..plain, size: Size(natural(n)), ending: Stopped })
		_ => Err({ pos, message: "a recording is (recording \"NAME\" \"APPLICATION\" \"SPECIFICATION\"), with :size N or :size size, and with :stopped" })
	}
}

sizes = |parsed, pos, key, small, medium, large|
	if parsed.sizes != Once {
		Err({ pos, message: "(sizes …) comes once" })
	} else if small < 1 or medium <= small or large <= medium {
		Err({ pos, message: "the three sizes are above zero and ascend" })
	} else {
		Ok({ ..parsed, sizes: Each({ key, small: natural(small), medium: natural(medium), large: natural(large) }) })
	}

natural : I64 -> U64
natural = |n| n.to_u64_try() ?? 0

# ------------------------------------------------------------------- steps

files : List(Sexp) -> Try(List(Str), Sexp.Problem)
files = |args| args.map_try(
	|arg| match arg {
		Text(path, _) => Ok(path)
		other => Err({ pos: Sexp.pos_of(other), message: "a file is a path in the folder of the run, such as \"notes/a.txt\"" })
	},
)

step : Sexp -> Try(Spec.Step, Sexp.Problem)
step = |sexp| {
	pos = Sexp.pos_of(sexp)
	(verb, args) = match sexp {
		Form([Sym(word, _), .. as rest], _) => (word, rest)
		_ => return Err({ pos, message: "a step is a list that starts with its name, such as (click (button \"Save\"))" })
	}
	wrong = |form| Err({ pos, message: "write this step as ${form}" })
	op = match (verb, args) {
		("click", [at, .. as rest]) => Click(locator(at)?, times(rest, pos)?)
		("hover", [at]) => Hover(locator(at)?)
		("press", [Text(chord, at), .. as rest]) => Press(keystroke(chord).map_err(|message| { pos: at, message })?, times(rest, pos)?)
		("type", [Text(text, _)]) if !text.is_empty() => Type(text)
		("type", [Text(text, _), Sym("size", _)]) => TypeSize(text)
		("scroll", [at, Int(across, _), Int(down, _)]) => Scroll(locator(at)?, across, down)
		("drag", [at, Int(across, _), Int(down, _)]) => Drag(locator(at)?, across, down)
		("drop-files", [at, _, ..]) => DropFiles(locator(at)?, files(args.drop_first(1))?)
		("paste-files", [_, ..]) => PasteFiles(files(args)?)
		("appearance", [Sym("dark", _)]) => Appearance(Dark)
		("appearance", [Sym("light", _)]) => Appearance(Light)
		("screenshot", [Text(name, at)]) => if (is_file_stem(name)) Screenshot(name) else return Err({ pos: at, message: "a screenshot's name has letters, digits, - and _, and is not \"failure\"" })
		("advance-time", [Int(ms, _)]) if ms > 0 => World(AdvanceTime(natural(ms)))
		("write-file", [Text(path, _), Text(text, _), .. as rest]) => World(WriteFile(path, text, numbered(path, rest, pos)?))
		("copy-file", [Text(from, _), Text(to, _), .. as rest]) => World(CopyFile(from, to, numbered(to, rest, pos)?))
		("copy-recording", [Text(name, _), Text(to, _)]) => World(CopyRecording(name, to))
		("remove-file", [Text(path, _)]) => World(RemoveFile(path))
		("files", [_, ..]) => World(Files(files(args)?))
		("folder", [Text(path, _)]) => World(Folder(path))
		("save-file-at", [Text(path, _)]) => World(SaveFileAt(path))
		("cancel-files", []) => World(CancelFiles)
		("cancel-save-file", []) => World(CancelSaveFile)
		("close-window", []) => World(CloseWindow)
		("leave", []) => World(Leave)
		("stay", []) => World(Stay)
		("stub-http", [Text(url, _), Sym(":raw", _), Text(raw, _)]) => World(StubRaw(url, raw))
		("stub-http", [Text(url, _), Sym(":status", _), Int(status, _), .. as rest]) if status >= 200 and status <= 999 => World(StubHttp(url, stub(rest, { status: natural(status), headers: [], body: "" }, pos)?))
		("fail-http", [Text(url, _), Sym(":kind", _), Text(kind, _)]) => World(FailHttp(url, kind))
		("expect-file", [Text(path, _), Text(text, _)]) => ExpectFile(path, text)
		("expect-request", [Text(line, _), .. as rest]) => {
			{ headers, body, .. } = stub(rest, { status: 0, headers: [], body: "" }, pos)?
			ExpectRequest(line, { headers, body })
		}
		("expect-clipboard", [Text(text, _)]) => ExpectClipboard(text)
		("expect-opened", [Text(text, _)]) => ExpectOpened(text)
		("expect-ended", []) => ExpectEnded
		("await", [at]) => Await(locator(at)?)
		("await-jobs", []) => AwaitJobs
		("expect-visible", [at]) => ExpectVisible(locator(at)?)
		("expect-absent", [at]) => ExpectAbsent(locator(at)?)
		("expect-count", [at, Int(count, _)]) if count >= 0 => ExpectCount(locator(at)?, natural(count))
		("expect-text", [at, Text(text, _)]) => ExpectText(locator(at)?, text)
		("expect-disabled", [at, Sym("true", _)]) => ExpectDisabled(locator(at)?, Bool.True)
		("expect-disabled", [at, Sym("false", _)]) => ExpectDisabled(locator(at)?, Bool.False)
		("expect-value", [at, Text(text, _)]) => ExpectValue(locator(at)?, text)
		("expect-expanded", [at, Sym("true", _)]) => ExpectExpanded(locator(at)?, Bool.True)
		("expect-expanded", [at, Sym("false", _)]) => ExpectExpanded(locator(at)?, Bool.False)
		("expect-focused", [at]) => ExpectFocused(locator(at)?)
		("expect-dump", [want]) => ExpectTree([], tree(want, sexp))
		("expect-tree", [at, want]) => ExpectTree(locator(at)?, tree(want, sexp))
		("expect-query", [at, Text(query, _), Text(first, _), .. as rest]) => ExpectQuery(locator(at)?, asked(rest, { query, captures: [first], id: "", texts: [], least: Whole }, pos)?)
		("expect-work", [_, ..]) => ExpectWork(args.map_try(rule)?)
		("expect-growth", [Sym("constant", _)]) => ExpectGrowth(Constant)
		("expect-growth", [Sym("linear", _)]) => ExpectGrowth(Linear)
		_ => return match forms.find_first(|form| form.starts_with("(${verb} ") or form == "(${verb})") {
			Ok(form) => wrong(form)
			Err(_) => Err({ pos, message: "there is no step ${Sexp.quote(verb)}; the steps are ${Str.join_with(forms.map(|form| form.drop_prefix("(").drop_suffix(")").split_on(" ").first() ?? ""), ", ")}" })
		}
	}
	Ok({ pos, text: Sexp.render(sexp), op })
}

forms : List(Str)
forms = [
	"(click LOCATOR) or (click LOCATOR :times N)",
	"(hover LOCATOR)",
	"(press \"KEYS\") or (press \"KEYS\" :times N)",
	"(type \"TEXT\") or (type \"TEXT\" size)",
	"(scroll LOCATOR ACROSS DOWN)",
	"(drag LOCATOR ACROSS DOWN)",
	"(appearance dark) or (appearance light)",
	"(screenshot \"NAME\")",
	"(advance-time MILLISECONDS)",
	"(write-file \"PATH\" \"TEXT\") or (write-file \"PATH #\" \"TEXT\" :times N)",
	"(copy-file \"FILE OF THE APPLICATION\" \"PATH\") or (copy-file \"FILE\" \"PATH #\" :times N)",
	"(copy-recording \"NAME\" \"PATH\")",
	"(remove-file \"PATH\")",
	"(files \"PATH\" …)",
	"(folder \"PATH\")",
	"(save-file-at \"PATH\")",
	"(cancel-files)",
	"(cancel-save-file)",
	"(close-window)",
	"(leave)",
	"(stay)",
	"(stub-http \"URL\" :status N :headers ((\"NAME\" \"VALUE\") …) :body \"TEXT\") or (stub-http \"URL\" :raw \"BYTES\")",
	"(fail-http \"URL\" :kind \"KIND\")",
	"(await LOCATOR)",
	"(await-jobs)",
	"(expect-file \"PATH\" \"TEXT\")",
	"(expect-request \"METHOD URL\" :headers ((\"NAME\" \"VALUE\") …) :body \"TEXT\")",
	"(expect-clipboard \"TEXT\")",
	"(expect-opened \"URL OR FILE NAME\")",
	"(expect-ended)",
	"(expect-visible LOCATOR)",
	"(expect-absent LOCATOR)",
	"(expect-count LOCATOR N)",
	"(expect-text LOCATOR \"TEXT\")",
	"(expect-value LOCATOR \"TEXT\")",
	"(expect-expanded LOCATOR true) or (expect-expanded LOCATOR false)",
	"(expect-disabled LOCATOR true) or (expect-disabled LOCATOR false)",
	"(expect-focused LOCATOR)",
	"(expect-dump TREE)",
	"(expect-tree LOCATOR TREE)",
	"(expect-query LOCATOR \"QUERY\" \"RECORDING\" …), with :id \"SQL\" and :part N",
	"(expect-work (COUNTER <= N) …), with <=, = or >=",
	"(expect-growth constant) or (expect-growth linear)",
]

## What follows the first capture of an `expect-query`.
asked = |rest, query, pos|
	match rest {
		[] => Ok(query)
		[Text(name, _), .. as more] if query.id.is_empty() and query.least == Whole => asked(more, { ..query, captures: query.captures.append(name) }, pos)
		[Sym(":id", _), Text(sql, _), .. as more] => asked(more, { ..query, id: sql }, pos)
		[Sym(":part", _), Int(n, _), .. as more] if n > 0 => asked(more, { ..query, least: Part(natural(n)) }, pos)
		_ => Err({ pos, message: "after the recordings come :id \"SQL\" for a query about one row, and :part N when only N texts or more of the answer have to be in sight" })
	}

## The end of an answer or a request: its headers and its body, both optional.
stub = |rest, answer, pos|
	match rest {
		[] => Ok(answer)
		[Sym(":headers", _), Form(pairs, _), .. as more] if answer.headers.is_empty() => {
			headers = pairs.map_try(
				|pair| match pair {
					Form([Text(name, _), Text(value, _)], _) => Ok((name, value))
					other => Err({ pos: Sexp.pos_of(other), message: "a header is (\"NAME\" \"VALUE\")" })
				},
			)?
			stub(more, { ..answer, headers }, pos)
		}
		[Sym(":body", _), Text(body, _)] => Ok({ ..answer, body })
		_ => Err({ pos, message: "write :headers ((\"NAME\" \"VALUE\") …), then :body \"TEXT\"" })
	}

times : List(Sexp), Sexp.Pos -> Try(Spec.Times, Sexp.Problem)
times = |rest, pos|
	match rest {
		[] => Ok(Times(1))
		[Sym(":times", _), Sym("size", _)] => Ok(EachSize)
		[Sym(":times", _), Int(n, _)] if n > 0 => Ok(Times(natural(n)))
		_ => Err({ pos, message: "a step repeats with :times N, or with :times size for the size of the run" })
	}

## A stored value. One that repeats has the number of each time for its `#`.
stored_value = |{ value, often, .. }, size| match often {
	Once => value
	Repeated(repeats) => {
		var $all = []
		while $all.len() < counted(repeats, size) {
			$all = $all.append(value.replace_each("#", ($all.len() + 1).to_str()))
		}
		Str.join_with($all, "")
	}
}

## As `times`, for a step that makes files. More than one needs a name for each.
numbered : Str, List(Sexp), Sexp.Pos -> Try(Spec.Times, Sexp.Problem)
numbered = |path, rest, pos| match (times(rest, pos)?, path.contains("#")) {
	(Times(1), Bool.False) => Ok(Times(1))
	(_, Bool.False) => Err({ pos, message: "each of several files needs a name, so put a # in the path, which becomes its number" })
	(often, Bool.True) => Ok(often)
}

## The tree and its bytes in the file, so that `--update` can replace it.
tree : Sexp, Sexp -> Spec.Tree
tree = |want, whole| {
	end = match whole {
		Form(_, span) => span.end
		_ => 0
	}
	match want {
		Form(_, span) => { want, start: span.start, end: span.end, column: span.pos.column }
		# An atom is the last item, so it ends where the closing parenthesis is.
		_ => { want, start: end - 1 - Sexp.render(want).count_utf8_bytes(), end: end - 1, column: Sexp.pos_of(want).column }
	}
}

rule : Sexp -> Try(Spec.Rule, Sexp.Problem)
rule = |sexp|
	match sexp {
		Form([Sym(counter, pos), Sym(word, at), Int(count, _)], _) if count >= 0 => {
			if !Spec.counters.contains(counter) {
				return Err({ pos, message: "there is no counter ${Sexp.quote(counter)}; the counters are ${Str.join_with(Spec.counters, ", ")}" })
			}
			bound = match word {
				"<=" => AtMost
				"=" => Exactly
				">=" => AtLeast
				_ => return Err({ pos: at, message: "a count is bounded with <=, = or >=" })
			}
			Ok({ counter, bound, count: natural(count) })
		}
		other => Err({ pos: Sexp.pos_of(other), message: "a count is bounded as (commands <= 4)" })
	}

locator : Sexp -> Try(Spec.Loc, Sexp.Problem)
locator = |sexp|
	match sexp {
		Form([Sym("within", _), outer, inner], _) => Ok(locator(outer)?.concat(locator(inner)?))
		Form([Sym(role, _)], _) => Ok([{ role, name: Any, nth: Only }])
		Form([Sym(role, _), Int(n, _)], _) if n > 0 => Ok([{ role, name: Any, nth: Nth(natural(n)) }])
		Form([Sym(role, _), Text(name, _)], _) => Ok([{ role, name: Named(name), nth: Only }])
		Form([Sym(role, _), Text(name, _), Int(n, _)], _) if n > 0 => Ok([{ role, name: Named(name), nth: Nth(natural(n)) }])
		other => Err({ pos: Sexp.pos_of(other), message: "a locator is (ROLE), (ROLE \"NAME\"), (ROLE N), (ROLE \"NAME\" N) or (within LOCATOR LOCATOR), where N counts from 1" })
	}

is_file_stem : Str -> Bool
is_file_stem = |name|
	!name.is_empty()
		and name.with_ascii_lowercased() != "failure"
		and name.to_utf8().all(|b| (b >= 'a' and b <= 'z') or (b >= 'A' and b <= 'Z') or (b >= '0' and b <= '9') or b == '-' or b == '_')

## `ctrl+shift+ArrowUp` as the host reads keystrokes, `ctrl-shift-up`.
keystroke : Str -> Try(Str, Str)
keystroke = |chord| {
	plus = chord == "+" or chord.ends_with("++")
	parts = (if (plus) chord.drop_suffix("+") else chord).split_on("+")
	key = if (plus) "+" else parts.last() ?? ""
	held = parts.drop_last(1).map_try(
		|word| match word {
			"ctrl" | "alt" | "shift" | "cmd" => Ok(word)
			"primary" => Ok("secondary")
			_ => Err("${Sexp.quote(word)} is not a modifier; they are ctrl, alt, shift, cmd and primary, which is cmd on a Mac and ctrl elsewhere")
		},
	)?
	name = match keys.find_first(|(known, _)| known == key) {
		Ok((_, word)) => word
		Err(_) =>
			if key.count_utf8_bytes() == 1 or is_function_key(key) {
				key.with_ascii_lowercased()
			} else {
				return Err("${Sexp.quote(key)} is not a key; a key is one character, F1 to F24, or ${Str.join_with(keys.map(|(known, _)| known), ", ")}")
			}
	}
	Ok(Str.join_with(held.append(name), "-"))
}

is_function_key : Str -> Bool
is_function_key = |key|
	key.starts_with("F")
		and match U64.from_str(key.drop_prefix("F")) {
			Ok(n) => n >= 1 and n <= 24
			Err(_) => Bool.False
		}

keys : List((Str, Str))
keys = [
	("ArrowUp", "up"),
	("ArrowDown", "down"),
	("ArrowLeft", "left"),
	("ArrowRight", "right"),
	("Enter", "enter"),
	("Escape", "escape"),
	("Tab", "tab"),
	("Space", "space"),
	("Backspace", "backspace"),
	("Delete", "delete"),
	("Home", "home"),
	("End", "end"),
	("PageUp", "pageup"),
	("PageDown", "pagedown"),
]

# ---------------------------------------------------------------- lowering

lowered : Spec.Op, U64, { shots : Str, home : Str, kept : List((Str, Str)) } -> List(Str)
lowered = |op, size, { shots, home, kept }| {
	repeated = |often, words| {
		n = counted(often, size)
		if (n == 1) words else ["repeat", n.to_str()].concat(words)
	}
	match op {
		Click(at, often) => repeated(often, ["click"].concat(parts(at)))
		Hover(at) => ["hover"].concat(parts(at))
		Press(chord, often) => repeated(often, ["press", chord])
		Await(at) => ["await"].concat(parts(at))
		AwaitJobs => ["await-jobs"]
		Type(text) => ["type", text]
		TypeSize(text) => ["type", "${text}${size.to_str()}"]
		Scroll(at, across, down) => ["scroll", across.to_str(), down.to_str()].concat(parts(at))
		Drag(at, across, down) => ["drag", across.to_str(), down.to_str()].concat(parts(at))
		DropFiles(at, paths) => ["drop-files", paths.len().to_str()].concat(paths).concat(parts(at))
		PasteFiles(paths) => ["paste-files"].concat(paths)
		Appearance(Dark) => ["appearance", "dark"]
		Appearance(Light) => ["appearance", "light"]
		Screenshot(name) => ["capture", "${shots}/${name}.png"]
		World(world) => lowered_world(world, size, { home, kept })
		ExpectFile(path, _) => ["read-file", path]
		ExpectRequest(_, { headers, .. }) => ["request"].concat(headers.map(|(name, _)| name))
		ExpectClipboard(_) => ["clipboard"]
		ExpectOpened(_) => ["opened"]
		ExpectEnded => ["ended"]
		ExpectVisible(at) | ExpectAbsent(at) | ExpectCount(at, _) | ExpectText(at, _) | ExpectValue(at, _) | ExpectExpanded(at, _) | ExpectDisabled(at, _) | ExpectFocused(at) => ["find"].concat(parts(at))
		ExpectTree(at, _) | ExpectQuery(at, _) => ["tree"].concat(parts(at))
		ExpectWork(_) => ["work"]
		ExpectGrowth(Constant) => ["work", "constant"]
		ExpectGrowth(Linear) => ["work", "linear"]
	}
}

counted : Spec.Times, U64 -> U64
counted = |often, size| match often {
	Times(count) => count
	EachSize => size
}

lowered_world : Spec.World, U64, { home : Str, kept : List((Str, Str)) } -> List(Str)
lowered_world = |world, size, { home, kept }|
	match world {
		AdvanceTime(ms) => ["advance-time", ms.to_str()]
		WriteFile(path, text, often) => ["write-file", path, text, counted(often, size).to_str()]
		CopyFile(from, to, often) => ["copy-file", "${home}/${from}", to, counted(often, size).to_str()]
		CopyRecording(name, to) => ["copy-file", (kept.find_first(|(known, _)| known == name) ?? ("", "")).1, to, "1"]
		RemoveFile(path) => ["remove-file", path]
		Files(paths) => ["files"].concat(paths)
		Folder(path) => ["folder", path]
		SaveFileAt(path) => ["save-file-at", path]
		CancelFiles => ["cancel-files"]
		CancelSaveFile => ["cancel-save-file"]
		CloseWindow => ["close-window"]
		Leave => ["leave"]
		Stay => ["stay"]
		StubHttp(url, { status, headers, body }) => ["stub-http", url, status.to_str(), body].concat(headers.map(|(name, value)| [name, value]).join())
		StubRaw(url, raw) => ["stub-raw", url, raw]
		FailHttp(url, kind) => ["fail-http", url, kind]
	}

## Two fields for each part: the role, with `*` for any name and `#N` for the
## Nth of several, and the name.
parts : Spec.Loc -> List(Str)
parts = |loc|
	loc.map(
		|{ role, name, nth }| {
			(any, text) = match name {
				Any => ("*", "")
				Named(given) => ("", given)
			}
			placed = match nth {
				Only => ""
				Nth(n) => "#${n.to_str()}"
			}
			["${role}${any}${placed}", text]
		},
	).join()

fields : List(Str) -> Str
fields = |words| Str.join_with(words.map(|word| word.replace_each("\\", "\\\\").replace_each("\t", "\\t").replace_each("\n", "\\n")), "\t")

# ------------------------------------------------------------------- tests

lines_of : Str -> List(Str)
lines_of = |source|
	match Spec.parse(source) {
		Ok(parsed) => Spec.lower(parsed, { file: "a", size: Spec.runs(parsed).first() ?? Whole, shots: "out", home: "/app", kept: parsed.recordings.map(|{ name, .. }| (name, "/kept/${name}.db")) }).input.split_on("\n").drop_first(2).drop_last(1)
		Err({ pos, message }) => ["${pos.line.to_str()}:${pos.column.to_str()}: ${message}"]
	}

in_steps : Str -> Str
in_steps = |steps| Str.join_with(lines_of("(test \"t\" (steps ${steps}))"), "|").replace_each("1:18\t", "")

expect in_steps("(click (button \"Save\"))") == "click\tbutton\tSave"
expect in_steps("(click (within (group \"A\\tB\") (button 2)) :times 3)") == "repeat\t3\tclick\tgroup\tA\\tB\tbutton*#2\t"
expect in_steps("(expect-text (text \"1\" 2) \"1\")") == "find\ttext#2\t1"
expect in_steps("(press \"ctrl+shift+ArrowUp\")") == "press\tctrl-shift-up"
expect in_steps("(press \"primary++\")") == "press\tsecondary-+"
expect in_steps("(type \"a\" size)").contains("needs (sizes SMALL MEDIUM LARGE)")
expect in_steps("(type \"a\\tb\")") == "type\ta\\tb"
expect in_steps("(scroll (list) 0 -40) (drag (slider \"Size\") 30 0)") == "scroll\t0\t-40\tlist*\t|1:40\tdrag\t30\t0\tslider\tSize"
expect in_steps("(appearance blue)").contains("write this step as (appearance dark) or (appearance light)")
expect in_steps("(expect-tree (row) _)") == "tree\trow*\t"
expect in_steps("(screenshot \"first\")") == "capture\tout/first.png"
expect in_steps("(expect-work (turns = 1) (commands <= 4))") == "work"

## Steps move the world outside.
expect in_steps("(files \"a\" \"b/c\")") == "files\ta\tb/c"
expect in_steps("(write-file \"a\" \"b\")") == "write-file\ta\tb\t1"
expect in_steps("(copy-file \"fixture/a.db\" \"b/#.db\" :times 3)") == "copy-file\t/app/fixture/a.db\tb/#.db\t3"
expect in_steps("(write-file \"a\" \"b\" :times 3)").contains("put a # in the path")
expect in_steps("(write-file \"#\" \"b\" :times size)").contains("needs (sizes SMALL MEDIUM LARGE)")
expect in_steps("(cancel-files)") == "cancel-files"
expect in_steps("(await-jobs)") == "await-jobs"
expect in_steps("(await-jobs (text))").contains("write this step as (await-jobs)")
expect in_steps("(stub-http \"http://a.test/\" :status 200 :headers ((\"A\" \"b\")) :body \"c\")") == "stub-http\thttp://a.test/\t200\tc\tA\tb"
expect in_steps("(stub-http \"http://a.test/\" :status 204)") == "stub-http\thttp://a.test/\t204\t"
expect in_steps("(stub-http \"http://a.test/\" :status 200 :body 1)").contains("then :body")
expect in_steps("(expect-request \"POST http://a.test/\" :headers ((\"A\" \"b\")) :body \"c\")") == "request\tA"
expect in_steps("(expect-file \"a\" \"b\")") == "read-file\ta"
expect in_steps("(leave 1)").contains("write this step as (leave)")
expect lines_of("(test \"t\" (setup (env \"NAME\" \"x\") (live-effects http)) (steps (stay)))") == ["env\tNAME\tx", "live-effects\thttp", "1:63\tstay"]
expect lines_of("(test \"t\" (setup (window 640 400)) (steps (stay)))") == ["window\t640\t400", "1:43\tstay"]
expect lines_of("(test \"t\" (setup (window 64 400)) (steps (stay)))") == ["1:19: a window is 100 to 10000 wide and high"]
expect lines_of("(test \"t\" (setup (server \"a.test:80\" \"fixture/s.py\" \"slow\")) (steps (stay)))") == ["server\ta.test:80\t/app/fixture/s.py\tslow", "1:69\tstay"]
expect lines_of("(test \"t\" (setup (server \"a.test:80\" \"s.py\" size)) (steps (stay)))").first().map_ok(|line| line.contains("needs (sizes")) == Ok(Bool.True)

## A mistake is named where it is, with what to write.
expect in_steps("(clik (button \"a\"))").contains("there is no step \"clik\"; the steps are click, hover")
expect in_steps("(click)").contains("write this step as (click LOCATOR)")
expect in_steps("(press \"hyper+a\")").contains("1:25: \"hyper\" is not a modifier")
expect in_steps("(press \"Up\")").contains("\"Up\" is not a key")
expect in_steps("(expect-work (turn = 1))").contains("there is no counter \"turn\"")
expect in_steps("(click (button \"a\") :times size)").contains("needs (sizes SMALL MEDIUM LARGE)")
expect in_steps("(expect-growth constant)").contains("compares three sizes")
expect in_steps("(screenshot \"a\") (screenshot \"A\")").contains("two screenshots have one name")

expect lines_of("(test \"t\" (setup (storage \"a\" \"n#;\" :times 3) (storage \"b\" \"#\")) (steps (stay)))").take_first(2) == ["storage\ta\tn1;n2;n3;", "storage\tb\t#"]
expect lines_of("(test \"t\" (setup (storage \"a\" \"n#;\" :times size)) (steps (stay)))").first().map_ok(|line| line.contains("needs (sizes")) == Ok(Bool.True)

## A sized test runs at each size, with the size in storage.
expect {
	source = "(test \"t\" (setup (peers \"../b\") (sizes \"rows\" 2 4 8))\n  (steps (click (button \"a\") :times size) (expect-growth linear)))"
	Spec.parse(source).map_ok(|parsed| (parsed.peers, Spec.runs(parsed))) == Ok((["../b"], [Size(2), Size(4), Size(8)]))
		and lines_of(source) == ["storage\trows\t2", "2:10\trepeat\t2\tclick\tbutton\ta", "2:43\twork\tlinear"]
}
expect Spec.parse("(test \"t\" (setup (sizes 8 4 2)) (steps (hover (a))))").is_err()
expect Spec.parse("(test \"t\" (setup (sizes 1 2 4)) (steps (hover (a))))").is_err()

## Layout and comments leave the digest as it is.
expect {
	digest = |source| Spec.parse(source).map_ok(|parsed| parsed.digest)
	digest("(test \"t\" (steps (hover (a))))") == digest("; why\n(test \"t\"\n  (steps (hover (a))))")
		and digest("(test \"t\" (steps (hover (a))))") != digest("(test \"t\" (steps (hover (b))))")
}

## A recording is copied from where the tool kept it. A query needs one that the
## setup has.
expect {
	steps = |options, rest| "(test \"t\" (setup (recording \"a\" \"../b\" \"c\"${options}))\n  (steps ${rest}))"
	lines_of(steps(" :stopped", "(copy-recording \"a\" \"x.db\")")) == ["2:10\tcopy-file\t/kept/a.db\tx.db\t1"]
		and lines_of(steps("", "(expect-query (list \"T\") \"tick\" \"a\" :id \"SELECT 1\" :part 9)")) == ["2:10\ttree\tlist\tT"]
		and Str.join_with(lines_of(steps("", "(copy-recording \"b\" \"x.db\")")), "").contains("has no (recording \"b\"")
		and Str.join_with(lines_of(steps(" :size size", "(stay)")), "").contains("needs (sizes SMALL MEDIUM LARGE)")
}
