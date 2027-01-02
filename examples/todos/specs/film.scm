; What `gui film` shows in the README.
(test "todos are added together, ticked off and filtered"
  (setup (window 640 400))
  (steps
    (click (textbox "New todo"))
    (type "Buy oat milk, Book the dentist")
    (expect-visible (text "Enter adds 2 todos"))
    (press "Enter")
    (expect-visible (text "5 of 5 open"))
    (click (checkbox "Call the garage"))
    (expect-visible (text "4 of 5 open"))
    (click (tab "Open"))
    (expect-absent (checkbox "Call the garage"))
    (click (button "Edit Water the plants"))
    (type "Water the tomatoes")
    (press "Enter")
    (expect-visible (checkbox "Water the tomatoes"))))
