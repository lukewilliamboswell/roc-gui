# roc-gui

Build applications with a graphical user interface in
[Roc](https://www.roc-lang.org), drawn by [GPUI](https://www.gpui.rs). One
application runs on Linux, macOS and Windows, and in a browser.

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

- **Two ways to write**: `Tea`, with a model, messages and an update, or `Signals`, with
  cells that the view follows. Both have the same elements.
- **What applications need**: text editors, lists of any length, dialogs, menus and a
  canvas; files, web requests, databases, connections and programs; jobs beside the page.
- **Asks first**: an application declares what it may reach, and the person can take it
  back.
- **Tested as it is used**: specifications click, type and read as a person does,
  with or without a display.
- **Measured**: a recording holds what an application costs, from an event to its frame.

## Examples

Each is a [whole application](examples/) in Roc, filmed while one of its specifications
runs it.

| | |
| :---: | :---: |
| [![A person adds two todos at once, ticks one off and edits another in place](https://lukewilliamboswell.github.io/roc-gui/gallery/todos.png)](examples/todos/)<br>[Todos](examples/todos/) | [![Pictures of a folder grow with a slider, and one is opened](https://lukewilliamboswell.github.io/roc-gui/gallery/image-library.png)](examples/image-library/)<br>[Image Library](examples/image-library/) |
| [![A shape is dragged to a place at two moments of a time line, and then moves between them](https://lukewilliamboswell.github.io/roc-gui/gallery/animation-studio.png)](examples/animation-studio/)<br>[Animation Studio](examples/animation-studio/) | [![A theme and a text size are chosen and change the window at once](https://lukewilliamboswell.github.io/roc-gui/gallery/settings-center.png)](examples/settings-center/)<br>[Settings Center](examples/settings-center/) |
| [![A table of a database is opened, and a statement is typed and run](https://lukewilliamboswell.github.io/roc-gui/gallery/database-browser.png)](examples/database-browser/)<br>[Database Browser](examples/database-browser/) | [![A request is sent, and its answer comes as laid out JSON](https://lukewilliamboswell.github.io/roc-gui/gallery/http-workbench.png)](examples/http-workbench/)<br>[HTTP Workbench](examples/http-workbench/) |
| [![A person walks into a folder, reads the start of its files and filters them](https://lukewilliamboswell.github.io/roc-gui/gallery/file-explorer.png)](examples/file-explorer/)<br>[File Explorer](examples/file-explorer/) | [![One terminal runs a program while a second one sorts words, and the output is searched](https://lukewilliamboswell.github.io/roc-gui/gallery/terminal-workspace.png)](examples/terminal-workspace/)<br>[Terminal Workspace](examples/terminal-workspace/) |
| [![A text is kept, another is found, copied and pinned](https://lukewilliamboswell.github.io/roc-gui/gallery/clipboard-history.png)](examples/clipboard-history/)<br>[Clipboard History](examples/clipboard-history/) | [![Keys of a Redis server are looked for, and their values are read](https://lukewilliamboswell.github.io/roc-gui/gallery/redis-explorer.png)](examples/redis-explorer/)<br>[Redis Explorer](examples/redis-explorer/) |
| [![Three recordings show how the costs of an application grow, and two are compared](https://lukewilliamboswell.github.io/roc-gui/gallery/observatory.png)](observatory/viewer/)<br>[Observatory](observatory/viewer/) | |

## Start

With [Roc](https://www.roc-lang.org) on your `PATH`, install the tool from the URL in the
[release notes](https://github.com/lukewilliamboswell/roc-gui/releases):

```sh
roc install gui "<tool-bundle-url>"
roc run gui help
```

[Getting started](docs/getting-started.adoc) goes from nothing to a counter that runs and is
tested. The [manual](https://lukewilliamboswell.github.io/roc-gui/) has the rest, with the
API reference. The [examples](examples/) are whole applications to read and try.

The platform is young and changes between releases. Contributions and reports are welcome.

## Contribute

Read [AGENTS.md](AGENTS.md) for the principles and the
[contributor guide](docs/development.adoc) for the tasks. The license is in
[LICENSE](LICENSE), and notices of others' work are in
[THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md).
