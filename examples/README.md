# Example applications

Each directory is a whole application, as a person would use it, with its specifications
beside it. Its README says what it does, which grants it needs and which keys it has.

Build the `gui` tool as [Getting started](../docs/getting-started.adoc) says. Then, from the
root of the repository:

```sh
gui dev examples/todos     # run it
gui test examples/todos    # run its specifications
```

Start with a counter, then read `todos`.

| Example | What it is | Written with | Shows |
| --- | --- | --- | --- |
| [counter-tea](counter-tea/) | a counter | Tea | the smallest application |
| [counter-signals](counter-signals/) | the same counter | Signals | that both make the same elements |
| [todos](todos/) | a todo list | both | a `Signals` island in a `Tea` application, storage, use by keyboard |
| [settings-center](settings-center/) | a preferences window | Signals | controls, themes, storage, a guard on closing |
| [clipboard-history](clipboard-history/) | texts to copy again | Signals | copying and storage |
| [animation-studio](animation-studio/) | an editor of moving shapes | Tea | a canvas, dragging, a timeline, undo |
| [file-explorer](file-explorer/) | a file manager that only reads | Tea | a folder that the person chooses, and its changes |
| [image-library](image-library/) | a viewer of pictures | Signals | one job for each row of pictures in sight |
| [database-browser](database-browser/) | a reader of SQLite files | Tea | queries in jobs, a table, stopping |
| [http-workbench](http-workbench/) | an HTTP client | Tea | requests to one server, and their answers |
| [redis-explorer](redis-explorer/) | a reader of a Redis server | Tea | a protocol over TCP in jobs |
| [terminal-workspace](terminal-workspace/) | two terminals | Signals | programs in jobs, and output as it comes |

These show the platform rather than a product:

| Example | What it is |
| --- | --- |
| [gallery-tea](gallery-tea/), [gallery-signals](gallery-signals/) | every element |
| [service-check](service-check/) | one button for each service that every system has, and how each fails |
| [desktop-check](desktop-check/) | databases, and files that open in other programs |
| [system-check](system-check/) | connections and commands, which Linux and macOS offer |
| [no-grants](no-grants/) | the same requests without a grant |

The viewer of recordings is an application too, in [observatory/viewer](../observatory/viewer/).
