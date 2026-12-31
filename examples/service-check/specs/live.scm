(test "a job tries a connection and another runs a program"
  (setup
    (live-effects tcp cmd))
  (steps
    (click (button "Check the service"))
    (await (text "Nothing listens on the port"))
    (click (button "Ask the system"))
    (await (text "Linux"))
    (expect-work (jobs-open = 0) (jobs-faulted = 0) (job-allocations-open = 0))))
