import cli.Cmd
import cli.Duration
import cli.OsStr
import cli.Path
import cli.Stdout
import App
import Command
import observatory.Growth
import observatory.Pack
import Judge
import Pool
import Reading
import Spec

## Run specifications against the applications that they are for.
Testing := [].{

	Plan : { file : Str, source : Str, parsed : Spec.Parsed, owner : App.Found }

	Build : { found : App.Found, program : Str }

	## One run of the application. `growth` is for the three of a kind.
	## `kept` has the files of the recordings by their names.
	Run : { plan : Plan, build : Build, size : [Whole, Size(U64)], kept : List((Str, Str)) }

	## A recording that a run needs, and where it goes.
	Recorded : { name : Str, found : App.Found, plan : Plan, size : [Whole, Size(U64)], file : Str, stopped : Bool }

	## `Into` is the directory for recordings, and `Film` the file for a film
	## of the only run.
	Options : { window : Bool, jobs : [Fitting, Jobs(U64)], opt : Str, capture : [NoCapture, Into(Str), Film(Str)], update : Bool }

	Done : { run : Run, verdict : Judge.Verdict, seen : Judge.Run, lowered : Spec.Lowered, notes : List(Str) }

	## Read the specifications beside each application, in order of their name.
	plans! : List(App.Found), List(Str) => Try(List(Plan), _)
	plans! = |apps, only| {
		var $plans = []
		var $problems = []
		for owner in apps {
			folder = Path.utf8("${owner.folder}/specs")
			names = (Path.list!(folder) ?? []).keep_oks(
				|path| match path.filename() {
					Ok(name) if name.display().ends_with(".scm") => Ok(name.display().drop_suffix(".scm"))
					_ => Err(Other)
				},
			).sort_with(|a, b| in_order(a, b))
			if names.is_empty() {
				return Err(App.unusable("${owner.name} has no specifications: put them in ${owner.name}/specs/NAME.scm. An application that another one names as its peer is tested with that one."))
			}
			for name in names.keep_if(|name| only.is_empty() or only.contains(name)) {
				file = "${owner.name}/specs/${name}.scm"
				source = Path.read_utf8!(Path.utf8("${owner.folder}/specs/${name}.scm")) ? |_| App.unusable("can't read ${file} as UTF-8 text")
				match Spec.parse(source) {
					Ok(parsed) => {
						$plans = $plans.append({ file, source, parsed, owner })
					}
					Err(problem) => {
						$problems = $problems.append(Judge.located(file, problem))
					}
				}
			}
		}
		if !$problems.is_empty() {
			return Err(App.unusable(Str.join_with($problems, "\n")))
		}
		missing = only.keep_if(|name| !$plans.any(|plan| plan.file.ends_with("/specs/${name}.scm")))
		if !missing.is_empty() {
			return Err(App.unusable("no application here has a specification named ${Str.join_with(missing, " or ")}"))
		}
		Ok($plans)
	}

	## Every application that a plan is for: its own and its peers.
	targets! : Plan => Try(List(App.Found), _)
	targets! = |{ parsed, owner, file, .. }| {
		var $targets = [owner]
		for peer in parsed.peers {
			found = App.find!("${owner.folder}/${peer}") ? |_| App.unusable("${file} names the peer ${peer}, which is not an application")
			$targets = $targets.append(found)
		}
		Ok($targets)
	}

	## Build each application once. A failure prints what the compiler said.
	builds! : List(App.Found), Options => Try(List(Build), _)
	builds! = |apps, options| {
		var $distinct = []
		for found in apps {
			if !$distinct.any(|build| build.found.key == found.key) {
				$distinct = $distinct.append({ found, program: App.program!(found)? })
			}
		}
		limit = match options.jobs {
			Jobs(n) => n
			Fitting => Pool.room!(1200)
		}
		results = Pool.run!(
			$distinct,
			limit,
			|{ found, program }| App.compile!(found, program, Here, options.opt),
			|{ found, program }, ended|
				match App.compiled!(program, ended) {
					Ok(said) => {
						if !said.is_empty() {
							Stdout.line!("${found.name} builds with warnings:\n${said}")?
						}
						App.install!(program)?
						Ok(Built)
					}
					Err(said) => {
						Stdout.line!("${found.name} does not build:\n${said}")?
						Ok(Broken)
					}
				},
		)?
		if (results.contains(Broken)) Err(App.unusable("")) else Ok($distinct)
	}

	## Run each plan and report as results come. Answers how many expectations
	## held, how many runs this system can't do and the status to exit with.
	run! : List(Plan), Options => Try({ passed : U64, skipped : U64, failed : U64, status : I32, done : List(Done) }, _)
	run! = |plans, options| {
		var $targets = []
		for plan in plans {
			found = if (options.update) [plan.owner] else Testing.targets!(plan)?
			$targets = $targets.append({ plan, found, recorded: recorded!(plan)? })
		}
		recorded = $targets.map(|target| target.recorded.map(|(_, one)| one)).join()
		builds = Testing.builds!($targets.map(|{ found, .. }| found).join().concat(recorded.map(|{ found, .. }| found)), options)?
		keep!(recorded, builds, options)?
		runs = $targets.map(
			|{ plan, found, recorded: kept }| found.map(
				|target| {
					build = builds.find_first(|{ found: built, .. }| built.key == target.key) ?? crash "every target was built"
					Spec.runs(plan.parsed).map(|size| { plan, build, size, kept: kept.keep_if(|(for_size, _)| for_size == size).map(|(_, { name, file, .. })| (name, file)) })
				},
			).join(),
		).join()
		limit = match options.jobs {
			_ if options.window => 1
			Jobs(n) => n
			Fitting => Pool.room!(500)
		}
		done = Pool.run!(
			runs,
			limit,
			|run| {
				file = match options.capture {
					NoCapture => NoCapture
					Into(folder) => Into(Testing.capture(folder, run))
					Film(film) => Film(film)
				}
				command!(run, options.window, file)
			},
			|run, ended| {
				result = judged(run, asked!(run, lower(run, ""))?, ended)
				if !options.update {
					report!(result, options)?
				}
				Ok(result)
			},
		)?
		grown = if (options.update) [] else growth(done)
		for { title, problems } in grown {
			Stdout.line!(entry(if (problems.is_empty()) "PASS" else "FAIL", title, problems))?
		}
		skipped = done.count_if(
			|{ verdict, .. }| match verdict {
				Skipped(_) => Bool.True
				_ => Bool.False
			},
		)
		statuses = done.map(|{ verdict, .. }| status(verdict)).concat(grown.map(|{ problems, .. }| if (problems.is_empty()) 0 else 1))
		Ok({
			passed: statuses.count_if(|code| code == 0) - skipped,
			skipped,
			failed: statuses.count_if(|code| code != 0),
			status: statuses.fold(0, |worst, code| if (code > worst and !(worst == 2 and code == 1)) code else worst),
			done,
		})
	}

	## Rewrite the trees that specifications expect with what their own
	## application shows. Runs at several sizes show several trees, so theirs
	## stay.
	update! : List(Plan), Options => Try({}, _)
	update! = |plans, options| {
		single = plans.keep_if(|{ parsed, .. }| parsed.sizes == Once)
		{ done, .. } = Testing.run!(single, { ..options, update: Bool.True })?
		for { run: { plan, .. }, seen, lowered, .. } in done {
			text = Judge.update(plan.source, lowered, seen)
			if text != plan.source {
				Path.write_utf8!(Path.utf8("${plan.owner.folder}/specs/${stem(plan)}.scm"), text) ? |_| App.unusable("can't write ${plan.file}")
				Stdout.line!("updated ${plan.file}")?
			}
		}
		Ok({})
	}

	## A run as reports and the names of its files show it.
	capture : Str, Run -> Str
	capture = |folder, { plan, build, size, .. }| "${folder}/${build.found.key}/${stem(plan)}${suffix(size)}.db"
}

