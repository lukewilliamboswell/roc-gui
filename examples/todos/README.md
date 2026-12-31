# Todos

A todo list supporting creation, completion toggles, filtering, and inline
editing, persisted in local storage. Items stay in creation order.

Built with `Tea` and requires no grants. The new-todo input is embedded as a
`Signals` island (`Composer.roc`) so typing stays local to the island without
triggering `Tea` turns, emitting only completed items back to the main app
while receiving the open-item count as a prop.

```sh
gui dev examples/todos
gui test examples/todos
```

Shortcuts: `Ctrl+N` focuses the new-todo input, `Alt+1`–`Alt+3` switch filters,
and while editing an item `Enter` saves and `Escape` cancels.
