import cli.Cmd
import cli.OsStr
import cli.Path
import cli.Stdout
import observatory.Compare
import observatory.Growth
import observatory.Pack
import App
import Command

## Read captures with the `sqlite3` program.
Reading := [].{

	query! : Str, Command.Query => Try({}, _)
	query! = |capture, wanted| {
		check!(capture)?
		match wanted {
			Overview => {
				print!(ask!(capture, "health", "")?)?
				print!(ask!(capture, "summary", "")?)?
				Stdout.line!("Ask for more with `gui observe query ${capture} QUERY`: ${Str.join_with(Pack.names, ", ")}")?
			}
			Named({ name, id }) => {
				if name != "health" {
					caution!(capture)?
				}
				tables = ask!(capture, name, id)?
				if Pack.needs_id(name) and tables.first().map_ok(|{ rows, .. }| rows.is_empty()) == Ok(Bool.True) {
					return Err(App.unusable("${capture} has no ${name} ${id}"))
				}
				print!(tables)?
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
		print!(Reading.tables!([before, after], "compare", "")?)
	}

	## Judge the growth of three captures. Answers the status to exit with.
	growth! : { small : Str, medium : Str, large : Str } => Try(I32, _)
	growth! = |{ small, medium, large }| {
		for capture in [small, medium, large] {
			check!(capture)?
			caution!(capture)?
		}
		{ table, problems } = grown!([small, medium, large])?
		print!([table])?
		if problems.is_empty() {
			Stdout.line!("every step grows as its specification declares")?
			Ok(0)
		} else {
			Stdout.line!(Str.join_with(problems, "\n"))?
			Ok(1)
		}
	}

	## What `query`, `compare` or `growth` says of captures.
	tables! : List(Str), Str, Str => Try(List(Pack.Table), _)
	tables! = |captures, name, id|
		match (name, captures) {
			("compare", [before, after]) => Ok(Compare.tables(sides!(before)?, sides!(after)?))
			("compare", _) => Err(App.unusable("a comparison needs two captures"))
			("growth", [_, _, ..]) => grown!(captures).map_ok(|{ table, .. }| [table])
			(_, [capture]) if Pack.names.contains(name) => ask!(capture, name, id)
			_ => Err(App.unusable("there is no query ${name} of ${captures.len().to_str()} captures"))
		}

	## Run SQL on a capture, and give what `sqlite3` prints.
	sqlite! : Str, List(Str), Str => Try(Str, _)
	sqlite! = |capture, style, sql| {
		# A name that starts with a dash is not an option.
		file = if (capture.starts_with("-")) "./${capture}" else capture
		args = ["-batch", "-bail"].concat(style).append(file)
		match Cmd.new(OsStr.from_str("sqlite3")).args(args.map(OsStr.from_str)).stdin(Bytes(sql.to_utf8())).stdout(Capture).stderr(Capture).run!() {
			Ok(output) if output.status == Exited(0) => Ok(output.stdout_utf8_lossy())
			Ok(output) => Err(App.unusable("sqlite3 can't read ${capture}: ${output.stderr_utf8_lossy().trim()}"))
			Err(CmdErr(StartFailed(_, _))) => Err(App.unusable("reading a capture needs the sqlite3 program, which is not on the PATH"))
			Err(CmdErr(error)) => Err(App.defect("sqlite3 did not finish: ${error.to_str()}"))
			Err(Interrupted) => Err(Interrupted)
		}
	}
}

sides! : Str => Try(List(Pack.Table), _)
sides! = |capture| {
	var $tables = []
	for (name, place) in Compare.asks {
		answers = ask!(capture, name, "")?
		$tables = $tables.append(answers.get(place) ?? crash "a comparison asks for a statement that is not there")
	}
	Ok($tables)
}

grown! = |captures| {
	var $rows = []
	for capture in captures {
		$rows = $rows.append((ask!(capture, "growth", "")?.first() ?? crash "the query has a statement").rows)
	}
	Growth.read($rows).map_err(App.unusable)
}

## Ends each cell and each answer. No capture holds these.
cell_end : Str
cell_end = "\u(1f)"

answer_end : Str
answer_end = "\u(1e)"

## The answers of a query, one for each statement.
ask! : Str, Str, Str => Try(List(Pack.Table), _)
ask! = |capture, name, id| {
	statements = Pack.find(name).statements
	given = if (id.is_empty()) "" else ".parameter set ?1 ${id}\n"
	sql = "${given}${Str.join_with(statements.map(|asked| "${asked.sql};\n"), ".print ${answer_end}\n")}"
	printed = Reading.sqlite!(capture, ["-readonly", "-header", "-list", "-separator", cell_end, "-nullvalue", Pack.unknown], sql)?
	Ok(
		List.map2(
			statements,
			printed.split_on("${answer_end}\n"),
			|{ title, note, .. }, text| {
				lines = text.split_on("\n").keep_if(|line| !line.is_empty()).map(|line| line.split_on(cell_end))
				{ title, note, columns: lines.first() ?? [], rows: lines.drop_first(1) }
			},
		),
	)
}

## Refuse what this version of the tool can't read.
check! : Str => Try({}, _)
check! = |capture| {
	if !(Path.is_file!(Path.utf8(capture)) ?? Bool.False) {
		return Err(App.unusable("there is no capture ${capture}"))
	}
	match Reading.sqlite!(capture, ["-readonly", "-list"], "${Pack.version_sql};") {
		Ok(version) if version.trim() == Pack.schema_version => Ok({})
		Ok(version) => Err(App.unusable("${capture} has schema version ${version.trim()}, and this tool reads ${Pack.schema_version}; record it again"))
		Err(Stop({ message, .. })) if message.contains("no such table") or message.contains("not a database") => Err(App.unusable("${capture} is not a capture"))
		Err(other) => Err(other)
	}
}

## Say when what follows is not the whole run.
caution! : Str => Try({}, _)
caution! = |capture| {
	verdict = (ask!(capture, "health", "")?.first() ?? crash "health has a verdict").rows.first() ?? []
	if (verdict.first() == Ok("complete")) Ok({}) else Stdout.line!("${capture} is ${Str.join_with(verdict, ": ")}\n")
}

print! : List(Pack.Table) => Try({}, _)
print! = |tables| Stdout.line!("${Str.join_with(tables.map(shown), "\n\n")}\n")

shown : Pack.Table -> Str
shown = |{ title, note, columns, rows }| {
	head = if (note.is_empty()) title else "${title}: ${note}"
	if rows.is_empty() {
		return "${head}\n  nothing was recorded"
	}
	wide = |text| text.to_utf8().count_if(|byte| byte < 128 or byte >= 192)
	lines = [columns].concat(rows)
	padded = columns.map_with_index(
		|_, at| {
			cells = lines.map(|line| line.get(at) ?? "")
			width = cells.fold(0, |most, text| if (wide(text) > most) wide(text) else most)
			numbers = Pack.is_number(rows, at)
			cells.map(|text| if (numbers) "${Str.repeat(" ", width - wide(text))}${text}" else "${text}${Str.repeat(" ", width - wide(text))}")
		},
	)
	body = lines.map_with_index(|_, line| "  ${Str.join_with(padded.map(|column| column.get(line) ?? ""), "  ").trim_end()}")
	"${head}\n${Str.join_with(body, "\n")}"
}

expect shown({ title: "Work", note: "", columns: ["name", "n"], rows: [["é", "10"], ["long", "-"]] }) == "Work\n  name   n\n  é     10\n  long   -"
