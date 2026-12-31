(test "messages show what they have"
  (setup (storage "rows" "50"))
  (steps
    (click (button "Mark Message 2 read"))
    (expect-visible (text "49 unread"))
    (click (select "Messages"))
    (click (option "Long"))
    (screenshot "long-light")
    (click (select "Messages"))
    (click (option "With details"))
    (appearance dark)
    (screenshot "details-dark")))
