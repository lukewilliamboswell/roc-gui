(test "the application can end past its own question"
  (steps
    (click (button "Unsaved"))
    (click (button "Quit now"))
    (expect-ended)))
