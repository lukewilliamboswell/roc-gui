; An answer can come before the next press or be cancelled by it, so the turns
; can't be counted. `superseded.scm` of the waits counts what is cancelled.
(test "many questions in a row end with the answer to the last"
  (setup
    (recording "long" "../../benchmarks/waits" "growth" :size 4096))
  (steps
    (copy-recording "long" "before.db")
    (copy-recording "long" "after.db")
    (press "primary+o")
    (files "before.db" "after.db")
    (press "alt+4")
    (await-jobs)
    (expect-visible (text "Counts side by side"))

    ; Each press asks both captures again.
    (press "alt+4" :times 24)
    (await-jobs)
    (expect-work (requests = 24) (jobs = 24) (jobs-open = 0) (jobs-faulted = 0))
    (expect-query (list "Comparison") "compare" "long" "long" :part 40)))
