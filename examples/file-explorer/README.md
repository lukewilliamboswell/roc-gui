# File Explorer

Looks into one folder that the person chooses, and shows how a file in it starts.
It never leaves that folder, follows no links and changes nothing.

- **Frontend**: Tea. Where a person is, was and goes next is one piece of state,
  and each step changes several parts of it.
- **Grants**: `files`, for the folder the person chooses, and `workers`, which list
  folders and read files beside the page.
- **Keys**: Ctrl+O chooses a folder, Ctrl+F filters, the arrows and Enter move
  through the list, and Alt with Left, Right and Up goes back, forward and up.

```sh
gui dev examples/file-explorer
gui test examples/file-explorer
```

The icons are from Lucide: see [icons/NOTICE.md](icons/NOTICE.md).
