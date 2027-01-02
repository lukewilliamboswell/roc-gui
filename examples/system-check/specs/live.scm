(test "a job tries a connection and another runs a program"
  (setup
    (live-effects tcp cmd))
  (steps
    (click (button "Connect"))
    (await (text "Nothing listens on the port"))
    (click (button "Run a program"))
    (await (text "It said a word"))
    (expect-work (jobs-open = 0) (jobs-faulted = 0) (job-allocations-open = 0))))
