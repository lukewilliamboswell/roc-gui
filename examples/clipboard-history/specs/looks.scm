(test "the window has its parts, in light and dark"
  (setup (storage "history" "-https://example.com/a/rather/long/address/that/does/not/fit/in/the/window/at/all?really=yes\n-Dear Ada,\\nthank you for the note.\\n\\nYours\n+ada@example.com\n-#24406b"))
  (steps
    (screenshot "light")
    (click (button "Copy ada@example.com"))
    (await (text "Copied. Paste it in any program."))
    (appearance dark)
    (screenshot "dark")
    (click (button "Remove unpinned"))
    (screenshot "removed")
    (press "primary+f")
    (type "none")
    (screenshot "nothing")))
