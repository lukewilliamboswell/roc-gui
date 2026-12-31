; A newer question takes the place of the older one, which nobody waits for.
(test "a newer question cancels the older one"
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

    ; Each press is a turn that asks both captures again, which takes longer
    ; than the press. An answer to each question would be another 24 turns.
    (press "alt+4" :times 24)
    (await-jobs)
    (expect-work (requests = 24) (jobs = 24) (turns <= 34) (jobs-open = 0) (jobs-faulted = 0))
    (expect-query (list "Comparison") "compare" "long" "long" :part 40)))
