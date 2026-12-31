import pf.Cmd
import pf.Worker
import Output

## Runs one command line in the system's shell, in a job of its own that sends
## what the programs write while they run.
Shell := [].{

	path : Str
	path = "/bin/sh"

	End : [Status(U8), Signal(U8)]

	## `Over`: the shell came to its end, and where it was then.
	Piece : [Lines(List(Str)), Over({ end : End, cwd : Str })]

	run : Worker.StreamTask({ line : Str, cwd : Str }, Piece, [NoFolder, NoShell(Str)])
	run = Worker.stream({
		name: "roc-gui/terminal-workspace/run",
		run!: |{ line, cwd }| {
			process = Cmd.new(Shell.path)
				.args(["-c", script, "sh", line])
				.cwd(cwd)
				.env({ name: "TERM", value: "dumb" })
				.stderr(MergeStdout)
				.spawn!() ? refused
			_ = process.close_input!()
			Ok(
				Stream.custom(
					{ process, source: process.stdout(), cwd, rest: [], ready: [], told: Nothing, is_over: Bool.False },
					Err(Unknown),
					|state| step!(state),
				),
			)
		},
	})
}

## The shell says at its end how it went and in which folder it is, behind a
## byte that no text has. An `exit` in the line comes here too.
script : Str
script = "trap 'printf \"\\036%s\\036%s\\n\" \"$?\" \"$PWD\"' EXIT; eval \"$1\""

mark : U8
mark = 30

## Send what is ready, or read until something is.
step! = |before| {
	var $state = before
	while $state.ready.is_empty() {
		if $state.is_over {
			return Err(NoMore)
		}
		$state = read!($state)
	}
	match $state.ready {
		[piece, .. as ready] => Ok((Ok(piece), { ..$state, ready }))
		[] => Err(NoMore)
	}
}

read! = |state| match Stream.next!(state.source) {
	One({ item: Ok(bytes), rest: source }) => {
		all = state.rest.concat(bytes)
		match last_word(all) {
			Ok({ before, end, cwd, after }) => {
				{ lines, rest } = Output.cut(before)
				ready = parts(if (rest.is_empty()) lines else lines.append(Output.plain(rest))).append(Over({ end, cwd }))
				{ ..state, source, rest: after, ready, told: Told }
			}
			Err(NoWord) => {
				{ lines, rest } = Output.cut(all)
				{ ..state, source, rest, ready: parts(lines) }
			}
		}
	}
	Skip({ rest: source }) => { ..state, source }
	_ => {
		ready = if (state.rest.is_empty()) [] else [Lines([Output.plain(state.rest)])]
		if state.told == Told {
			{ ..state, ready, is_over: Bool.True }
		} else {
			# The shell was killed, or another program took its place.
			end = match state.process.wait!() {
				Ok(Exited(code)) => Status(code)
				Ok(Signalled(code)) => Signal(code)
				Err(_) => Signal(0)
			}
			{ ..state, ready: ready.append(Over({ end, cwd: state.cwd })), is_over: Bool.True }
		}
	}
}

## An update to the page has a largest size.
parts : List(Str) -> List(Shell.Piece)
parts = |lines| {
	var $parts = []
	var $now = []
	var $size = 0.U64
	for line in lines {
		size = line.count_utf8_bytes() + 16
		if $size + size > 30_000 and !$now.is_empty() {
			$parts = $parts.append(Lines($now))
			$now = []
			$size = 0
		}
		$now = $now.append(line)
		$size = $size + size
	}
	if ($now.is_empty()) $parts else $parts.append(Lines($now))
}

## The last word of the shell in these bytes, and what is around it.
last_word : List(U8) -> Try({ before : List(U8), end : Shell.End, cwd : Str, after : List(U8) }, [NoWord])
last_word = |bytes| {
	first = bytes.find_first_index(|byte| byte == mark) ? |_| NoWord
	word = bytes.drop_first(first + 1)
	second = word.find_first_index(|byte| byte == mark) ? |_| NoWord
	stop = word.find_first_index(|byte| byte == 10) ? |_| NoWord
	code = U8.from_str(Str.from_utf8_lossy(word.take_first(second))) ? |_| NoWord
	if stop < second {
		return Err(NoWord)
	}
	cwd = Str.from_utf8_lossy(word.sublist({ start: second + 1, len: stop - second - 1 }))
	Ok({ before: bytes.take_first(first), end: Status(code), cwd, after: word.drop_first(stop + 1) })
}

refused : Cmd.RunError -> [NoFolder, NoShell(Str)]
refused = |problem| match problem {
	InvalidSetting => NoFolder
	NotGranted => NoShell("This application may not start ${Shell.path}.")
	NotFound | NotExecutable => NoShell("This system has no shell at ${Shell.path}.")
	InvalidArgument(_) => NoShell("A command can't have a zero byte.")
	TooManyProcesses(_) => NoShell("Too many programs run. Stop one, and try it again.")
	_ => NoShell("The shell did not start. Try it again.")
}

expect last_word([97, 30, 51, 30, 47, 116, 10, 98]) == Ok({ before: [97], end: Status(3), cwd: "/t", after: [98] })
expect last_word([97, 30, 51, 30, 47]) == Err(NoWord)
expect last_word("text\n".to_utf8()) == Err(NoWord)
expect parts(["a", "b"]) == [Lines(["a", "b"])] and parts([]) == []
expect parts(List.repeat(Str.repeat("a", 20_000), 2)).len() == 2
