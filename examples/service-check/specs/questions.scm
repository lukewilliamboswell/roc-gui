(test "a person who was asked something else is told after that"
  (steps
    (click (button "Save for long"))
    (click (button "Unsaved"))
    (close-window)
    (click (button "Quit now"))
    (advance-time 2000)
    (stay)
    (advance-time 1)
    (leave)
    (await-jobs)
    (expect-ended)))
