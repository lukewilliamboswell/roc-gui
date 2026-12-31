# Observatory

A viewer for the captures that `gui observe record` writes. Its pages and what
they answer are in the [observatory chapter](../../docs/observatory.adoc#viewer).

It opens captures read-only in worker jobs, so the page stays free while a query
runs, and a newer question cancels the older one. The queries are those of
`gui observe query`, from the package in `observatory/`.

| File | Holds |
|---|---|
| `main.roc` | The state, what each message does, and the pages |
| `Reader.roc` | The worker job that asks a capture the queries |
| `Tables.roc` | Answers as one list that draws the lines in sight |
| `Timeline.roc` | The drawing of work over time |
| `Look.roc` | Shared colours and styles |

Its grants are workers, SQLite, files and the clipboard.
