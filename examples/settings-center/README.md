# Settings Center

A preferences window whose appearance, font size, row density, notification,
and date-format settings apply immediately and can be filtered with live
search. Profile edits require an explicit save, and closing the window with
unsaved profile changes triggers a leave guard.

Built with `Signals` because individual preferences are independent cells, so
changing one updates only the controls that read it. Requires no grants:
settings persist via declared local-storage keys, and any unreadable stored
value is flagged and reset to its default.

```sh
gui dev examples/settings-center
gui test examples/settings-center
```

Shortcuts: `Ctrl+F` focuses search and `Ctrl+S` saves the profile.
