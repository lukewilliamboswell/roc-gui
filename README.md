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

## Start

[Getting started](docs/getting-started.adoc) goes from nothing to a counter that runs and is
tested. The [manual](https://lukewilliamboswell.github.io/roc-gui/) has the rest, with the
API reference. The [examples](examples/) are whole applications to read and try.

The platform is young and changes between releases. Contributions and reports are welcome.

## Contribute

Read [AGENTS.md](AGENTS.md) for the principles and the
[contributor guide](docs/development.adoc) for the tasks. The license is in
[LICENSE](LICENSE), and notices of others' work are in
[THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md).
