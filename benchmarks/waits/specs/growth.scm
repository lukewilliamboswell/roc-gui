(test "reminders cost the page and the jobs in step with their number"
  (setup
    (sizes "reminders" 16 256 4096))
  (steps
    (click (button "Remind"))
    (await (text "All reminders rang"))
    (expect-work (jobs-open = 0) (jobs-faulted = 0) (job-allocations-open = 0))
    (expect-growth linear)))
