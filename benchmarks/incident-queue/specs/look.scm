(test "a queue keeps what belongs to an incident while it changes"
  (setup (storage "rows" "6"))
  (steps
    (click (button "Note on incident 3"))
    (click (textbox "Note for incident 3"))
    (type "The valve sticks.")
    (click (button "Add urgent"))
    (click (button "Promote incident 6"))

    ; The open field has moved with its incident.
    (expect-value (textbox "Note for incident 3") "The valve sticks.")
    (press "Tab" :times 1)
    (click (button "Note on incident 3"))
    (expect-visible (text "The valve sticks."))
    (click (button "Acknowledge incident 1"))
    (click (button "Note on incident 2"))
    (expect-visible (text "7 in the queue"))
    (screenshot "light")
    (appearance dark)
    (screenshot "dark")

    ; The focus does not stay with an incident that has left.
    (click (button "Dismiss incident 1"))
    (click (button "Replace incident 2"))
    (expect-absent (textbox "Note for incident 2"))
    (expect-visible (text "Incident 8"))
    (expect-visible (text "2 closed"))))
