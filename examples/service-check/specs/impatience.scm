(test "a person who waits for a job that saves is told, and can quit without it"
  (steps
    (click (button "Save for long"))
    (click (button "Quit"))
    (advance-time 1999)
    (click (button "Draft"))
    (expect-visible (text "The draft is a draft"))
    (advance-time 1)
    (stay)
    (click (button "Read the note"))
    (await (text "Not done: Missing"))
    ; Whoever closes the window again is told again.
    (close-window)
    (leave)
    (await-jobs)
    (expect-ended)))
