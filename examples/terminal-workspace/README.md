# Terminal Workspace

Two terminals side by side. Each runs one command line at a time in the system's
shell and shows what comes while it runs. A `cd` holds for the next command, and what
was printed can be searched.

- **Frontend**: Signals. Each terminal is the same component with its own cells, so
  output in one wakes nothing in the other.
- **Grants**: `cmd` for `/bin/sh` alone, and `workers`, where each command is a job that
  sends its output. A shell can start whatever the person can, so this grant is wide.
- **Keys**: Enter runs, Escape stops, the up and down arrows bring back earlier
  commands, Ctrl+L clears, Ctrl+F searches, and Ctrl+1 and Ctrl+2 go to a terminal.

A command has no input and no screen of its own: a program that asks a question
gets no answer, and an editor or a pager can't be used here. Each command has a new
shell, which keeps the folder and no variables. The newest 10,000 lines stay.

```sh
gui dev examples/terminal-workspace
gui test examples/terminal-workspace
```

The specifications start the real shell, with commands that only print and wait.
