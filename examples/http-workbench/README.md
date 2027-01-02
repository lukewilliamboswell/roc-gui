# HTTP Workbench

A local HTTP client that sends one request at a time, displays the response
status, headers, and formatted JSON body, and keeps a reusable request history.

Built with `Tea` because each request lifecycle transition (drafting, in-flight,
completed, cancelled, or failed) updates the form, response pane, and history
together. Requires `Grants.http` for `http://localhost:8080` and
`Grants.workers` to read response bodies off the UI thread. To target another
server, change `origin` in `main.roc`.

```sh
gui dev examples/http-workbench
gui test examples/http-workbench
```

Shortcuts: `Ctrl+L` focuses the request path, `Enter` in the path field or
`Ctrl+Enter` anywhere sends the request, and `Escape` cancels an in-flight
request.
