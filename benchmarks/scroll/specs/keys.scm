(test "the keyboard reaches a stop that is out of sight"
  (setup (storage "rows" "100"))
  (steps
    (press "Tab" :times 41)
    (expect-focused (button "Save Stop 40"))
    (press "Enter")
    (expect-visible (text "Stop 40 saved"))
    (screenshot "light")
    (appearance dark)
    (screenshot "dark")))
