(test "the keyboard works before anything has the focus"
  (setup
    (peers "../counter-signals"))
  (steps
    ; The first input is a shortcut.
    (press "ArrowUp" :times 2)
    (expect-visible (text "2"))

    ; Tab goes through the controls in order, and around at the end.
    (press "Tab")
    (expect-focused (button "Decrease"))
    (press "Tab")
    (expect-focused (button "Reset"))
    (press "shift+Tab")
    (expect-focused (button "Decrease"))
    (press "Enter")
    (expect-visible (text "1"))))
