(test "todos in light and dark"
  (steps
    (click (checkbox "Return the books"))
    (screenshot "light")
    (appearance dark)
    (click (button "Edit Call the garage"))
    (screenshot "dark")
    (press "Escape")
    (press "alt+3")
    (click (button "Remove done"))
    (screenshot "empty")))
