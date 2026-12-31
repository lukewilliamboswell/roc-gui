; A capture without an end is read again until it has one.
(test "a capture is read while it is written"
  (setup
    (recording "early" "../../benchmarks/waits" "growth" :size 16 :stopped)
    (recording "late" "../../benchmarks/waits" "growth" :size 64))
  (steps
    (copy-recording "early" "run.db")
    (press "primary+o")
    (files "run.db")
    (await (text "The verdict"))
    (expect-count (text "unfinished") 2)
    (press "alt+2")
    (await (within (list "Moments") (button 1)))
    (advance-time 5000)
    (expect-query (list "Moments") "moments" "early" :part 16)

    ; What the recorder adds shows by itself.
    (copy-recording "late" "run.db")
    (await (text "complete"))
    (press "alt+1")
    (await (text "The verdict"))
    (expect-query (list "Overview") "overview" "late" :part 60)
    (expect-work (jobs-faulted = 0))))
