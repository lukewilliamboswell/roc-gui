import observatory.Pack
import Version

## The command line. Pure: `parse` says what to do, or why it can't be done.
Command := [].{

	Test : { apps : List(Str), window : Bool, specs : List(Str), jobs : [Fitting, Jobs(U64)], update : Bool, check : Bool, opt : Str }

	Film : { path : Str, spec : Str, output : Str, opt : Str }

	## With `specs` the tool drives the application, and without it a person does.
	Record : { path : Str, specs : [Person, All, Named(List(Str))], window : Bool, opt : Str, output : Str }

	## `id` is the tick or the frame that the query is about.
	Query : [Overview, Named({ name : Str, id : Str })]

	Parsed : [
		Help(Str),
		Test(Test),
		Build({ path : Str, opt : Str, output : [Default, To(Str)] }),

		## `site` holds the files of a page already.
		BuildWeb({ path : Str, opt : Str, site : Str }),
		Dev({ path : Str, opt : Str }),
		Film(Film),
		Record(Record),
		Query({ capture : Str, query : Query }),
		Compare({ before : Str, after : Str }),
		Growth({ small : Str, medium : Str, large : Str }),
	]

	## Where everything that the tool makes goes, in the current directory.
	made : Str
	made = ".gui"

	parse : List(Str) -> Try(Parsed, Str)
	parse = |args|
		match args {
			[] | ["help"] | ["--help"] | ["-h"] => Ok(Help("${Version.said}\n\n${usage}"))
			["version"] | ["--version"] => Ok(Help("${Version.said}\n"))
			["help", topic] => help(topic)
			[topic, "--help"] | [topic, "-h"] => help(topic)
			["test", .. as rest] => test(rest)
			["build", .. as rest] => {
				{ given, plain } = options(rest, [Takes("--opt"), Takes("--output"), Takes("--web")])?
				path = one_app(plain)?
				match (last(given, "--web"), last(given, "--output")) {
					(Ok(_), Ok(_)) => Err("--web says where the page is, so it goes without --output")
					# People download a page, so it is small unless they say otherwise.
					(Ok(site), _) => Ok(BuildWeb({ path, opt: opt([("--opt", "size")].concat(given))?, site }))
					(_, Ok(file)) => Ok(Build({ path, opt: opt(given)?, output: To(file) }))
					_ => Ok(Build({ path, opt: opt(given)?, output: Default }))
				}
			}
			["dev", .. as rest] => {
				{ given, plain } = options(rest, [Takes("--opt")])?
				Ok(Dev({ path: one_app(plain)?, opt: opt(given)? }))
			}
			["film", .. as rest] => {
				{ given, plain } = options(rest, [Takes("--opt")])?
				match plain {
					[path, spec, output] if output.ends_with(".png") => Ok(Film({ path, spec, output, opt: opt(given)? }))
					[_, _, _] => Err("a film is an animated PNG, so its name ends in .png")
					_ => Err("write this command as gui film APP SPEC OUTPUT.png")
				}
			}
			["observe", "record", .. as rest] => record(rest)
			["observe", "query"] | ["observe", "query", "--list"] => Ok(Help(listing))
			["observe", "query", capture] => Ok(Query({ capture, query: Overview }))
			["observe", "query", capture, name] if Pack.needs_id(name) => Err("${name} is about one ${name}; write its number, as in `gui observe query ${capture} ${name} 12`")
			["observe", "query", capture, name] if Pack.names.contains(name) => Ok(Query({ capture, query: Named({ name, id: "" }) }))
			["observe", "query", capture, name, id] if Pack.needs_id(name) and U64.from_str(id).is_ok() => Ok(Query({ capture, query: Named({ name, id }) }))
			["observe", "query", _, name, ..] => Err(if (Pack.names.contains(name)) "write one of\n${observe_usage}" else "there is no query ${name}; the queries are ${Str.join_with(Pack.names, ", ")}")
			["observe", "compare", before, after] => Ok(Compare({ before, after }))
			["observe", "growth", small, medium, large] => Ok(Growth({ small, medium, large }))
			["observe", ..] => Err("write one of\n${observe_usage}")
			[word, ..] => Err("there is no command ${word}\n\n${usage}")
		}
}

help : Str -> Try(Command.Parsed, Str)
help = |topic|
	match topic {
		"test" => Ok(Help(test_usage))
		"build" => Ok(Help(build_usage))
		"dev" => Ok(Help(dev_usage))
		"film" => Ok(Help(film_usage))
		"observe" => Ok(Help(observe_usage))
		_ => Err("there is no command ${topic}\n\n${usage}")
	}

