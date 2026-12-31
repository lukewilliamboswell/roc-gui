# roc-gui

Build graphical user interfaces in [Roc](https://www.roc-lang.org), rendered by
[GPUI](https://www.gpui.rs). The same application runs on Linux, macOS, Windows,
and web browsers.

```roc
update = |count, msg| match msg {
	Increase => (count + 1, Tea.none())
}

view = |count| Ui.window(
	{ title: "Counter" },
	[
		Ui.text(count.to_str(), {}),
		Ui.button("Increase", { on_press: Increase }),
	],
)
```

Write applications using either `Tea` (a single model, messages, and an `update`
function) or `Signals` (reactive cells that the view subscribes to directly).
Both share the same elements: text editors, virtualized lists, dialogs, menus,
canvases, and system services for files, HTTP, SQLite, TCP, clipboard, and
background worker jobs.

Applications declare every external capability up front in `grants`, and users
can inspect or revoke grants at runtime. Specifications drive the compiled
application through real pointer and keyboard events, headless or windowed, and
built-in performance captures record work from input event to painted frame.

## Examples

Each example is a complete Roc application, filmed while running one of its
specifications.

| | |
| :---: | :---: |
| [![Adding two todos, checking one off, and editing another inline](https://lukewilliamboswell.github.io/roc-gui/gallery/todos.png)](examples/todos/)<br>[Todos](examples/todos/) | [![Resizing folder thumbnails with a slider and opening an image](https://lukewilliamboswell.github.io/roc-gui/gallery/image-library.png)](examples/image-library/)<br>[Image Library](examples/image-library/) |
| [![Dragging a shape between two timeline keyframes and playing back the animation](https://lukewilliamboswell.github.io/roc-gui/gallery/animation-studio.png)](examples/animation-studio/)<br>[Animation Studio](examples/animation-studio/) | [![Switching theme and text size in Settings Center](https://lukewilliamboswell.github.io/roc-gui/gallery/settings-center.png)](examples/settings-center/)<br>[Settings Center](examples/settings-center/) |
| [![Opening a SQLite table and running a query in Database Browser](https://lukewilliamboswell.github.io/roc-gui/gallery/database-browser.png)](examples/database-browser/)<br>[Database Browser](examples/database-browser/) | [![Sending an HTTP request and viewing the formatted JSON response](https://lukewilliamboswell.github.io/roc-gui/gallery/http-workbench.png)](examples/http-workbench/)<br>[HTTP Workbench](examples/http-workbench/) |
| [![Browsing a folder, previewing file headers, and filtering entries](https://lukewilliamboswell.github.io/roc-gui/gallery/file-explorer.png)](examples/file-explorer/)<br>[File Explorer](examples/file-explorer/) | [![Running commands in split terminals and searching the output](https://lukewilliamboswell.github.io/roc-gui/gallery/terminal-workspace.png)](examples/terminal-workspace/)<br>[Terminal Workspace](examples/terminal-workspace/) |
| [![Saving, searching, copying, and pinning entries in Clipboard History](https://lukewilliamboswell.github.io/roc-gui/gallery/clipboard-history.png)](examples/clipboard-history/)<br>[Clipboard History](examples/clipboard-history/) | [![Searching Redis keys and inspecting their values](https://lukewilliamboswell.github.io/roc-gui/gallery/redis-explorer.png)](examples/redis-explorer/)<br>[Redis Explorer](examples/redis-explorer/) |
| [![Inspecting scaling growth across three captures and comparing two runs in Observatory](https://lukewilliamboswell.github.io/roc-gui/gallery/observatory.png)](observatory/viewer/)<br>[Observatory](observatory/viewer/) | |

## Start

With [Roc](https://www.roc-lang.org) on your `PATH`, install the `gui` CLI using
the bundle URL from the
[release notes](https://github.com/lukewilliamboswell/roc-gui/releases):

```sh
roc install gui "<tool-bundle-url>"
roc run gui help
```

Follow [Getting started](docs/getting-started.adoc) to build, run, and test a
counter application. The full [manual](https://lukewilliamboswell.github.io/roc-gui/)
covers the platform and API reference, and [examples/](examples/) contains
complete applications to read and run.

The API is still changing between releases. Bug reports and contributions are
welcome.

## Contribute

Read [AGENTS.md](AGENTS.md) for project principles and the
[contributor guide](docs/development.adoc) for development workflows. Licensing
is in [LICENSE](LICENSE), and third-party notices are in
[THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md).
