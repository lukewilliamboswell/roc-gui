(test "a report that crashes ends alone"
  (setup
    (storage "reminders" "16"))
  (steps
    (click (button "Remind"))
    (click (button "Broken report"))
    (await (text "The report was lost"))
    (expect-work (jobs = 1) (jobs-faulted = 1))
    (await (text "All reminders rang"))
    (expect-work (jobs-open = 0) (job-allocations-open = 0))))
