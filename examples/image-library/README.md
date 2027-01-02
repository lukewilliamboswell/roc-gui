# Image Library

A read-only viewer for browsing images inside a user-chosen folder as a
resizable thumbnail grid or full-size single image. It never modifies files.

Built with `Signals` so each visible thumbnail binds to its own
`Worker.resource`, loading bytes when it scrolls into view and cancelling its
job when it scrolls out. Requires `Grants.files` (for the folder) and
`Grants.workers` (for directory listing and image reads).

```sh
gui dev examples/image-library
gui test examples/image-library
```

Shortcuts: `Ctrl+O` picks a folder, `Ctrl+F` filters by name, arrow keys move
between images, `Enter` opens the selected image, and `Escape` returns to the
grid. Sample images in `fixture/` were created for this example.