in_order : Str, Str -> [Before, Same, After]
in_order = |a, b| in_byte_order(a.to_utf8(), b.to_utf8())

in_byte_order : List(U8), List(U8) -> [Before, Same, After]
in_byte_order = |a, b|
	match (a, b) {
		([], []) => Same
		([], _) => Before
		(_, []) => After
		([x, .. as xs], [y, .. as ys]) => if (x < y) Before else if (x > y) After else in_byte_order(xs, ys)
	}

stem : Testing.Plan -> Str
stem = |{ file, .. }| (file.split_on("/").last() ?? file).drop_suffix(".scm")

suffix = |size|
	match size {
		Whole => ""
		Size(n) => "@${n.to_str()}"
	}

title : Testing.Run -> Str
title = |{ plan, build, size, .. }| {
	place = if (plan.owner.key == build.found.key) plan.file else "${plan.file} on ${build.found.name}"
	match size {
		Whole => place
		Size(n) => "${place} at size ${n.to_str()}"
	}
}

lower = |run, shots| Spec.lower(run.plan.parsed, { file: stem(run.plan), size: run.size, shots, home: run.plan.owner.folder, kept: run.kept })

shots_of : Testing.Run -> Str
shots_of = |{ plan, build, size, .. }| "${Command.made}/shots/${build.found.key}/${stem(plan)}${suffix(size)}"

