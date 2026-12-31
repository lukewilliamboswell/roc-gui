import engine.EngineHost
import CmdHost
import FileInternal
import ServiceWire

## Run another program from a worker job, such as `git` or a tool
## of your own. List `Grants.cmd` with its path, and `Grants.workers`.
##
## No shell reads the command, so an argument reaches the program as it is
## written. A job that waits for a program holds no worker, so other jobs run
## meanwhile. A program ends with its job, and when the app quits.
Cmd := [].{

	## What the system reported for a failure that has no tag of its own. `NoFixture`:
	## a spec starts no programs unless it has `(live-effects cmd)`.
	Cause : [Posix(I32), NoFixture]

	## How a program ended: with a status, which is 0 for success, or by a signal.
	Exit : [Exited(U8), Signalled(U8)]

	Output : { exit : Exit, stdout : List(U8), stderr : List(U8) }

	RunError : [
		## `Grants.cmd` does not list this path, letter by letter. A name without a
		## folder is in no list, and nothing is looked up in `PATH`.
		NotGranted,

		## There is nothing at the path, or a script's interpreter is not there.
		NotFound,

		## It is a folder, may not be run, or is in no form that the system runs.
		NotExecutable,

		## The argument at this place has a NUL byte. The first one has 0.
		InvalidArgument({ index : U64 }),

		## The file at this place is only a part of one, was made by a job or came
		## with a response, or has gone or changed since it was picked.
		FileArgument({ index : U64 }),

		## `cwd` is no folder with an absolute path, or `env` has a name that is
		## empty, has a `=` or starts with `DYLD_` or `LD_`, or a NUL byte.
		InvalidSetting,

		## The job, or the app, runs as many as it may.
		TooManyProcesses({ limit : U64 }),

		## The program wrote more than this to one stream. It was ended.
		TooLarge({ limit : U64 }),
		Unavailable(Cause),
		WrongContext,
	]

	IoError : [Unavailable(Cause), WrongContext]

	WriteError : [
		## Nobody reads its input any more, it was killed, or its input was closed here.
		Closed,
		Unavailable(Cause),
		WrongContext,
	]

	LineError : [
		## A line is not UTF-8 text.
		BadUtf8,

		## A line has more than this before its end.
		TooLarge({ limit : U64 }),
		Unavailable(Cause),
		WrongContext,
	]

	## The program at an absolute path.
	new : Str -> Command
	new = |program| Command.({ program, arguments: [], folder: Root, environment: [], errors: Unset })

	## A program to run. Building one starts nothing.
	Command :: {
		program : Str,
		arguments : List([Text(Str), Whole(FileInternal.File)]),
		folder : [Root, Folder(Str)],
		environment : List({ name : Str, value : Str }),
		errors : [Unset, Pipe, Discard, MergeStdout],
	}.{

		## Add arguments. Put `--` before one that a person or a server wrote, or
		## the program can take it for an option.
		args : Command, List(Str) -> Command
		args = |command, texts| { ..command, arguments: command.arguments.concat(texts.map(|text| Text(text))) }

		## Add the path of a file that a person picked or dropped.
		arg_file : Command, FileInternal.File -> Command
		arg_file = |command, file| { ..command, arguments: command.arguments.append(Whole(file)) }

		## The folder that the program starts in, as an absolute path. It is `/`
		## otherwise.
		cwd : Command, Str -> Command
		cwd = |command, folder| { ..command, folder: Folder(folder) }

		## Set a variable. The program has `HOME`, `USER`, `LOGNAME` and `TMPDIR` of
		## the app and the `PATH` `/usr/bin:/bin:/usr/sbin:/sbin`, and no other.
		env : Command, { name : Str, value : Str } -> Command
		env = |command, variable| { ..command, environment: command.environment.append(variable) }

		## Where its errors go. Unless this says otherwise, `output!` gives them as
		## `stderr` and `spawn!` discards them. `MergeStdout` puts them into the output, in the order written.
		stderr : Command, [Pipe, Discard, MergeStdout] -> Command
		stderr = |command, errors| {
			..command,
			errors: match errors {
				Pipe => Pipe
				Discard => Discard
				MergeStdout => MergeStdout
			},
		}

		## Run it to its end, with an empty input. It holds up to 16 MiB of each
		## stream. A status other than 0 is no error here, so look at `exit`. It also
		## waits for a program that this one started and that still has its output.
		output! : Command => Try(Output, RunError)
		output! = |command| ran(CmdHost.output!(command_request(command, Pipe)))

		## Start it and go on, to read its output while it runs or to write its
		## input. Its errors are discarded unless `stderr` says otherwise. With
		## `stderr(Pipe)`, read them: a program waits when nobody reads a pipe that
		## is full.
		spawn! : Command => Try(Process, RunError)
		spawn! = |command| started(CmdHost.spawn!(command_request(command, Discard))).map_ok!(adopt!)
	}

	## A program that runs. It ends with the job, and when nothing holds this any
	## more, so keep it until `wait!` answers. It stays in its job.
	Process :: { handle : EngineHost.HostHandle }.{

		## Its output as it comes, in chunks of at most 64 KiB, until nobody can
		## write to it any more. A failure is the last item.
		stdout : Process -> Stream(Try(List(U8), IoError))
		stdout = |process| chunks(process, 0)

		## Its output a line at a time, without the `\n` or `\r\n` that ends it. A
		## last line needs no `\n`: ask `wait!` whether the program came to its end.
		## A failure is the last item. A line has at most 1 MiB before its `\n`.
		##
		## The host keeps what no line has given yet, so you can stop in the middle,
		## write, and go on with `stdout_lines` or `stdout`. After `BadUtf8` that is
		## with the line behind the bad one.
		stdout_lines : Process -> Stream(Try(Str, LineError))
		stdout_lines = |process| Stream.custom(
			Reading,
			Err(Unknown),
			|state| match state {
				Ended => Err(NoMore)
				Reading =>
					match line_text(CmdHost.line!(process.handle.token())) {
						Ok(line) => Ok((Ok(line), Reading))
						Err(Over) => Err(NoMore)
						Err(Failed(problem)) => Ok((Err(problem), Ended))
					}
			},
		)

		## Its errors as they come. There are none unless the command has
		## `stderr(Pipe)`.
		stderr : Process -> Stream(Try(List(U8), IoError))
		stderr = |process| chunks(process, 1)

		## Write to its input, and wait until the pipe has every byte. A pipe holds
		## 64 KiB. A program that writes while it reads can fill its output
		## meanwhile, and then both wait: write a part, read, and go on. `Closed` says
		## that nobody reads its input: see the manual for a program that has ended.
		write! : Process, List(U8) => Try({}, WriteError)
		write! = |process, bytes| written(CmdHost.write!(process.handle.token(), bytes))

		## End its input. Many programs wait for that.
		close_input! : Process => Try({}, [WrongContext])
		close_input! = |process| done(CmdHost.close_input!(process.handle.token()))

		## How it ended, once it has. Read its output first: a program whose pipe is
		## full does not end.
		wait! : Process => Try(Exit, IoError)
		wait! = |process| exit_of(CmdHost.wait!(process.handle.token()))

		## Kill it now, with what it started. It can't put anything in order before.
		## What it wrote can still be read, and `wait!` answers `Signalled(9)`, unless
		## it had ended before. Its input closes, so `write!` answers `Closed`.
		kill! : Process => Try({}, [WrongContext])
		kill! = |process| done(CmdHost.kill!(process.handle.token()))

		## Equal processes are the same running program.
		is_eq : Process, Process -> Bool
		is_eq = |a, b| a.handle.is_eq(b.handle)

		to_inspect : Process -> Str
		to_inspect = |_| "Process"
	}
}

