#!/usr/bin/env roc-stable
app [main!] {
	cli: platform "https://github.com/roc-lang/basic-cli/releases/download/0.29.0/9WyaGWRAjfxQYBS6Q1BkXR3F1mauDvLUzQDaQmLVAWWC.tar.zst",
	roc: "0.1.0",
}

import cli.Cmd
import cli.OsStr

## Check the format of the Rust crates and lint them, those for the browser
## with their own target.
main! = |_args| {
	cargo!(["fmt", "--all", "--", "--check"])?
	cargo!(["clippy", "--locked", "--workspace", "--exclude", "roc-gui-web", "--exclude", "roc-gui-web-app", "--all-targets", "--no-deps", "--", "-D", "warnings"])?
	cargo!(["clippy", "--locked", "--target", "wasm32-unknown-unknown", "--package", "roc-gui-web", "--package", "roc-gui-web-app", "--no-deps", "--", "-D", "warnings"])
}

cargo! : List(Str) => Try({}, _)
cargo! = |args| Cmd.new("python3").args(["scripts/run_cargo.py"].concat(args).map(OsStr.from_str)).call!()
