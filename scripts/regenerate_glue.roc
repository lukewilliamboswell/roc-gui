#!/usr/bin/env roc-stable
app [main!] {
	cli: platform "https://github.com/roc-lang/basic-cli/releases/download/0.29.0/9WyaGWRAjfxQYBS6Q1BkXR3F1mauDvLUzQDaQmLVAWWC.tar.zst",
	roc: "0.1.0",
}

import cli.Cmd
import cli.Env
import cli.OsStr
import cli.Path
import cli.Stderr

## Generate the host's bindings from the platform with `glue/RustGlue.roc`:
##
##     scripts/regenerate_glue.roc           # write them
##     scripts/regenerate_glue.roc --check   # compare the committed ones
main! = |args| match args.map(OsStr.display) {
	[] => generate!(committed)
	["--check"] => {
		fresh = Path.join(Env.temp_dir!(), "roc-gui-glue-${Cmd.new("git").args(["rev-parse", "--short", "HEAD"]).capture!()?.trim()}")
		Path.create_all!(fresh)?
		made = generate!(fresh.display())
		same = Path.read_bytes!(Path.join(fresh, file)) == Path.read_bytes!(Path.utf8("${committed}/${file}"))
		Path.delete_all!(fresh)?
		made?
		if (same) Ok({}) else fail!("${committed}/${file} differs from what glue/RustGlue.roc generates; run scripts/regenerate_glue.roc")
	}
	_ => fail!("usage: scripts/regenerate_glue.roc [--check]")
}

committed = "crates/host/src"

file = "roc_platform_abi.rs"

generate! : Str => Try({}, _)
generate! = |directory| Cmd.new("roc").args(["glue", "glue/RustGlue.roc", OsStr.from_str(directory), "platform/main.roc"]).call!()

fail! = |message| {
	Stderr.line!(message)?
	Err(Exit(1))
}