## `program:str has_folder:u8 [folder:str] errors:u8`, then a count and the
## arguments, each `0 text:str` or `1 token:u64 start:u64 length:u64`, then a
## count and the variables, each `name:str value:str`.
command_request : Cmd.Command, [Pipe, Discard] -> List(U8)
command_request = |{ program, arguments, folder, environment, errors }, otherwise| {
	place = match folder {
		Root => [0.U8]
		Folder(path) => ServiceWire.put_str([1], path)
	}
	rule = match errors {
		Pipe => 0.U8
		Discard => 1
		MergeStdout => 2
		Unset =>
			match otherwise {
				Pipe => 0
				Discard => 1
			}
	}
	head = ServiceWire.put_str([], program).concat(place).append(rule) |> ServiceWire.put_u32(arguments.len().to_u32_wrap())
	with_arguments = arguments.fold(
		head,
		|out, argument| match argument {
			Text(text) => ServiceWire.put_str(out.append(0), text)
			Whole(file) => {
				{ token, start, len } = FileInternal.file_ref(file)
				out.append(1) |> ServiceWire.put_u64(token) |> ServiceWire.put_u64(start) |> ServiceWire.put_u64(len)
			}
		},
	)
	environment.fold(
		with_arguments |> ServiceWire.put_u32(environment.len().to_u32_wrap()),
		|out, { name, value }| out |> ServiceWire.put_str(name) |> ServiceWire.put_str(value),
	)
}

