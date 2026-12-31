; Counts decide, and times only inform.
(test "two captures are compared"
  (setup
    (recording "before" "../../benchmarks/waits" "growth" :size 16)
    (recording "after" "../../benchmarks/waits" "growth" :size 64))
  (steps
    (copy-recording "before" "before.db")
    (copy-recording "after" "after.db")
    (press "primary+o")
    (files "before.db")
    (await (text "The verdict"))
    (press "alt+4")
    (expect-visible (text "Open a second capture to compare"))
    (click (button "Close the capture"))
    (expect-visible (text "Open a capture to begin"))

    (press "primary+o")
    (files "before.db" "after.db")
    (await (text "Counts side by side"))
    (expect-query (list "Comparison") "compare" "before" "after" :part 60)
    (screenshot "light")
    (appearance dark)
    (screenshot "dark")
    (scroll (list "Comparison") 0 5000)
    (expect-query (list "Comparison") "compare" "before" "after" :part 60)))
