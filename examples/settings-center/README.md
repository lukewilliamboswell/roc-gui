# Settings Center

A preferences window whose settings take effect at once: its theme, the size of
its text, how close its rows are, how a note is set, and how dates are written. A
search goes through all of them. A profile is different: it is saved when you say
so, and closing the window asks about one that is not.

It needs no grant. Settings are declared storage keys, so they are there at the
next launch, and one that can't be read is named and put back to what it was at
first.

It is written with `Signals`. Settings do not depend on each other, so each is a
cell, and a change wakes only what shows it.

```sh
gui dev examples/settings-center
gui test examples/settings-center
```

`Ctrl+F` searches and `Ctrl+S` saves the profile.