## The recordings that a specification asks for, each with the size of the run
## that uses it.
recorded! : Testing.Plan => Try(List(([Whole, Size(U64)], Testing.Recorded)), _)
recorded! = |{ parsed, owner, file, .. }| {
	here = App.here!()?
	var $recorded = []
	for { name, from, spec, size, ending } in parsed.recordings {
		found = App.find!("${owner.folder}/${from}") ? |_| App.unusable("${file} records ${from}, which is not an application")
		plan = match Testing.plans!([found], [spec])? {
			[one] => one
			_ => return Err(App.unusable("${file} records ${from} with ${spec}, which is not one of its specifications"))
		}
		if !plan.parsed.recordings.is_empty() {
			return Err(App.unusable("${file} records ${from} with ${spec}, which needs a recording itself"))
		}
		stopped = ending == Stopped
		for run in Spec.runs(parsed) {
			sized = match size {
				EachSize => run
				Whole => Whole
				Size(n) => Size(n)
			}
			if (sized == Whole) != (plan.parsed.sizes == Once) {
				return Err(App.unusable("${file} records ${from} with ${spec}, which ${if (sized == Whole) "needs a :size" else "has no sizes"}"))
			}
			kept = "${here}/${Command.made}/recordings/${found.key}/${spec}${suffix(sized)}${if (stopped) "-stopped" else ""}.db"
			$recorded = $recorded.append((run, { name, found, plan, size: sized, file: kept, stopped }))
		}
	}
	Ok($recorded)
}

## Make each recording once, before the runs that read it.
keep! : List(Testing.Recorded), List(Testing.Build), Testing.Options => Try({}, _)
keep! = |wanted, builds, options| {
	distinct = wanted.fold([], |seen, one| if (seen.any(|other| other.file == one.file)) seen else seen.append(one))
	run_of = |{ plan, found, size, .. }| {
		build = builds.find_first(|built| built.found.key == found.key) ?? crash "every application was built"
		{ plan, build, size, kept: [] }
	}
	limit = match options.jobs {
		Jobs(n) => n
		Fitting => Pool.room!(500)
	}
	_ = Pool.run!(
		distinct,
		limit,
		|one| {
			for old in [one.file, "${one.file}-wal", "${one.file}-shm"] {
				_ = Path.delete!(Path.utf8(old))
			}
			command!(run_of(one), Bool.False, Into(one.file))
		},
		|one, ended| {
			run = run_of(one)
			result = judged(run, lower(run, ""), ended)
			if result.verdict != Passed {
				report!(result, { ..options, capture: NoCapture })?
				return Err(App.unusable("the recording ${one.name} can't be made"))
			}
			if one.stopped {
				Reading.forget_end!(one.file)?
			}
			Ok({})
		},
	)?
	Ok({})
}