usage : Str
usage =
	\\Build, run, test, film and observe roc-gui applications.
	\\
	\\  gui test [APP …]       run the specifications beside each application
	\\  gui dev [APP]          run an application, and again after each change
	\\  gui build [APP]        build an application, or a web page with --web
	\\  gui film APP SPEC FILE show a specification as an animated picture
	\\  gui observe …          record what a run costs, and read recordings
	\\  gui help COMMAND       say more about a command
	\\  gui version            say which release this tool belongs to
	\\
	\\APP is a directory with a main.roc, or a .roc file. Without one it is the
	\\current directory. What the tool makes goes to .gui in the current directory.
	\\
	\\It exits with 1 when an expectation failed, 2 when what it was given can't be
	\\used, and 70 on a defect of the application, the host or the tool.
	\\

test_usage : Str
test_usage =
	\\gui test [APP …]
	\\  --window       open a window for each run, one after the other
	\\  --spec NAME    only specs/NAME.scm; repeat it for more
	\\  --jobs N       runs at once, in place of what fits this machine
	\\  --update       rewrite the trees that specifications expect
	\\  --check        only read the specifications
	\\  --opt LEVEL    dev (the default), size or speed
	\\

build_usage : Str
build_usage =
	\\gui build [APP]
	\\  --opt LEVEL    dev (the default), size or speed
	\\  --output FILE  where to put it, in place of .gui/build
	\\  --web SITE     build it for a browser, into the page in the folder SITE
	\\
	\\SITE holds the files of roc-gui-web-VERSION.zip, which each release has. The
	\\build adds the application and the files that it ships, and takes the place of
	\\the last one there. Its --opt is size unless you give one. Any web server can
	\\offer SITE.
	\\

dev_usage : Str
dev_usage =
	\\gui dev [APP]
	\\  --opt LEVEL    dev (the default), size or speed
	\\
	\\It watches the .roc files in the application's directory. A version that does
	\\not build leaves the last one running. Close the window to end.
	\\

film_usage : Str
film_usage =
	\\gui film APP SPEC OUTPUT.png
	\\  --opt LEVEL    dev (the default), size or speed
	\\
	\\It runs APP/specs/SPEC.scm without a display and shows it as an animated PNG,
	\\with a pointer. The film rests where the specification says what to expect.
	\\

listing : Str
listing = {
	width = Pack.names.fold(0, |most, name| if (name.count_utf8_bytes() > most) name.count_utf8_bytes() else most)
	lines = Pack.all.map(|{ name, question, .. }| "  ${name}${Str.repeat(" ", width - name.count_utf8_bytes() + 2)}${question}")
	"${Str.join_with(lines, "\n")}\n"
}

observe_usage : Str
observe_usage =
	\\gui observe record [APP]                   you drive it, until you close it
	\\gui observe record [APP] --spec NAME       a specification drives it
	\\gui observe record [APP] --all             each specification drives it
	\\  --window       open a window for a specification too
	\\  --output DIR   where captures go, in place of .gui/captures
	\\  --opt LEVEL    dev (the default), size or speed
	\\gui observe query CAPTURE [QUERY]          an overview, or one query
	\\gui observe query CAPTURE tick NUMBER     one tick, or one `frame`
	\\gui observe query --list                   the queries
	\\gui observe compare BEFORE AFTER           two captures side by side
	\\gui observe growth SMALL MEDIUM LARGE      judge a specification's three sizes
	\\

test : List(Str) -> Try(Command.Parsed, Str)
test = |args| {
	{ given, plain } = options(args, [Is("--window"), Is("--update"), Is("--check"), Takes("--spec"), Takes("--jobs"), Takes("--opt")])?
	jobs = match last(given, "--jobs") {
		Err(_) => Fitting
		Ok(text) => match U64.from_str(text) {
			Ok(n) if n > 0 => Jobs(n)
			_ => return Err("--jobs takes a number above zero")
		}
	}
	window = is_given(given, "--window")
	if window and jobs != Fitting {
		return Err("--window runs one application at a time, so it has no --jobs")
	}
	Ok(Test({ apps: if (plain.is_empty()) ["."] else plain, window, specs: all(given, "--spec"), jobs, update: is_given(given, "--update"), check: is_given(given, "--check"), opt: opt(given)? }))
}

record : List(Str) -> Try(Command.Parsed, Str)
record = |args| {
	{ given, plain } = options(args, [Is("--window"), Is("--all"), Takes("--spec"), Takes("--output"), Takes("--opt")])?
	named = all(given, "--spec")
	specs = if is_given(given, "--all") {
		if !named.is_empty() {
			return Err("--all records every specification, so it goes without --spec")
		}
		All
	} else if named.is_empty() {
		if is_given(given, "--window") {
			return Err("without --spec or --all you drive the application, which always has a window")
		}
		Person
	} else {
		Named(named)
	}
	output = last(given, "--output") ?? "${Command.made}/captures"
	Ok(Record({ path: one_app(plain)?, specs, window: is_given(given, "--window"), opt: opt(given)?, output }))
}

