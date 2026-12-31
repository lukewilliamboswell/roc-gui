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

	## Allow `Http` requests to the listed origins. Each origin specifies `http`
	## or `https`, an ASCII hostname or IPv4 address, and an optional port (for
	## example, `"https://api.example.com"`), covering all paths on that origin.
	## At most 64 origins may be listed; an empty list permits none.
	##
	## Requests to unlisted origins fail before connecting. Same-origin redirects
	## are followed automatically; redirects to another granted origin return the
	## 3xx response to the app; redirects elsewhere fail with `NotGranted`. In a
	## browser, redirects to any granted origin are followed automatically unless
	## custom headers are set, in which case redirects fail with `Unavailable`.
	http : { origins : List(Str) } -> Grant
	http = |{ origins }| GrantHost.http(origins)

	## Run tasks registered with `with_workers` on background worker threads.
	workers : Grant
	workers = GrantHost.workers

	## Open private SQLite databases or read user-chosen SQLite files inside
	## worker jobs. Requires `Grants.workers` as well.
	sqlite : Grant
	sqlite = GrantHost.sqlite

	## Allow `Tcp` connections to the listed endpoints from worker jobs. `Exact`
	## matches one host and port, `AnyHostOn` matches a port on any host, and
	## `AnyEndpoint` permits any destination. Use the narrowest scope needed.
	## Hosts are DNS names or IP addresses without schemes or wildcards. List at
	## most 64 endpoints; an empty list permits none. Requires `Grants.workers`.
	##
	## Connections to unlisted endpoints fail before DNS resolution.
	tcp : { endpoints : List([Exact(Str, U16), AnyHostOn(U16), AnyEndpoint]) } -> Grant
	tcp = |{ endpoints }| GrantHost.tcp(endpoints)

	## Allow `Cmd` to execute the listed program paths from worker jobs. Paths
	## must be full exact paths (such as `"/usr/bin/codesign"`); alternate
	## spellings and symlinks are rejected. List at most 64 programs. Requires
	## `Grants.workers`.
	##
	## Spawned programs run with the user's privileges and may launch child
	## processes, so granting a shell, `env`, or `git` grants broad execution.
	cmd : { programs : List(Str) } -> Grant
	cmd = |{ programs }| GrantHost.cmd(programs)

	## Allow receiving user-chosen files and folders via `Ui.drop_zone`,
	## `Ui.paste_files`, `Files.pick_files`, `Files.pick_folder`, and
	## `Files.save_file`, plus `Workspace.show_in_folder`, `Files.changes`, and
	## `Files.remember` / `Files.forget`. Does not grant ambient path access; a
	## chosen folder grants access to its descendants.
	##
	## Without this grant, mounting a drop zone or `paste_files` triggers a
	## contract error, and file dialogs or bookmark requests return `NotGranted`.
	files : Grant
	files = GrantHost.files

	## Allow writing text and PNG images to the clipboard via `Clipboard`.
	## Without it, copy requests return `NotGranted`. Users can always copy
	## selected text natively.
	clipboard : Grant
	clipboard = GrantHost.clipboard

	## Allow `Workspace.open_url` for the listed URI schemes (without colons,
	## case-insensitive), such as `Grants.open_urls({ schemes: ["https"] })`.
	## List at most 64 schemes and keep the set narrow; `"file"` is disallowed.
	open_urls : { schemes : List(Str) } -> Grant
	open_urls = |{ schemes }| GrantHost.open_urls(schemes)

	## Allow `Workspace.open_file` to open user files in their default desktop
	## apps. Because opening a script or executable can run arbitrary code,
	## combine this carefully with file-writing APIs. Revealing a file in the
	## file manager requires only `Grants.files`.
	open_files : Grant
	open_files = GrantHost.open_files

	## Why a configuration cannot be sealed. `entry` counts from 1.
	Problem : GrantHost.Problem

	## Validate the configuration without registering any service.
	## `expect Grants.check(grants) == Ok({})` checks it during `roc test`.
	check : Config -> Try({}, Problem)
	check = |config| GrantHost.seal(config).map_ok(|_| {})
}