## The steps with the answers of the queries that they expect.
asked! : Testing.Run, Spec.Lowered => Try(Spec.Lowered, _)
asked! = |run, lowered| {
	var $lines = []
	for { line, step } in lowered.lines {
		op = match step.op {
			ExpectQuery(at, query) => {
				files = query.captures.map(|name| (run.kept.find_first(|(known, _)| known == name) ?? crash "the setup has it").1)
				id = if (query.id.is_empty()) "" else Reading.first!(files.first() ?? "", query.id)?
				tables = match Reading.tables!(files, query.query, id) {
					Ok(answers) => answers
					Err(Stop({ message, .. })) => return Err(App.unusable(Judge.located(run.plan.file, { pos: step.pos, message })))
					Err(other) => return Err(other)
				}
				ExpectQuery(at, { ..query, texts: tables.map(Pack.texts).join() })
			}
			other => other
		}
		$lines = $lines.append({ line, step: { ..step, op } })
	}
	Ok({ ..lowered, lines: $lines })
}

command! : Testing.Run, Bool, [NoCapture, Into(Str), Film(Str)] => Try(Cmd.Command, _)
command! = |run, window, capture| {
	here = App.here!()?
	shots = "${here}/${shots_of(run)}"
	if run.plan.parsed.steps.any(|{ op, .. }| is_shot(op)) {
		Path.create_all!(Path.utf8(shots)) ? |_| App.unusable("can't make the directory ${shots}")
	}
	recorded = match capture {
		NoCapture => []
		Into(file) => ["--record", placed!(file)?]
		Film(file) => ["--film", placed!(file)?]
	}
	assets = App.assets!(run.build.found)
	args = ["--steps"].concat(assets).concat(if (window) [] else ["--headless"]).concat(recorded)
	Ok(
		Cmd.new(OsStr.from_str(run.build.program))
			.args(args.map(OsStr.from_str))
			.cwd(Path.utf8(run.build.found.folder))
			.stdin(Bytes(lower(run, shots).input.to_utf8()))
			.stdout(Capture)
			.stderr(Capture)
			.timeout(Duration.seconds(patience(capture))),
	)
}

## Drawing a film takes many times as long as the run.
patience = |capture|
	match capture {
		Film(_) => 900
		_ => 120
	}

## The full name of a file that the application will write.
placed! : Str => Try(Str, _)
placed! = |file| {
	full = (Path.absolute!(Path.utf8(file)) ? |_| App.unusable("can't use ${file}")).display().replace_each("\\", "/")
	parent = Str.join_with(full.split_on("/").drop_last(1), "/")
	Path.create_all!(Path.utf8(parent)) ? |_| App.unusable("can't make the directory ${parent}")
	Ok(full)
}

is_shot : Spec.Op -> Bool
is_shot = |op|
	match op {
		Screenshot(_) => Bool.True
		_ => Bool.False
	}

## What the end of a process says about its run.
judged : Testing.Run, Spec.Lowered, _ -> Testing.Done
judged = |run, lowered, ended| {
	nothing = { seen: [], done: Bool.False }
	broken = |message| { run, verdict: Unfinished([{ pos: { line: 1, column: 1 }, message }]), seen: nothing, lowered, notes: [] }
	match ended {
		Err(CmdErr(TimedOut(_))) => broken("the application was still running when its time was up")
		Err(error) => broken("the application did not run: ${Str.inspect(error)}")
		Ok(output) => {
			seen = Judge.read(output.stdout_utf8_lossy())
			said = output.stderr_utf8_lossy().split_on("\n").keep_if(|line| !line.is_empty())
			ours = said.keep_if(|line| ["roc-gui: ", "[dbg] ", "[expect failed] ", "Roc crashed: "].any(|start| line.starts_with(start)))
			start = { line: 1, column: 1 }
			verdict = match (output.status, Judge.judge(lowered, seen)) {
				(Exited(0), Passed) => {
					broke = ours.keep_if(|line| line.starts_with("[expect failed] "))
					if (broke.is_empty()) Passed else Failed([{ pos: start, message: "an expect in the application failed" }])
				}
				(Exited(2), Skipped(reason)) => Skipped(reason)
				(_, Skipped(_)) => Unfinished([{ pos: start, message: "the application started without a grant that it lists" }])
				(_, Unusable(problems)) => Unusable(problems)
				(Exited(0), found) | (Exited(1), found) => found
				(Exited(2), _) => Unusable([{ pos: start, message: "the application refused to start" }])
				(Exited(70), Unfinished(problems)) if seen.seen.any(|answer| answer.verb == "stopped") => Unfinished(problems)
				(ending, Failed(problems)) | (ending, Unfinished(problems)) => Unfinished(problems.append({ pos: start, message: stopped(ending) }))
				(ending, Passed) => Unfinished([{ pos: start, message: stopped(ending) }])
			}
			notes = match verdict {
				# A signal or a panic says more than the host's own lines.
				Unfinished(_) => said.take_last(20)
				# The host says the same on both streams.
				Unusable(_) if output.status == Exited(2) and !seen.seen.is_empty() => []
				Skipped(_) => []
				_ => ours
			}
			{ run, verdict, seen, lowered, notes }
		}
	}
}

