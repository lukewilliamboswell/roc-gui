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
import src/Apps
import src/Checks
import src/MachineCode
import src/Samples

## Everything `blueprint run check` checks. It needs no built host.
##
##     blueprint run check              # every check below
##     scripts/check_all.roc --staged   # machine code in the Git index alone
##
## `roc-stable`, which Blueprint.roc fetches, runs the scripts. Bare `roc` is
## the latest numbered release: the platform, its applications and its
## benchmarks name no compiler and check without a warning with it.
main! = |args| {
	if args.map(OsStr.display) == ["--staged"] {
		return machine_code!(Staged)
	}
	nixpkgs!()?
	machine_code!(Tracked)?

	scripts = roc_files!("scripts")?
	modules = ["MachineCode", "Parity", "ReleaseVersion", "Samples"]
	# `roc check` fails on a warning too, and `roc test` runs the expectations
	# of every module that a root reaches, the platform's among them.
	roots = Apps.all!()?.map(|folder| "${folder}/main.roc").append("cli/main.roc")
	samples = samples!()?
	checks : List(Checks.Check)
	checks = [
		{ name: "Pins", program: "roc-policy", args: ["check-pins", "--root", "."] },
		{ name: "Repository policy", program: "roc-policy", args: ["check"] },
		{ name: "Host bindings", program: "roc-stable", args: ["scripts/regenerate_glue.roc", "--check"] },
		{ name: "Release and dependency tests", program: "python3", args: ["-m", "unittest", "discover", "-s", "scripts"] },
		{ name: "Format of scripts", program: "roc-stable", args: ["fmt", "--check", "scripts"] },
		{ name: "Format", program: "roc", args: ["fmt", "--check", "platform", "cli", "observatory", "examples", "benchmarks", "glue", ".docs-out/samples"] },
	].concat(modules.map(|name| { name: "Test ${name}", program: "roc-stable", args: ["test", "scripts/src/${name}.roc"] })).concat(scripts.map(|script| { name: "Check ${script}", program: "roc-stable", args: ["check", script] })).concat(samples.map(|root| { name: "Samples ${root}", program: "roc", args: ["check", "--no-cache", root] })).concat(roots.map(|root| { name: "Check ${root}", program: "roc", args: ["check", "--no-cache", root] })).concat(roots.map(|root| { name: "Test ${root}", program: "roc", args: ["test", "--no-cache", root] }))

	failed = Checks.run!(checks, 700)?
	if failed.is_empty() {
		Stdout.line!("PASS ${checks.len().to_str()} checks")
	} else {
		fail!("${failed.len().to_str()} of ${checks.len().to_str()} checks failed:\n  ${Str.join_with(failed, "\n  ")}")
	}
}

# Write the manual's samples, and answer the applications that they make.
samples! : () => Try(List(Str), _)
samples! = || {
	output = Path.utf8(".docs-out/samples")
	if Path.exists!(output)? {
		Path.delete_all!(output)?
	}
	var $apps = []
	for chapter in Path.list!(Path.utf8("docs"))?.keep_if(|path| Path.display(path).ends_with(".adoc")) {
		name = Path.filename(chapter).map_ok(Path.display)?.drop_suffix(".adoc")
		for file in Samples.files(name, Path.read_utf8!(chapter)?) {
			folder = ".docs-out/samples/${file.folder}"
			Path.create_all!(Path.utf8(folder))?
			Path.write_utf8!(Path.utf8("${folder}/${file.name}"), file.text)?
			if file.name == "main.roc" {
				$apps = $apps.append("${folder}/main.roc")
			}
		}
	}
	Ok($apps)
}

# The development environment and the linker inputs build from one nixpkgs
# revision. Each names it, so that a change of Blueprint.roc alone never
# changes where a linker input came from.
nixpkgs! : () => Try({}, _)
nixpkgs! = || {
	blueprint = after(Path.read_utf8!("Blueprint.roc")?, "github:NixOS/nixpkgs/")
	pinned = after(Path.read_utf8!("dependencies/nixpkgs-pin.nix")?, "rev = \"")
	if blueprint == pinned and blueprint != "" {
		Stdout.line!("PASS nixpkgs revision")
	} else {
		fail!("Blueprint.roc names nixpkgs ${blueprint} and dependencies/nixpkgs-pin.nix ${pinned}; move both together")
	}
}

# The revision that follows `start`.
after : Str, Str -> Str
after = |source, start|
	match Str.split_first(source, start) {
		Ok({ after: rest, .. }) => Str.from_utf8_lossy(rest.to_utf8().take_first(40))
		Err(_) => ""
	}

# Machine code is produced by a verified release, never committed. `Staged`
# reads what the next commit would record; `Tracked` reads every tracked file
# in the checkout.
machine_code! : [Staged, Tracked] => Try({}, _)
machine_code! = |scope| {
	listing = match scope {
		Staged => ["diff", "--cached", "--name-only", "--diff-filter=ACMR", "-z"]
		Tracked => ["ls-files", "-z"]
	}
	paths = Cmd.new("git").args(listing.map(OsStr.from_str)).capture!()?.split_on("\u(0)").keep_if(|path| !path.is_empty())
	var $rejected = []
	for path in paths {
		bytes = match scope {
			Staged => Cmd.new("git").args(["show", ":${path}"]).run!()?.require_success()?.stdout_bytes
			# A file that is deleted and not yet staged has no bytes.
			Tracked => if (Path.is_file!(Path.utf8(path)) ?? False) Path.read_bytes!(Path.utf8(path))? else []
		}
		match MachineCode.kind(bytes) {
			Some(kind) => {
				$rejected = $rejected.append("${path}: ${kind}")
			}
			None => {}
		}
	}
	if !$rejected.is_empty() {
		return fail!("compiled machine code must be produced by a verified release, not committed:\n  ${Str.join_with($rejected, "\n  ")}")
	}
	Stdout.line!("PASS machine code: none in ${paths.len().to_str()} files")
}

# The `.roc` files directly inside `directory`, in a stable order.
roc_files! : Str => Try(List(Str), _)
roc_files! = |directory| {
	names = Path.list!(Path.utf8(directory))?.map_try(|entry| Path.filename(entry).map_ok(Path.display))?
	Ok(names.keep_if(|name| name.ends_with(".roc")).map(|name| "${directory}/${name}").sort_with(Apps.by_name))
}

fail! = |message| {
	Stderr.line!("error: ${message}")?
	Err(Exit(1))
}
