(test "a report that never pauses stops no other job"
  (setup
    (storage "reminders" "256"))
  (steps
    (click (button "Report"))
    (click (button "Start clock"))
    (await (text "The clock runs"))
    (click (button "Remind"))
    ; A job ends some time after it is stopped, and the reminders take longer.
    (click (button "Stop clock"))
    (await (text "All reminders rang"))
    (expect-visible (text "Counting primes"))
    ; Only the report is left. It ends with the application.
    (expect-work (jobs-open = 1) (jobs-faulted = 0) (job-threads <= 7))))
