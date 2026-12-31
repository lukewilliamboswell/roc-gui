(test "the keyboard ticks a box"
  (setup (storage "rows" "40"))
  (steps
    (press "Tab" :times 4)
    (press "Tab")
    (press "Space")
    (expect-visible (text "1 of 40 columns"))
    (screenshot "light")
    (appearance dark)
    (screenshot "dark")))
