#!/usr/bin/env roc-stable
app [main!] {
	cli: platform "https://github.com/roc-lang/basic-cli/releases/download/0.28.1/7brgwR8YUqfeGrkdfF1V4GPPN7DnP7ftqub9KcrTEZtr.tar.zst",
	roc: "nightly-2026-11-20-3b29392",
}

import cli.Cmd
import cli.OsStr
import cli.Path
import cli.Stderr
import cli.Stdout

## Regenerate the committed host bindings from the platform root.
##
##     blueprint run regenerate-glue
##
## `glue/RustGlue.roc` describes the bindings. CI regenerates them the same way
## and requires the committed file to match.
main! = |_args| run!("roc", ["glue", "glue/RustGlue.roc", "crates/host/src/", "platform/main.roc"])

run! : Str, List(Str) => Try({}, _)
run! = |program, args| {
	Stdout.line!("+ ${program} ${Str.join_with(args, " ")}")?
	Cmd.new(OsStr.from_str(program)).args(args.map(OsStr.from_str)).call!()
}