stopped = |ending|
	match ending {
		Exited(70) => "the application stopped on a defect"
		Exited(code) => "the application stopped with status ${code.to_str()}"
		Signaled(signal) => "the application was stopped by signal ${signal.to_str()}"
	}

status : Judge.Verdict -> I32
status = |verdict|
	match verdict {
		Passed | Skipped(_) => 0
		Failed(_) => 1
		Unusable(_) => 2
		Unfinished(_) => 70
	}

report! = |{ run, verdict, notes, .. }, options| {
	match verdict {
		Skipped(reason) => return Stdout.line!(entry("SKIP", title(run), [reason]))
		_ => {}
	}
	(word, problems) = match verdict {
		Passed | Skipped(_) => ("PASS", [])
		Failed(found) => ("FAIL", found)
		Unusable(found) => ("UNUSABLE", found)
		Unfinished(found) => ("BROKEN", found)
	}
	shots = run.plan.parsed.steps.keep_oks(
		|{ op, .. }| match op {
			Screenshot(name) if verdict == Passed => Ok("wrote ${shots_of(run)}/${name}.png")
			_ => Err(Other)
		},
	)
	recorded = match options.capture {
		Into(folder) => ["recorded ${Testing.capture(folder, run)}"]
		Film(file) if verdict == Passed => ["filmed ${file}"]
		_ => []
	}
	Stdout.line!(entry(word, title(run), problems.map(|problem| Judge.located(run.plan.file, problem)).concat(notes).concat(shots).concat(recorded)))
}

entry : Str, Str, List(Str) -> Str
entry = |word, name, lines| Str.join_with(["${word}  ${name}"].concat(lines.map(|line| "      ${line}")), "\n")

## Fit the counts of each specification that ran at three sizes.
growth : List(Testing.Done) -> List({ title : Str, problems : List(Str) })
growth = |done| {
	sized = done.keep_if(|{ run, .. }| run.size != Whole)
	kind = |{ run, .. }| (run.plan.file, run.build.found.key)
	firsts = sized.fold([], |seen, one| if (seen.any(|other| kind(other) == kind(one))) seen else seen.append(one))
	firsts.keep_oks(
		|first| {
			of = |n| sized.find_first(|other| kind(other) == kind(first) and other.run.size == Size(n))
			{ small, medium, large, .. } = match first.run.plan.parsed.sizes {
				Each(sizes) => sizes
				Once => return Err(Other)
			}
			three = { small: of(small) ? |_| Other, medium: of(medium) ? |_| Other, large: of(large) ? |_| Other }
			if [three.small, three.medium, three.large].any(|one| one.verdict != Passed) {
				return Err(Other)
			}
			problems = first.lowered.lines.map(
				|{ step, .. }| {
					declared = match step.op {
						ExpectGrowth(word) => word
						_ => return []
					}
					counts = |one| {
						line = one.lowered.lines.find_first(|given| given.step.pos == step.pos).map_ok(|given| given.line) ?? 0
						one.seen.seen.find_first(|answer| answer.line == line).map_ok(|answer| Judge.counts(answer.lines)) ?? []
					}
					Growth.step({ declared, sizes: { small, medium, large }, small: counts(three.small), medium: counts(three.medium), large: counts(three.large) })
						.map(|message| Judge.located(first.run.plan.file, { pos: step.pos, message }))
				},
			).join()
			Ok({ title: "${title({ ..first.run, size: Whole })}: growth over its sizes", problems })
		},
	)
}
