# Clipboard History

Stores text snippets you paste into it so you can search, pin, remove, and copy
them back to the clipboard across launches. Because Roc GUI never permits
reading the system clipboard in the background, the app records only snippets
you explicitly paste into it.

Built with `Signals` so each UI section reacts only to the cells it reads, while
storage and clipboard writes run through outbox cells. Requires
`Grants.clipboard`.

```sh
gui dev examples/clipboard-history
gui test examples/clipboard-history
```

Shortcuts: `Ctrl+N` focuses the new-snippet field, `Ctrl+Enter` saves the
entry, `Ctrl+F` focuses search, arrow keys navigate the list, and `Enter`
copies the selected snippet.