adopt! : U64 => Cmd.Process
adopt! = |token| Cmd.Process.({ handle: EngineHost.handle_from_box(CmdHost.boxed!(token)) })

started : List(U8) -> Try(U64, Cmd.RunError)
started = |answer| match answer {
	[0, ..] => Ok(number(answer))
	_ => Err(refused(answer))
}

chunks : Cmd.Process, U8 -> Stream(Try(List(U8), Cmd.IoError))
chunks = |process, stream| Stream.custom(
	Reading,
	Err(Unknown),
	|state| match state {
		Ended => Err(NoMore)
		Reading =>
			match io_bytes(CmdHost.read!(process.handle.token(), stream)) {
				Ok(bytes) => Ok((Ok(bytes), Reading))
				Err(Over) => Err(NoMore)
				Err(Failed(problem)) => Ok((Err(problem), Ended))
			}
	},
)

## `Over` is the end of a stream, or an input that takes no more.
io_bytes : List(U8) -> Try(List(U8), [Over, Failed(Cmd.IoError)])
io_bytes = |answer| match answer {
	[0, .. as bytes] => Ok(bytes)
	[48] => Err(Over)
	[167, ..] => Err(Failed(Unavailable(cause(answer))))
	[254] => Err(Failed(WrongContext))
	_ => crash "contract: malformed answer about a program"
}

written : List(U8) -> Try({}, Cmd.WriteError)
written = |answer| match io_bytes(answer) {
	Ok(_) => Ok({})
	Err(Over) => Err(Closed)
	Err(Failed(Unavailable(why))) => Err(Unavailable(why))
	Err(Failed(WrongContext)) => Err(WrongContext)
}

line_text : List(U8) -> Try(Str, [Over, Failed(Cmd.LineError)])
line_text = |answer| match answer {
	[166, ..] => Err(Failed(TooLarge({ limit: number(answer) })))
	_ =>
		match io_bytes(answer) {
			Ok(bytes) => Str.from_utf8(bytes).map_err(|_| Failed(BadUtf8))
			Err(Over) => Err(Over)
			Err(Failed(Unavailable(why))) => Err(Failed(Unavailable(why)))
			Err(Failed(WrongContext)) => Err(Failed(WrongContext))
		}
}

exit_of : List(U8) -> Try(Cmd.Exit, Cmd.IoError)
exit_of = |answer| match io_bytes(answer) {
	Ok([how, code]) => Ok(ended(how, code))
	Err(Failed(problem)) => Err(problem)
	_ => crash "contract: malformed answer about the end of a program"
}

done : U8 -> Try({}, [WrongContext])
done = |status| match status {
	0 => Ok({})
	254 => Err(WrongContext)
	_ => crash "contract: malformed answer about a program"
}

