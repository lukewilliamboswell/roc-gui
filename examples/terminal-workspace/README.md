# Terminal Workspace

Two side-by-side shell panes that run one command at a time via `/bin/sh`,
streaming output live and supporting scrollback search. Changing directories
with `cd` persists to subsequent commands in that pane, while each command runs
in a fresh subshell without carrying over shell variables. Commands have no
stdin or PTY, so interactive prompts, editors, and pagers do not work; each
pane retains the latest 10,000 lines.

Built with `Signals` so each pane is an isolated instance with its own cells,
and streaming output in one pane never wakes the other. Requires `Grants.cmd`
for `/bin/sh` and `Grants.workers` for streaming command jobs. Because `/bin/sh`
can invoke anything the user can run, this grant is broad.

```sh
gui dev examples/terminal-workspace
gui test examples/terminal-workspace
```

Shortcuts: `Enter` runs a command, `Escape` stops it, `Up`/`Down` cycle command
history, `Ctrl+L` clears output, `Ctrl+F` searches output, and `Ctrl+1`/`Ctrl+2`
focus each pane. The specifications run the real `/bin/sh` with simple print
and sleep commands.
