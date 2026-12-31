# Animation Studio

A small editor that places rectangles and ellipses on a stage and moves them
along a timeline of 120 frames. It is written with `Tea` and needs no grant.
It works the platform's canvases, pointer captures, shortcuts and timers.

```sh
roc build --output=animation-studio examples/animation-studio/main.roc
./animation-studio
```

A press on a shape selects it, and its first movement begins an edit, so a
press alone is nothing to undo. A frame is a function of the keyframes and the
frame number: between two keyframes a shape is partway, and before the first
and after the last it stays. `Ctrl+Z` and `Ctrl+Y` undo and redo.

It does not save or export, and it animates positions only.
