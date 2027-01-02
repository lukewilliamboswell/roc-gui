import cli.Cmd
import cli.Env
import cli.OsStr
import cli.Path
import cli.System
import Command

## Find applications, and build them into `.gui/build`.
App := [].{

	## `name` is where the application is, for reports. `key` is a path below
	## `.gui` that no other application has. `folder` and `source` are absolute.
	Found : { name : Str, key : Str, folder : Str, source : Str }

	## Not usable as given: the tool exits with 2.
	unusable : Str -> [Stop({ status : I32, message : Str })]
	unusable = |message| Stop({ status: 2, message })

	defect : Str -> [Stop({ status : I32, message : Str })]
	defect = |message| Stop({ status: 70, message })

	find! : Str => Try(Found, _)
	find! = |given| {
		path = Path.utf8(given)
		source = if Path.is_dir!(path) ?? Bool.False {
			main = Path.utf8("${given}/main.roc")
			if !(Path.is_file!(main) ?? Bool.False) {
				return Err(App.unusable("${given} has no main.roc"))
			}
			main
		} else if given.ends_with(".roc") and (Path.is_file!(path) ?? Bool.False) {
			path
		} else {
			return Err(App.unusable("${given} is not an application: give a directory with a main.roc, or a .roc file"))
		}
		full = App.plain(Path.canonicalize!(source) ? |_| App.unusable("can't read ${given}"))
		folder = Str.join_with(full.split_on("/").drop_last(1), "/")
		here = App.here!()?
		stem = full.drop_prefix("${here}/").drop_suffix(".roc")
		name = if (stem.ends_with("/main")) stem.drop_suffix("/main") else stem
		Ok({ name, key: name.replace_each(":", "").drop_prefix("/"), folder, source: full })
	}

	## The current directory, with `/` between its parts on every system.
	here! : () => Try(Str, _)
	here! = || {
		cwd = Env.cwd!() ? |_| App.unusable("the current directory can't be read")
		Ok(App.plain(Path.canonicalize!(cwd) ?? cwd))
	}

	## Windows writes a full path as `\\?\C:\…`.
	plain : Path -> Str
	plain = |path| path.display().replace_each("\\", "/").drop_prefix("//?/")

	## The host's option for the files that an application ships, which are
	## beside its source.
	assets! : Found => List(Str)
	assets! = |{ folder, .. }| {
		assets = "${folder}/assets"
		if (Path.is_dir!(Path.utf8(assets)) ?? Bool.False) ["--assets", assets] else []
	}

	program! : Found => Try(Str, _)
	program! = |{ key, .. }| Ok("${App.here!()?}/${Command.made}/build/${key}${exe!()}")

	## The compiler writes beside the program, which may still be running.
	next : Str -> Str
	next = |program| if (program.ends_with(".exe")) "${program.drop_suffix(".exe")}.next.exe" else "${program}.next"

	compile! : Found, Str, [Here, Browser], Str => Try(Cmd.Command, _)
	compile! = |{ source, .. }, program, target, opt| {
		out = App.next(program)
		folder = Str.join_with(out.split_on("/").drop_last(1), "/")
		Path.create_all!(Path.utf8(folder)) ? |_| App.unusable("can't make the directory ${folder}")
		_ = Path.delete!(Path.utf8(out))
		roc = Env.var_str!(OsStr.from_str("ROC")) ?? "roc"
		Ok(Cmd.new(OsStr.from_str(roc)).args(["build", source, "--opt=${opt}", "--output=${out}"].concat(if (target == Browser) ["--target=wasm32"] else []).map(OsStr.from_str)).stdout(Capture).stderr(Capture))
	}

	## Whether the compiler made a program, and what it said. It exits with 2
	## for warnings alone, and has made the program then.
	compiled! : Str, Try(Cmd.Output, _) => Try(Str, Str)
	compiled! = |program, ended|
		match ended {
			Err(CmdErr(StartFailed(_, _))) => Err("can't start the Roc compiler; put roc on the PATH, or its place in ROC")
			Err(error) => Err("the Roc compiler did not finish: ${Str.inspect(error)}")
			Ok(output) => {
				said = Str.join_with([Cmd.Output.stdout_utf8_lossy(output), Cmd.Output.stderr_utf8_lossy(output)].map(|text| text.trim()).keep_if(|text| !text.is_empty()), "\n")
				made = Path.is_file!(Path.utf8(App.next(program))) ?? Bool.False
				match output.status {
					Exited(0) if made => Ok("")
					Exited(2) if made => Ok(said)
					_ => Err(said)
				}
			}
		}

	## Put the new program in the place of the last one.
	install! : Str => Try({}, _)
	install! = |program| Path.rename!(Path.utf8(App.next(program)), Path.utf8(program)).map_err(|_| App.unusable("can't write ${program}"))
}

exe! : () => Str
exe! = ||
	match System.target!().os() {
		Windows(_) => ".exe"
		_ => ""
	}
