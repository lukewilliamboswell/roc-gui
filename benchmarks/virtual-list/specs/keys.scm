(test "the keyboard goes through a million entries"
  (setup
    (peers "../virtual-list-signals")
    (storage "rows" "1000000"))
  (steps
    ; A step up starts at the end.
    (press "alt+ArrowUp")
    (expect-visible (text "Entry 1000000 selected"))
    (expect-visible (text "Entry 1000000"))
    (press "alt+ArrowUp" :times 2)
    (expect-visible (text "Entry 999998 selected"))

    ; What is selected moves inside the page, so two rows change.
    (press "alt+ArrowUp")
    (expect-work (turns = 1) (nodes-changed <= 4) (nodes-removed = 0) (frame-views <= 5))
    (press "alt+ArrowDown")
    (expect-visible (text "Entry 999998 selected"))

    ; The list has keys of its own, which select nothing.
    (press "Tab" :times 3)
    (expect-focused (list "Entries"))
    (press "Home")
    (expect-visible (text "Entry 1"))
    (press "PageDown")
    (expect-visible (text "Entry 20"))
    (press "End")
    (expect-visible (text "Entry 1000000"))
    (expect-visible (text "Entry 999998 selected"))
    (screenshot "light")
    (appearance dark)
    (screenshot "dark")))
