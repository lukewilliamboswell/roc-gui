# HTTP Workbench

Writes one request at a time to a server on this computer, and shows the answer:
its status, its headers and its body, with JSON laid out. What was sent is listed
and can be used again.

- **Frontend**: Tea. A request goes from written to waiting to answered, stopped or
  failed, and each step changes the form, the answer and the history together.
- **Grants**: `http` for one server, `http://localhost:8080`, and `workers`, which
  read the body beside the page. To work on another server, change `origin` in
  `main.roc`.
- **Keys**: Ctrl+L goes to the path, Enter there or Ctrl+Enter anywhere sends, and
  Escape stops waiting.

```sh
gui dev examples/http-workbench
gui test examples/http-workbench
```
