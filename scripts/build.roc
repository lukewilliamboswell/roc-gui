#!/usr/bin/env roc-stable
app [main!] {
	cli: platform "https://github.com/roc-lang/basic-cli/releases/download/0.29.0/9WyaGWRAjfxQYBS6Q1BkXR3F1mauDvLUzQDaQmLVAWWC.tar.zst",
	roc: "0.1.0",
}

import cli.Cmd
import cli.OsStr
import cli.Path
import cli.Stderr
import cli.Stdout
import cli.System
import src/Apps
import src/Checks

usage = "usage: blueprint run build -- [--debug] [--host-only] [--film] [--skip-inputs] [--generate-inputs]"

## Build the native host, stage it beside its linker inputs, and build every
## application with it.
main! = |raw_args| {
	args = raw_args.map(OsStr.display)
	if !args.all(|arg| ["--debug", "--host-only", "--film", "--skip-inputs", "--generate-inputs"].contains(arg)) {
		return fail!(usage)
	}
	target = match (System.target!().os(), System.target!().arch()) {
		(Linux(_), X64) => "x64glibc"
		(MacOS(_), Arm64) => "arm64mac"
		(Windows(_), X64) => "x64mingw"
		_ => return fail!("unsupported native host")
	}
	if args.contains("--film") and target == "x64mingw" {
		return fail!("films are made on Linux or macOS")
	}
	# Captures name the host's sources.
	commit = Cmd.new("git").args(["rev-parse", "HEAD"]).capture!()?.trim()
	dirty = Cmd.new("git").args(["status", "--porcelain"]).capture!()?.trim() != ""
	run! = |program, words| {
		Cmd.new(OsStr.from_str(program)).args(words.map(OsStr.from_str)).env("ROC_GUI_HOST_COMMIT", OsStr.from_str(commit)).env("ROC_GUI_HOST_DIRTY", if (dirty) "1" else "0").call!()
	}
	# The Windows adapter builds with a toolchain of its own.
	if target != "x64mingw" {
		profile = if (args.contains("--debug")) [] else ["--release"]
		film = if (args.contains("--film")) ["--features", "roc-gui-host/film"] else []
		run!("python3", ["scripts/run_cargo.py", "build", "--locked", "--package", "roc-gui-host"].concat(profile).concat(film))?
	}
	run!("python3", ["scripts/native_build.py", "--target", target].concat(args.drop_if(|arg| ["--host-only", "--film"].contains(arg))))?
	Stdout.line!("Built platform/targets/${target}/libhost.a")?
	if args.contains("--host-only") {
		return Ok({})
	}

	failed = Checks.run!(Apps.all!()?.map(|folder| { name: folder, program: "roc", args: ["cli/main.roc", "build", folder] }), 1200)?
	if (failed.is_empty()) Ok({}) else fail!("these do not build: ${Str.join_with(failed, ", ")}")
}

fail! = |message| {
	Stderr.line!(message)?
	Err(Exit(1))
}
