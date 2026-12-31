# Clipboard History

Keeps the texts that the person pastes into it, and copies each one back with a
press. Texts can be searched, pinned and removed, and they are there at the next
launch.

An application can put a text on the clipboard. It never sees what other programs
put there, so this one keeps only what it is given, and says so.

- **Frontend**: Signals. Each part of the window reads the few cells that it shows,
  and what goes to the disk and to the clipboard is posted beside the change.
- **Grants**: `clipboard`, to copy.
- **Keys**: Ctrl+N goes to the new text, Ctrl+Enter keeps it, Ctrl+F searches, the
  arrows move through the list, and Enter copies.

```sh
gui run examples/clipboard-history
gui test examples/clipboard-history
```
