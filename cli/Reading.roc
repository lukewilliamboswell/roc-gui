import cli.Cmd
import cli.OsStr
import cli.Path
import cli.Stdout
import App
import Command
import Growth
import Queries

## Read captures with the `sqlite3` program.
Reading := [].{

	query! : Str, Command.Query => Try({}, _)
	query! = |capture, wanted| {
		check!(capture)?
		match wanted {
			Overview => {
				print!([capture], Queries.named("health"))?
				print!([capture], Queries.named("summary"))?
				Stdout.line!("Ask for more with `gui observe query ${capture} QUERY`: ${Str.join_with(Command.queries, ", ")}")?
			}
			Named(name) => {
				if name != "health" {
					caution!(capture)?
				}
				print!([capture], Queries.named(name))?
			}
		}
		Ok({})
	}

	compare! : Str, Str => Try({}, _)
	compare! = |before, after| {
		for capture in [before, after] {
			check!(capture)?
			caution!(capture)?
		}
		print!([before, after], Queries.compare)?
		Ok({})
	}

	## Judge the growth of three captures. Answers the status to exit with.
	growth! : { small : Str, medium : Str, large : Str } => Try(I32, _)
	growth! = |{ small, medium, large }| {
		captures = [small, medium, large]
		for capture in captures {
			check!(capture)?
			caution!(capture)?
		}
		rows = sqlite!(captures, ["-list", "-separator", "\t"], Queries.growth)?.trim().split_on("\n").keep_oks(row)
		if rows.is_empty() {
			return Err(App.unusable("these are not three runs of one specification that has (sizes …) and (expect-growth …)"))
		}
		first_size = rows.first().map_ok(|{ sizes, .. }| sizes) ?? crash "there is a row"
		if first_size.small >= first_size.medium or first_size.medium >= first_size.large {
			return Err(App.unusable("give the captures from the smallest size to the largest"))
		}
		print!(captures, Queries.growth)?
		steps = rows.fold([], |seen, { place, declared, sizes, .. }| if (seen.any(|step| step.place == place)) seen else seen.append({ place, declared, sizes }))
		problems = steps.map(
			|{ place, declared, sizes }| {
				of = |pick| rows.keep_if(|given| given.place == place).map(|given| (given.counter, pick(given.counts)))
				Growth.step({ declared, sizes, small: of(|three| three.small), medium: of(|three| three.medium), large: of(|three| three.large) }).map(|message| "${place}: ${message}")
			},
		).join()
		if problems.is_empty() {
			Stdout.line!("every step grows as its specification declares")?
			Ok(0)
		} else {
			Stdout.line!(Str.join_with(problems, "\n"))?
			Ok(1)
		}
	}
}

row : Str -> Try({ place : Str, declared : Growth.Declared, counter : Str, sizes : Growth.Three, counts : Growth.Three }, [Other])
row = |line|
	match line.split_on("\t") {
		[at, column, declared, counter, .. as rest] =>
			match rest.keep_oks(U64.from_str) {
				[a, b, c, x, y, z] => Ok({ place: "${at}:${column}", declared: if (declared == "linear") Linear else Constant, counter, sizes: { small: a, medium: b, large: c }, counts: { small: x, medium: y, large: z } })
				_ => Err(Other)
			}
		_ => Err(Other)
	}

## Refuse what this version of the tool can't read.
check! : Str => Try({}, _)
check! = |capture| {
	if !(Path.is_file!(Path.utf8(capture)) ?? Bool.False) {
		return Err(App.unusable("there is no capture ${capture}"))
	}
	match sqlite!([capture], ["-list"], "SELECT value FROM metadata WHERE key = 'schema_version';") {
		Ok(version) if version.trim() == Queries.schema_version => Ok({})
		Ok(version) => Err(App.unusable("${capture} has schema version ${version.trim()}, and this tool reads ${Queries.schema_version}; record it again"))
		Err(Stop({ message, .. })) if message.contains("no such table") or message.contains("not a database") => Err(App.unusable("${capture} is not a capture"))
		Err(other) => Err(other)
	}
}

## Say when what follows is not the whole run.
caution! : Str => Try({}, _)
caution! = |capture| {
	verdict = sqlite!([capture], ["-list", "-separator", ": "], Queries.named("health").split_on(";\n").first() ?? "")?.trim()
	if (verdict.starts_with("complete")) Ok({}) else Stdout.line!("${capture} is ${verdict}")
}

print! : List(Str), Str => Try({}, _)
print! = |captures, sql| {
	# Each answer stands apart from the one before it.
	apart = Str.join_with(sql.split_on(";\n").map(|part| part.trim()).keep_if(|part| part.contains("SELECT")), ";\n.print\n")
	text = sqlite!(captures, ["-header", "-column", "-nullvalue", "-"], "${apart};\n")?
	Stdout.line!(if (text.trim().is_empty()) "nothing was recorded for this query" else "${text.trim_end()}\n")
}

## Run a query on the first capture. A second is attached as `other`, and
## three are `main`, `medium` and `large`.
sqlite! : List(Str), List(Str), Str => Try(Str, _)
sqlite! = |captures, style, sql| {
	names = if (captures.len() == 2) ["other"] else ["medium", "large"]
	attached = captures.drop_first(1).map_with_index(|capture, index| "ATTACH '${capture.replace_each("'", "''")}' AS ${names.get(index) ?? ""};\n")
	main = captures.first() ?? ""
	# A name that starts with a dash is not an option.
	args = ["-batch", "-bail", "-readonly"].concat(style).append(if (main.starts_with("-")) "./${main}" else main)
	match Cmd.new(OsStr.from_str("sqlite3")).args(args.map(OsStr.from_str)).stdin(Bytes(Str.join_with(attached.append(sql), "").to_utf8())).stdout(Capture).stderr(Capture).run!() {
		Ok(output) if output.status == Exited(0) => Ok(output.stdout_utf8_lossy())
		Ok(output) => Err(App.unusable("sqlite3 can't read ${Str.join_with(captures, ", ")}: ${output.stderr_utf8_lossy().trim()}"))
		Err(CmdErr(StartFailed(_, _))) => Err(App.unusable("reading a capture needs the sqlite3 program, which is not on the PATH"))
		Err(CmdErr(error)) => Err(App.defect("sqlite3 did not finish: ${error.to_str()}"))
		Err(Interrupted) => Err(Interrupted)
	}
}
