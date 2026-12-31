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

Manifest : { bundle : { name : Str } }

## Build what a release publishes, once, from the hosts that this run built:
##
##     blueprint run release-build -- VERSION HOSTS CACHE
##
## Everything to publish goes to dist/. The notes and what describes the files
## for their SBOMs go to .release-out/.
main! = |raw_args| {
	(version, hosts, cache) = match raw_args.map(OsStr.display) {
		[a, b, c] => (a, b, c)
		_ => return fail!("usage: blueprint run release-build -- VERSION HOSTS CACHE")
	}
	if Cmd.new("git").args(["diff", "--quiet", "HEAD"]).run!()?.status != Exited(0) {
		return fail!("release assembly requires clean committed sources")
	}
	# This step alone asks GitHub for something, so it alone has a token.
	Cmd.new("python3").args(["scripts/verify_release_attestations.py", "link-inputs.lock.json", "--cache", OsStr.from_str(cache)]).call!()?
	run!("python3", ["scripts/bundle_platform.py", "--hosts", hosts, "--output", ".release-out/platform", "--cache", cache, "--stage-native"])?

	# The examples, the API reference and the notes, beside the bundle.
	run!("release-package", ["test-examples"])?
	run!("release-package", ["build", version, "--platform-bundle", ".release-out/platform"])?
	Path.rename!("dist/release-notes.md", ".release-out/release-notes.md")?
	for entry in Path.list!(".release-out/platform")? {
		name = Path.filename(entry)?.display()
		if !name.ends_with(".tar.zst") {
			Path.copy!(entry, Path.utf8("dist/${name}"))?
		}
	}

	run!("python3", ["scripts/build_gui.py", version, "dist"])?
	run!("python3", ["scripts/web_archive.py", version, hosts, "dist"])?

	run!("blueprint", ["run", "docs", "--", "--docs-version", version])?
	run!("python3", ["scripts/check_docs.py"])?
	Path.copy!(".docs-out/roc-gui.pdf", Path.utf8("dist/roc-gui-${version}.pdf"))?

	run!("roc-stable", ["scripts/sbom_composition.roc", version, "dist", hosts, cache, ".release-out/sbom"])?
	manifest : Manifest
	manifest = Json.parse(Path.read_utf8!("dist/release-manifest.json")?) ?? return fail!("release manifest is invalid")
	match Env.var_str!("GITHUB_OUTPUT") {
		Ok(path) => {
			names = Path.list!("dist")?.map_try(|entry| Path.filename(entry).map_ok(Path.display))?
			tool = names.find_first(|name| name.starts_with("gui-") and name.ends_with(".tar.zst")) ?? return fail!("dist has no bundle of the gui tool")
			Path.append_utf8!(Path.utf8(path), "platform=${manifest.bundle.name}\ntool=${tool}\n")
		}
		Err(_) => Ok({})
	}
}

run! = |program, args| Cmd.new(OsStr.from_str(program)).clear_envs().envs(Env.dict!().keep_if(|(name, _)| !["GH_TOKEN", "GITHUB_TOKEN"].contains(name.display()))).env("RP_CASE_TIMEOUT_MS", "300000").args(args.map(OsStr.from_str)).call!()

fail! = |message| {
	Stderr.line!(message)?
	Err(Exit(1))
}
