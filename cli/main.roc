## Build, run, test, film and observe roc-gui applications.
app [main!] {
	cli: platform "https://github.com/roc-lang/basic-cli/releases/download/0.29.0/9WyaGWRAjfxQYBS6Q1BkXR3F1mauDvLUzQDaQmLVAWWC.tar.zst",
	observatory: "../observatory/main.roc",
}

import cli.Cmd
import cli.Monotonic
import cli.OsStr
import cli.Path
import cli.Sleep
import cli.Stderr
import cli.Stdout
import App
import Command
import Reading
import Testing
import Web

main! = |args| {
	command = match Command.parse(args.map(OsStr.display)) {
		Ok(parsed) => parsed
		Err(message) => {
			Stderr.line!("gui: ${message}")?
			return Err(Exit(2))
		}
	}
	match perform!(command) {
		Ok(0) => Ok({})
		Ok(status) => Err(Exit(status))
		Err(Stop({ status, message })) => {
			# What failed to build has been said already.
			if !message.is_empty() {
				Stderr.line!("gui: ${message}")?
			}
			Err(Exit(status))
		}
		Err(Interrupted) => Err(Interrupted)
		Err(StdoutErr(_)) => Err(Exit(70))
	}
}

perform! : Command.Parsed => Try(I32, _)
perform! = |command|
	match command {
		Help(text) => {
			Stdout.write!(text)?
			Ok(0)
		}
		Test(asked) => test!(asked)
		Build({ path, opt, output }) => {
			found = App.find!(path)?
			program = match output {
				Default => App.program!(found)?
				To(file) => (Path.absolute!(Path.utf8(file)) ? |_| App.unusable("can't use ${file}")).display()
			}
			build!(found, program, Here, opt)?
			App.install!(program)?
			Stdout.line!("built ${program}")?
			Ok(0)
		}
		BuildWeb({ path, opt, site: given }) => {
			found = App.find!(path)?
			{ site, shipped } = Web.ready!(found, given)?
			program = Web.program(site)
			build!(found, program, Browser, opt)?
			App.install!(program)?
			Web.ship!(site, shipped)?
			Stdout.line!("built ${site}")?
			Ok(0)
		}
		Dev({ path, opt }) => {
			found = App.find!(path)?
			dev!(found, App.program!(found)?, opt)
		}
		Film(asked) => film!(asked)
		Record(asked) => record!(asked)
		Query({ capture, query }) => {
			Reading.query!(capture, query)?
			Ok(0)
		}
		Compare({ before, after }) => {
			Reading.compare!(before, after)?
			Ok(0)
		}
		Growth(captures) => Reading.growth!(captures)
	}

test! : Command.Test => Try(I32, _)
test! = |{ apps, window, specs, jobs, update, check, opt }| {
	began = Monotonic.now!()
	var $found = []
	for given in apps {
		$found = $found.append(App.find!(given)?)
	}
	plans = Testing.plans!($found, specs)?
	if check {
		Stdout.line!("${plural(plans.len(), "specification")} can be used")?
		return Ok(0)
	}
	options = { window, jobs, opt, capture: NoCapture, update: Bool.False }
	current = if update {
		Testing.update!(plans, options)?
		Testing.plans!($found, specs)?
	} else {
		plans
	}
	{ passed, skipped, failed, status, .. } = Testing.run!(current, options)?
	left = if (skipped == 0) "" else ", ${skipped.to_str()} skipped"
	Stdout.line!("\n${passed.to_str()} passed, ${failed.to_str()} failed${left} in ${seconds!(began)}")?
	Ok(status)
}

film! : Command.Film => Try(I32, _)
film! = |{ path, spec, output, opt }| {
	plans = Testing.plans!([App.find!(path)?], [spec])?
	for { file, parsed, .. } in plans {
		if parsed.sizes != Once {
			return Err(App.unusable("${file} runs at three sizes, and a film shows one run"))
		}
	}
	# Peers do the same, so the film is of the application itself.
	alone = plans.map(|plan| { ..plan, parsed: { ..plan.parsed, peers: [] } })
	{ status, .. } = Testing.run!(alone, { window: Bool.False, jobs: Fitting, opt, capture: Film(output), update: Bool.False })?
	Ok(status)
}

record! : Command.Record => Try(I32, _)
record! = |{ path, specs, window, opt, output }| {
	found = App.find!(path)?
	only = match specs {
		Person => {
			program = App.program!(found)?
			build!(found, program, Here, opt)?
			App.install!(program)?
			folder = "${output}/${found.key}"
			Path.create_all!(Path.utf8(folder)) ? |_| App.unusable("can't make the directory ${folder}")
			file = unused!("${folder}/person", 1)
			full = Path.absolute!(Path.utf8(file)) ? |_| App.unusable("can't use the directory ${folder}")
			Stdout.line!("recording ${file} until you close the window")?
			code = ended!(Cmd.new(OsStr.from_str(program)).args(["--record", full.display()].concat(App.assets!(found)).map(OsStr.from_str)).cwd(Path.utf8(found.folder)).inherit_stdio())?
			Stdout.line!("read it with `gui observe query ${file}`")?
			return Ok(code)
		}
		All => []
		Named(names) => names
	}
	plans = Testing.plans!([found], only)?
	folder = "${output}/${stamp!(output, 1)}"
	{ status, .. } = Testing.run!(plans, { window, jobs: Fitting, opt, capture: Into(folder), update: Bool.False })?
	Stdout.line!("\nread a capture with `gui observe query CAPTURE`")?
	Ok(status)
}

