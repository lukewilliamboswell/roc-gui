# File Explorer

A read-only browser for inspecting a user-chosen folder and previewing the
beginning of files inside it. It never navigates outside the chosen folder,
never follows symlinks, and never writes to disk.

Built with `Tea` because navigation history, current directory, filter, and
preview state change together. Requires `Grants.files` (for the chosen folder)
and `Grants.workers` (to list directories and read file previews off the UI
thread). Open a folder with the toolbar button, by dropping it onto the window,
or by pasting it.

```sh
gui dev examples/file-explorer
gui test examples/file-explorer
```

Shortcuts: `Ctrl+O` picks a folder, `Ctrl+F` filters entries, arrow keys and
`Enter` navigate the list, and `Alt+Left`, `Alt+Right`, and `Alt+Up` move back,
forward, and up a directory. Icons are from Lucide; see
[icons/NOTICE.md](icons/NOTICE.md).
