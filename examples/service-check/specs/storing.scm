(test "a job keeps a file, and removes it"
  (steps
    (click (button "Store in a job"))
    (await (text "3 lines, then Missing"))
    (expect-work (jobs-open = 0) (jobs-faulted = 0) (job-allocations-open = 0))))
