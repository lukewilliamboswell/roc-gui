# Observatory

A GUI viewer for SQLite performance captures recorded by `gui observe record`.
See the [Observatory manual chapter](../../docs/observatory.adoc#viewer) for
page descriptions and keyboard shortcuts.

Captures open read-only inside worker jobs so the UI stays responsive while
queries execute, and submitting a new query cancels any older in-flight one.
It executes the same SQL queries as `gui observe query` from the `observatory/`
package. Requires `Grants.workers`, `Grants.sqlite`, `Grants.files`, and
`Grants.clipboard`.

| File | Responsibility |
| --- | --- |
| `main.roc` | Application state, message handling, and page views |
| `Reader.roc` | Worker job executing observatory queries against captures |
| `Tables.roc` | Virtualized list rendering query tables |
| `Timeline.roc` | Canvas timeline rendering ticks, frames, and moments |
| `Look.roc` | Shared colors and styles |
