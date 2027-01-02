# Animation Studio

A keyframe editor for placing rectangles and ellipses on a stage and animating
their positions across a 120-frame timeline. Built with `Tea` and requires no
grants; demonstrates canvases, pointer capture, keyboard shortcuts, and timers.

Clicking a shape selects it, and dragging starts an edit (a bare click does not
create an undo step). Frame positions interpolate linearly between keyframes
and hold steady before the first and after the last. It animates positions only
and does not save or export projects.

```sh
gui dev examples/animation-studio
gui test examples/animation-studio
```

Shortcuts: `Ctrl+Z` undoes and `Ctrl+Y` redoes. Icons are from Lucide; see
[icons/NOTICE.md](icons/NOTICE.md).
