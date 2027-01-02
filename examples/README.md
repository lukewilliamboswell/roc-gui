# Example applications

Each subdirectory is a complete Roc GUI application with its specifications
beside it. Every example's README documents its frontend, required grants, and
keyboard shortcuts.

Install or build the `gui` CLI as shown in
[Getting started](../docs/getting-started.adoc), then run any example from the
repository root:

```sh
gui dev examples/todos     # run with live reload
gui test examples/todos    # run specifications
```

Start with `counter-tea` and `counter-signals`, then read `todos`.

| Example | Description | Frontend | Key concepts |
| --- | --- | --- | --- |
| [counter-tea](counter-tea/) | Minimal counter | Tea | Smallest `Tea` application |
| [counter-signals](counter-signals/) | Identical counter | Signals | Same UI tree and shared spec via `peers` |
| [todos](todos/) | Todo list | Tea + Signals | `Signals` island inside `Tea`, local storage, keyboard navigation |
| [settings-center](settings-center/) | Preferences window | Signals | Controls, themes, storage, `guard_leave` close confirmation |
| [clipboard-history](clipboard-history/) | Saved text snippets | Signals | Clipboard copy, persistent storage, search, pinning |
| [animation-studio](animation-studio/) | Keyframe shape editor | Tea | 2D canvas, pointer capture, timeline playback, undo/redo |
| [file-explorer](file-explorer/) | Read-only file browser | Tea | User-chosen folders, file watching, worker directory listing |
| [image-library](image-library/) | Folder image viewer | Signals | Per-row `Worker.resource` image loading for visible rows |
| [database-browser](database-browser/) | Read-only SQLite browser | Tea | Worker SQL queries, pagination, query cancellation |
| [http-workbench](http-workbench/) | Local HTTP client | Tea | HTTP requests, formatted JSON bodies, request history |
| [redis-explorer](redis-explorer/) | Read-only Redis browser | Tea | Raw TCP protocol (RESP) in worker jobs, clipboard copy |
| [terminal-workspace](terminal-workspace/) | Split shell workspace | Signals | Streaming subprocess output in worker jobs, search |

Platform-coverage applications exercise individual features rather than
complete user workflows:

| Example | Purpose |
| --- | --- |
| [gallery-tea](gallery-tea/), [gallery-signals](gallery-signals/) | Every built-in UI element in both frontends |
| [service-check](service-check/) | Every cross-platform (desktop + web) service and its failure modes |
| [desktop-check](desktop-check/) | Desktop-only services: SQLite and opening files in default apps |
| [system-check](system-check/) | Linux and macOS services: TCP sockets and subprocess commands |
| [no-grants](no-grants/) | Verifies `NotGranted` responses when grants are omitted |

The capture viewer is also a complete Roc GUI application in
[observatory/viewer](../observatory/viewer/).
