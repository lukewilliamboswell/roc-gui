#!/usr/bin/env roc-stable
app [main!] {
	cli: platform "https://github.com/roc-lang/basic-cli/releases/download/0.29.0/9WyaGWRAjfxQYBS6Q1BkXR3F1mauDvLUzQDaQmLVAWWC.tar.zst",
	roc: "0.1.0",
}

import cli.Cmd
import cli.Env
import cli.OsStr
import cli.Stderr

## Build the counters, the galleries and the checks of services as web pages, and
## drive them in the Chromium that CHROME names:
##
##     CHROME=PATH blueprint run web            # build and check
##     blueprint run web -- build               # build only, into .gui/web
main! = |args| {
	only_build = match args.map(OsStr.display) {
		[] => False
		["build"] => True
		_ => return fail!("usage: blueprint run web [-- build]")
	}
	if !only_build and Env.var_str!("CHROME").is_err() {
		return fail!("CHROME must name a Chromium; `blueprint run web -- build` needs none")
	}
	node!(["--test", "web/build.test.mjs"])?
	sites = ["counter-tea", "counter-signals", "gallery-tea", "gallery-signals", "service-check", "desktop-check", "no-grants"].map(|name| { source: "examples/${name}/main.roc", site: ".gui/web/${name}" })
	for { source, site } in sites {
		node!(["web/build.mjs", source, site])?
	}
	if only_build {
		return Ok({})
	}
	# The checks of services have their own script, since a server has to answer.
	drawn = sites.map(|{ site, .. }| site).keep_if(|site| site.contains("/counter-") or site.contains("/gallery-"))
	node!(["web/check.mjs"].concat(drawn))?
	node!(["web/check-services.mjs", ".gui/web/service-check", ".gui/web/desktop-check", ".gui/web/no-grants"])
}

node! : List(Str) => Try({}, _)
node! = |args| Cmd.new("node").args(args.map(OsStr.from_str)).call!()

fail! = |message| {
	Stderr.line!(message)?
	Err(Exit(1))
}
