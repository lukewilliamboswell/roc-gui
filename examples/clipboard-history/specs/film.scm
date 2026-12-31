; What `gui film` shows in the README.
(test "a kept text is found, copied and pinned"
  (setup
    (window 640 400)
    (storage "history" "-https://www.roc-lang.org/packages\n-Dear Ada,\\nthank you for the note.\\n\\nYours\n-#24406b\n-ssh deploy@staging.example.com\n-Meeting moved to 14:30, room 2\n+ada@example.com"))
  (steps
    (click (textbox "Text to keep"))
    (type "The gate code is 4711")
    (click (button "Keep"))
    (expect-visible (text "7 texts kept"))
    (click (textbox "Search"))
    (type "ada")
    (expect-visible (button "Copy ada@example.com"))
    (click (button "Copy ada@example.com"))
    (await (text "Copied. Paste it in any program."))
    (expect-clipboard "ada@example.com")
    (click (button "Pin Dear Ada,"))
    (expect-visible (button "Pin Dear Ada,"))))