ran : List(U8) -> Try(Cmd.Output, Cmd.RunError)
ran = |answer| match answer {
	[0, how, code, .. as rest] => {
		length = ServiceWire.get_u64(rest, 0) ?? crash "contract: the output of a program lacks its length"
		Ok({ exit: ended(how, code), stdout: rest.sublist({ start: 8, len: length }), stderr: rest.drop_first(8 + length) })
	}
	_ => Err(refused(answer))
}

ended : U8, U8 -> Cmd.Exit
ended = |how, code| match how {
	0 => Exited(code)
	1 => Signalled(code)
	_ => crash "contract: a program ended in an unknown way"
}

refused : List(U8) -> Cmd.RunError
refused = |answer| match answer {
	[160] => NotFound
	[161] => NotExecutable
	[162, ..] => InvalidArgument({ index: number(answer) })
	[163, ..] => FileArgument({ index: number(answer) })
	[164] => InvalidSetting
	[165, ..] => TooManyProcesses({ limit: number(answer) })
	[166, ..] => TooLarge({ limit: number(answer) })
	[167, ..] => Unavailable(cause(answer))
	[253] => NotGranted
	[254] => WrongContext
	_ => crash "contract: malformed answer about a program"
}

number : List(U8) -> U64
number = |answer| ServiceWire.get_u64(answer, 1) ?? crash "contract: an answer about a program lacks its number"

cause : List(U8) -> Cmd.Cause
cause = |answer| match answer.get(1) {
	Ok(0) => NoFixture
	Ok(1) => Posix((ServiceWire.get_u32(answer, 2) ?? crash "contract: an answer about a program lacks its code").to_i32_wrap())
	_ => crash "contract: an answer about a program names an unknown source"
}

expect {
	command = Cmd.new("/a").args(["b", ""]).env({ name: "N", value: "v" }).cwd("/")
	head = [2, 0, 0, 0, '/', 'a', 1, 1, 0, 0, 0, '/', 0]
	arguments = [2, 0, 0, 0, 0, 1, 0, 0, 0, 'b', 0, 0, 0, 0, 0]
	variables = [1, 0, 0, 0, 1, 0, 0, 0, 'N', 1, 0, 0, 0, 'v']
	command_request(command, Pipe) == head.concat(arguments).concat(variables)
}

expect command_request(Cmd.new("").stderr(MergeStdout), Pipe) == [0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0]
expect ran([0, 0, 3, 1, 0, 0, 0, 0, 0, 0, 0, 'o', 'e', 'r']) == Ok({ exit: Exited(3), stdout: ['o'], stderr: ['e', 'r'] })
expect ran([0, 1, 9, 0, 0, 0, 0, 0, 0, 0, 0]) == Ok({ exit: Signalled(9), stdout: [], stderr: [] })
expect ran([160]) == Err(NotFound)
expect ran([162, 2, 0, 0, 0, 0, 0, 0, 0]) == Err(InvalidArgument({ index: 2 }))
expect ran([165, 16, 0, 0, 0, 0, 0, 0, 0]) == Err(TooManyProcesses({ limit: 16 }))
expect ran([167, 0, 0, 0, 0, 0]) == Err(Unavailable(NoFixture))
expect ran([167, 1, 7, 0, 0, 0]) == Err(Unavailable(Posix(7)))
expect ran([253]) == Err(NotGranted)
expect started([0, 7, 0, 0, 0, 0, 0, 0, 0]) == Ok(7)
expect started([161]) == Err(NotExecutable)
expect io_bytes([0]) == Ok([])
expect io_bytes([48]) == Err(Over)
expect written([0]) == Ok({})
expect written([48]) == Err(Closed)
expect line_text([0, 'a']) == Ok("a")
expect line_text([0, 0xff]) == Err(Failed(BadUtf8))
expect line_text([166, 0, 0, 16, 0, 0, 0, 0, 0]) == Err(Failed(TooLarge({ limit: 1_048_576 })))
expect exit_of([0, 1, 9]) == Ok(Signalled(9))
expect exit_of([254]) == Err(WrongContext)
