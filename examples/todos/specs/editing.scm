(test "todos are added, edited in place and removed"
  (steps
    (expect-visible (text "3 of 3 open"))
    (expect-focused (textbox "New todo"))
    (type "Buy milk, Buy bread")
    (expect-visible (text "Enter adds 2 todos"))
    (press "Enter")
    (expect-visible (checkbox "Buy milk"))
    (expect-visible (text "5 of 5 open"))
    ; The part for new todos hears of the others.
    (expect-visible (text "5 open. Commas separate several todos."))

    ; The text to edit is selected, so typing replaces it.
    (click (button "Edit Buy milk"))
    (expect-focused (textbox "Todo"))
    (type "Buy oat milk")
    (press "Enter")
    (expect-visible (checkbox "Buy oat milk"))
    (expect-absent (checkbox "Buy milk"))
    (expect-focused (button "Edit Buy oat milk"))

    ; Escape leaves it as it was.
    (press "Enter")
    (type "Nothing")
    (press "Escape")
    (expect-visible (checkbox "Buy oat milk"))
    (expect-focused (button "Edit Buy oat milk"))

    ; A todo without words is no todo.
    (press "Enter")
    (press "Backspace")
    (press "Enter")
    (expect-absent (checkbox "Buy oat milk"))
    (click (button "Remove Buy bread"))
    (expect-visible (text "3 of 3 open"))))