one_app : List(Str) -> Try(Str, Str)
one_app = |plain|
	match plain {
		[] => Ok(".")
		[only] => Ok(only)
		_ => Err("this command takes one application")
	}

opt : List((Str, Str)) -> Try(Str, Str)
opt = |given| {
	level = last(given, "--opt") ?? "dev"
	if (["dev", "size", "speed"].contains(level)) Ok(level) else Err("--opt takes dev, size or speed")
}

## Tell options from the rest, in any order.
options : List(Str), List([Is(Str), Takes(Str)]) -> Try({ given : List((Str, Str)), plain : List(Str) }, Str)
options = |args, known| {
	var $given = []
	var $plain = []
	var $rest = args
	while !$rest.is_empty() {
		match $rest {
			[word, .. as after] => {
				if known.contains(Is(word)) {
					$given = $given.append((word, ""))
					$rest = after
				} else if known.contains(Takes(word)) {
					match after {
						[value, .. as others] => {
							$given = $given.append((word, value))
							$rest = others
						}
						[] => return Err("${word} needs a value")
					}
				} else if word.starts_with("-") {
					names = known.map(
						|option| match option {
							Is(name) | Takes(name) => name
						},
					)
					return Err("there is no option ${word} here; the options are ${Str.join_with(names, ", ")}")
				} else {
					$plain = $plain.append(word)
					$rest = after
				}
			}
			[] => {}
		}
	}
	Ok({ given: $given, plain: $plain })
}

all : List((Str, Str)), Str -> List(Str)
all = |given, name| given.keep_if(|(word, _)| word == name).map(|(_, value)| value)

is_given : List((Str, Str)), Str -> Bool
is_given = |given, name| given.any(|(word, _)| word == name)

last : List((Str, Str)), Str -> Try(Str, [ListWasEmpty])
last = |given, name| all(given, name).last()

# ------------------------------------------------------------------- tests

expect Command.parse(["test"]) == Ok(Test({ apps: ["."], window: Bool.False, specs: [], jobs: Fitting, update: Bool.False, check: Bool.False, opt: "dev" }))

expect Command.parse(["test", "a", "--spec", "x", "b", "--jobs", "2", "--spec", "y"]) == Ok(Test({ apps: ["a", "b"], window: Bool.False, specs: ["x", "y"], jobs: Jobs(2), update: Bool.False, check: Bool.False, opt: "dev" }))

expect Command.parse(["test", "--jobs", "0"]) == Err("--jobs takes a number above zero")

expect Command.parse(["test", "--windw"]).map_err(|message| message.starts_with("there is no option --windw here")) == Err(Bool.True)

expect Command.parse(["build", "a", "b"]) == Err("this command takes one application")

expect Command.parse(["build", "a", "--opt", "fast"]) == Err("--opt takes dev, size or speed")

expect Command.parse(["build", "a", "--web", "site"]) == Ok(BuildWeb({ path: "a", opt: "size", site: "site" }))

expect Command.parse(["build", "--web", "site", "--opt", "dev"]) == Ok(BuildWeb({ path: ".", opt: "dev", site: "site" }))

expect Command.parse(["build", "a", "--web", "site", "--output", "a"]).is_err()

expect Command.parse(["film", "a", "tour", "a.png"]) == Ok(Film({ path: "a", spec: "tour", output: "a.png", opt: "dev" }))

expect [["a", "tour"], ["a", "tour", "a.gif"]].all(|rest| Command.parse(["film"].concat(rest)).is_err())

expect Command.parse(["observe", "record", "a"]) == Ok(Record({ path: "a", specs: Person, window: Bool.False, opt: "dev", output: ".gui/captures" }))

expect Command.parse(["observe", "record", "--all", "--spec", "x"]).is_err()

expect Command.parse(["observe", "query", "c.db", "nope"]).is_err()

expect Command.parse(["observe", "query", "c.db", "turns"]) == Ok(Query({ capture: "c.db", query: Named({ name: "turns", id: "" }) }))

expect Command.parse(["observe", "query", "c.db", "tick", "12"]) == Ok(Query({ capture: "c.db", query: Named({ name: "tick", id: "12" }) }))

expect [["tick"], ["tick", "a"], ["turns", "1"]].all(|rest| Command.parse(["observe", "query", "c.db"].concat(rest)).is_err())

expect Command.parse(["frobnicate"]).is_err()
