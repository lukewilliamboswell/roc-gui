(test "a report that never pauses stops no other job"
  (setup
    (storage "reminders" "256"))
  (steps
    (click (button "Report"))
    (click (button "Remind"))
    (click (button "Start clock"))
    (await (text "The clock runs"))
    (await (text "All reminders rang"))
    (expect-visible (text "Counting primes"))
    (click (button "Stop clock"))
    ; Only the report is left. It ends with the application.
    (expect-work (jobs-open = 1) (jobs-faulted = 0) (job-threads <= 7))))
