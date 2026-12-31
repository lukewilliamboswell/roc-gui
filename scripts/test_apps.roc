#!/usr/bin/env roc-stable
app [main!] {
	cli: platform "https://github.com/roc-lang/basic-cli/releases/download/0.29.0/9WyaGWRAjfxQYBS6Q1BkXR3F1mauDvLUzQDaQmLVAWWC.tar.zst",
	roc: "0.1.0",
}

import cli.Cmd
import cli.OsStr
import src/Apps

## Run every application's specifications, or what the arguments name:
##
##     blueprint run test
##     blueprint run test -- examples/todos --window
main! = |args| {
	apps = if (args.is_empty()) Apps.with_specs!()?.map(OsStr.from_str) else args
	result = Cmd.new("roc").args(["cli/main.roc", "test"].map(OsStr.from_str).concat(apps)).inherit_stdio().run!()?
	match result.status {
		Exited(0) => Ok({})
		Exited(code) => Err(Exit(code))
		_ => Err(Exit(70))
	}
}
