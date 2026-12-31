(test "a request without an answer can be stopped"
  (steps
    (click (button "Fetch"))
    (expect-visible (text "Asking the server"))
    (expect-work (requests-open = 2))
    (click (button "Stop"))
    (advance-time 1)
    (expect-visible (text "Stopped"))
    (click (button "Wait a second"))
    (expect-work (requests = 1) (requests-open = 2))))
