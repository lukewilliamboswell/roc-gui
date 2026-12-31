# Image Library

Shows the pictures of a folder that the person chooses, small ones side by side
and one at a time. It never changes a file.

- **Frontend**: Signals. Each picture in sight is a resource of its own: it asks a
  job for its bytes when it appears, and the job is stopped when it goes.
- **Grants**: `files`, for the folder the person chooses, and `workers`, which list
  it and read the pictures.
- **Keys**: Ctrl+O chooses a folder, Ctrl+F filters, the arrows move between
  pictures, Enter opens one and Escape goes back to all of them.

```sh
gui run examples/image-library
gui test examples/image-library
```

The pictures in `fixture/` were drawn for this example.
