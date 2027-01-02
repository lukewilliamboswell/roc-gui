#!/usr/bin/env roc-stable
app [main!] {
	cli: platform "https://github.com/roc-lang/basic-cli/releases/download/0.29.0/9WyaGWRAjfxQYBS6Q1BkXR3F1mauDvLUzQDaQmLVAWWC.tar.zst",
	roc: "0.1.0",
}

import cli.Cmd
import cli.OsStr
import cli.Stderr
import src/Apps

## Run an example, and again after each change to it:
##
##     blueprint run example animation-studio
##     blueprint run example todos --opt size
##
## It needs the host: `blueprint run build -- --host-only`.
main! = |raw_args| {
	examples = Apps.all!()?.keep_if(|folder| folder.starts_with("examples/"))
	match raw_args.map(OsStr.display) {
		[given, .. as options] if examples.contains(folder_of(given)) => {
			args = ["cli/main.roc", "dev", folder_of(given)].concat(options)
			result = Cmd.new("roc").args(args.map(OsStr.from_str)).inherit_stdio().run!()?
			match result.status {
				Exited(0) => Ok({})
				Exited(code) => Err(Exit(code))
				_ => Err(Exit(70))
			}
		}
		_ => {
			names = examples.map(|folder| "  ${folder.drop_prefix("examples/")}")
			Stderr.line!("usage: blueprint run example NAME [--opt LEVEL]\n\n${Str.join_with(names, "\n")}")?
			Err(Exit(2))
		}
	}
}

## A shell completes the name of a directory, so its path does as well.
folder_of : Str -> Str
folder_of = |given| "examples/${given.drop_prefix("examples/").drop_suffix("/")}"

expect folder_of("todos") == "examples/todos" and folder_of("examples/todos/") == "examples/todos"
