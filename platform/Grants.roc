import GrantHost

## Declare which optional services your app and its dependencies can use.
## Every app exports `grants : Grants.Config` beside `main`. The host seals
## the configuration once, before the first window opens.
Grants := [].{

	## One permission, made by a builder in this module.
	Grant : GrantHost.Grant

	## The type of the app's exported `grants` value.
	Config : GrantHost.Config

	## Grant nothing. Controls, drawing surfaces, timers, storage and
	## packaged assets need no grant.
	none : Config
	none = GrantHost.config([])

	## Grant each listed permission. Listing a permission twice stops launch.
	use : List(Grant) -> Config
	use = GrantHost.config

	## Let `Engine.http` reach exactly these origins. An origin is `http` or
	## `https`, an ASCII DNS name or a strict IPv4 address, and an optional
	## port, such as `"https://api.example.com"`. It covers every path at
	## that scheme, host and port. List at most 64. An empty list is valid
	## and admits no URLs.
	##
	## A request to any other origin fails before a connection opens. A
	## redirect within one origin is followed. A redirect to another
	## granted origin answers with the 3xx response. Other redirects fail.
	http : { origins : List(Str) } -> Grant
	http = |{ origins }| GrantHost.http(origins)

	## Run tasks the app declares with `with_workers` on background Roc workers.
	workers : Grant
	workers = GrantHost.workers

	## Open SQLite databases in a worker job: the app's own, or a file that a
	## person picked. List `Grants.workers` too.
	sqlite : Grant
	sqlite = GrantHost.sqlite

	## Let `Tcp` reach these endpoints from a worker job. `Exact` names a host and
	## a port, `AnyHostOn` a port on every host, and `AnyEndpoint` everything. Use
	## the narrowest that serves. A host is a DNS name or an IP address, without a
	## scheme or a wildcard. List at most 64. An empty list is valid and admits
	## nothing. List `Grants.workers` too.
	##
	## A connection to any other endpoint fails before its name is looked up.
	tcp : { endpoints : List([Exact(Str, U16), AnyHostOn(U16), AnyEndpoint]) } -> Grant
	tcp = |{ endpoints }| GrantHost.tcp(endpoints)

	## Let `Cmd` start these programs from a worker job. Write each path in full,
	## such as `"/usr/bin/codesign"`. It is compared letter by letter, so another
	## spelling of it, or a link to it, is refused. List at most 64, and
	## `Grants.workers` too.
	##
	## A program runs as the person who uses the app and can start others itself. So
	## a shell, `env` or `git` in this list lets the app run what they run.
	cmd : { programs : List(Str) } -> Grant
	cmd = |{ programs }| GrantHost.cmd(programs)

	## Take files that the person gives: `Ui.file_button`, `Ui.drop_zone`,
	## `Ui.paste_files`, `Files.pick_files`, `Files.pick_folder` and `Files.save_file`. The app gets
	## handles to what the person chose. A folder gives it everything inside, also
	## what is put there later. The person can also drag files out of the app
	## (`Ui.drag_source`), and `Files.quick_look` and `Workspace.show_in_finder` can show files
	## that the app holds. `Files.remember` lets the app open such a file again in later launches,
	## until `Files.forget`. This grant opens no path. Without it, an app that shows a
	## file button, a drop zone, `Ui.paste_files` or `Ui.drag_source` stops, and a pick, a save
	## or a request about a remembered file answers `NotGranted`.
	files : Grant
	files = GrantHost.files

	## Put text, pictures and files on the clipboard with `Clipboard`. Without
	## it, a copy answers `NotGranted`. The person can always copy from a text.
	clipboard : Grant
	clipboard = GrantHost.clipboard

	## Let `Workspace.open_url` give URLs with these schemes to other apps, such as
	## `Grants.open_urls({ schemes: ["https"] })`. Write each without its colon. The case
	## of letters makes no difference. List at most 64, and only what the app needs,
	## because a URL can come from a server. `"file"` can't be listed.
	open_urls : { schemes : List(Str) } -> Grant
	open_urls = |{ schemes }| GrantHost.open_urls(schemes)

	## Let `Workspace.open_file` open files in other apps. Opening can start
	## programs: a `.command` script runs in Terminal when its permissions allow it, and
	## a `.terminal` file has settings of Terminal, which can name a command. So an app
	## that also writes files may start any program with this grant, without `Grants.cmd`. macOS asks the person
	## first only for a file that is marked as a download. To show a file in Finder, an
	## app needs only `Grants.files`.
	open_files : Grant
	open_files = GrantHost.open_files

	## Why a configuration cannot be sealed. `entry` counts from 1.
	Problem : GrantHost.Problem

	## Validate the configuration without registering any service.
	## `expect Grants.check(grants) == Ok({})` checks it during `roc test`.
	check : Config -> Try({}, Problem)
	check = |config| GrantHost.seal(config).map_ok(|_| {})
}
