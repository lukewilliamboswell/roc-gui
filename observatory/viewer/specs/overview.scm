; What the viewer says of a capture is what `gui observe query` says.
(test "a capture says what it is and what it does not have"
  (setup
    (recording "report" "../../benchmarks/waits" "report"))
  (steps
    (expect-visible (text "Open a capture to begin"))
    (copy-recording "report" "report.db")
    (press "primary+o")
    (files "report.db")
    (await (text "The verdict"))
    (expect-query (list "Overview") "overview" "report" :part 60)
    (screenshot "light")
    (appearance dark)
    (screenshot "dark")
    (scroll (list "Overview") 0 5000)
    (expect-query (list "Overview") "overview" "report" :part 60)))
