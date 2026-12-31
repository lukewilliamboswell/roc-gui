# Database Browser

A read-only SQLite viewer for inspecting tables, running `SELECT` queries, and
reading full cell values from a user-chosen database file. It never modifies
the database.

Built with `Tea` because the active query, result rows, and running worker job
transition together, and submitting a new query cancels any in-flight one.
Requires `Grants.files` (to pick a database), `Grants.sqlite` (to read it), and
`Grants.workers` (to run queries off the UI thread).

```sh
gui dev examples/database-browser
gui test examples/database-browser
```

Shortcuts: `Ctrl+O` opens a database, `Ctrl+Enter` runs the current query,
`Escape` cancels a running query, and arrow keys move through result rows.
`fixture/garden.db` is a sample database used by the specifications and ready
to open manually.
