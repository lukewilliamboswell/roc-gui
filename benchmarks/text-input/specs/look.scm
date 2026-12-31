(test "a search shows what it found"
  (setup (storage "rows" "1000"))
  (steps
    (type "option 10")
    (expect-visible (text "12 matches"))
    (screenshot "light")
    (appearance dark)
    (screenshot "dark")
    (click (button "Clear"))
    (expect-focused (textbox "Search settings"))
    (expect-visible (text "1000 matches"))
    (expect-visible (text "Appearance: option 1"))

    ; A search from the end of the list.
    (scroll (list "Matching settings") 0 100000)
    (expect-visible (text "Notifications: option 1000"))
    (click (textbox "Search settings"))
    (type "nothing like it")
    (expect-visible (text "0 matches"))))