## Captures are never overwritten, so each recording has its own directory.
stamp! : Str, U64 => Str
stamp! = |output, n| if (Path.exists!(Path.utf8("${output}/${n.to_str()}")) ?? Bool.False) stamp!(output, n + 1) else n.to_str()

unused! : Str, U64 => Str
unused! = |start, n| {
	file = "${start}-${n.to_str()}.db"
	if (Path.exists!(Path.utf8(file)) ?? Bool.False) unused!(start, n + 1) else file
}

build! : App.Found, Str, [Here, Browser], Str => Try({}, _)
build! = |found, program, target, opt| {
	match App.compiled!(program, App.compile!(found, program, target, opt)?.run!()) {
		Ok(said) => if (said.is_empty()) Ok({}) else Stdout.line!(said)
		Err(said) => {
			Stdout.line!(said)?
			Err(App.unusable("${found.name} does not build"))
		}
	}
}

ended! : Cmd.Command => Try(I32, _)
ended! = |command|
	match command.run!() {
		Ok(output) => Ok(code_of(output))
		Err(CmdErr(error)) => Err(App.defect("the application did not run: ${error.to_str()}"))
		Err(Interrupted) => Err(Interrupted)
	}

code_of : Cmd.Output -> I32
code_of = |{ status, .. }|
	match status {
		Exited(code) => code
		Signaled(_) => 70
	}

## Build and run, and start again whenever a source file changes.
dev! : App.Found, Str, Str => Try(I32, _)
dev! = |found, program, opt| {
	var $sources = sources!(found.folder)
	var $running = launch!(found, program, opt, [])?
	while Bool.True {
		Sleep.millis!(200)?
		now = sources!(found.folder)
		if now != $sources {
			$sources = now
			$running = launch!(found, program, opt, $running)?
		}
		match $running {
			[child, ..] => match child.poll!() {
				Ok(Running) => {}
				Ok(Finished(output)) => {
					# Someone closed the window.
					if code_of(output) == 0 {
						return Ok(0)
					}
					Stdout.line!("the application stopped with status ${code_of(output).to_str()}; it starts again after a change")?
					$running = []
				}
				Err(_) => {
					$running = []
				}
			}
			[] => {}
		}
	}
}

## Start a new version in place of the one that is running, if it builds.
launch! : App.Found, Str, Str, List(Cmd.Child) => Try(List(Cmd.Child), _)
launch! = |found, program, opt, running| {
	began = Monotonic.now!()
	match build!(found, program, Here, opt) {
		Ok({}) => {
			for child in running {
				_ = child.close!()
			}
			App.install!(program)?
			Stdout.line!("built ${found.name} in ${seconds!(began)}")?
			match Cmd.new(OsStr.from_str(program)).args(App.assets!(found).map(OsStr.from_str)).cwd(Path.utf8(found.folder)).inherit_stdio().spawn!() {
				Ok(child) => Ok([child])
				Err(CmdErr(error)) => Err(App.defect("the application did not start: ${error.to_str()}"))
				Err(Interrupted) => Err(Interrupted)
			}
		}
		Err(Stop({ status: 2, .. })) => {
			Stdout.line!("${found.name} does not build; it is tried again after a change")?
			Ok(running)
		}
		Err(other) => Err(other)
	}
}

## Every Roc file of an application, with when it was written.
sources! : Str => List((Str, I128))
sources! = |folder| {
	var $files = []
	for path in Path.list!(Path.utf8(folder)) ?? [] {
		name = path.filename().map_ok(Path.display) ?? "."
		if name.ends_with(".roc") {
			written = Path.time_modified!(path).map_ok(|time| time.to_nanos_since_epoch()) ?? 0
			$files = $files.append((path.display(), written))
		} else if !name.starts_with(".") and (Path.type!(path) ?? IsOther) == IsDir {
			$files = $files.concat(sources!(path.display()))
		}
	}
	$files
}

plural : U64, Str -> Str
plural = |n, word| "${n.to_str()} ${word}${if (n == 1) "" else "s"}"

seconds! : Monotonic => Str
seconds! = |began| {
	tenths = Monotonic.elapsed!(began).to_millis() // 100
	"${(tenths // 10).to_str()}.${(tenths % 10).to_str()} s"
}
