# Database Browser

Reads a SQLite database that the person chooses: its tables, any statement that
gives rows, and each value of a row in full. It never writes.

- **Frontend**: Tea. The statement, its rows and the job that runs it change
  together, and a new statement takes the place of one that runs.
- **Grants**: `files`, for the database the person chooses, `sqlite`, to read it,
  and `workers`, where every statement runs.
- **Keys**: Ctrl+O chooses a database, Ctrl+Enter runs the statement, Escape
  stops it, and the arrows move through the rows.

```sh
gui run examples/database-browser
gui test examples/database-browser
```

`fixture/garden.db` is a small database for the specifications, and to try.
