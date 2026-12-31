; From when there was much work, to a tick, to the frame that drew it, and back.
(test "a slow moment leads to what caused it"
  (setup
    (recording "report" "../../benchmarks/waits" "report"))
  (steps
    (copy-recording "report" "report.db")
    (press "primary+o")
    (files "report.db")
    (await (text "The verdict"))
    (press "alt+2")
    (await (within (list "Moments") (button 1)))
    (expect-query (list "Moments") "moments" "report" :part 40)
    (expect-visible (text "Choose a moment"))

    ; The first moment is the tick that mounted the application.
    (press "alt+ArrowDown")
    (await (within (list "Detail") (text "The tick")))
    (expect-query (list "Detail") "tick" "report" :id "SELECT MIN(id) FROM ticks" :part 40)
    (scroll (list "Detail") 0 5000)
    (expect-query (list "Detail") "tick" "report" :id "SELECT MIN(id) FROM ticks" :part 12)
    ; The frame that drew it, which leads back to the tick.
    (click (within (list "Detail") (button 1)))
    (await (within (list "Detail") (text "The frame")))
    (expect-query (list "Detail") "frame" "report" :id "SELECT MIN(id) FROM frames")
    (press "alt+ArrowLeft")
    (await (within (list "Detail") (text "The tick")))

    ; The next moment is the same frame.
    (press "alt+ArrowDown")
    (await (within (list "Detail") (text "The frame")))
    (expect-query (list "Detail") "frame" "report" :id "SELECT MIN(id) FROM frames")
    (screenshot "light")
    (appearance dark)
    (screenshot "dark")

    ; A quarter of the time around it, and all of it again.
    (click (button "Closer"))
    (expect-disabled (button "Whole run") false)
    (press "alt+w")
    (await-jobs)
    (expect-query (list "Moments") "moments" "report" :part 40)
    (expect-work (requests-open = 1) (jobs-open = 0) (jobs-faulted = 0))))
