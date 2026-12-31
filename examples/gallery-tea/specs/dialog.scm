(test "a dialog keeps the keyboard until it closes"
  (setup
    (peers "../gallery-signals"))
  (steps
    (click (menu "Actions"))
    (click (menuitem "Remove…"))
    (expect-visible (dialog "Remove the fruit?"))
    (screenshot "dialog-light")
    (appearance dark)
    (screenshot "dialog-dark")
    (expect-focused (button "Cancel"))
    (press "Tab")
    (expect-focused (button "Remove"))
    (press "Tab")
    (expect-focused (button "Cancel"))
    (press "Escape")
    (expect-absent (dialog "Remove the fruit?"))
    (expect-focused (menu "Actions"))))
