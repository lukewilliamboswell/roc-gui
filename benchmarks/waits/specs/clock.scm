(test "the clock runs while 10,000 reminders wait on two threads"
  (setup
    (storage "reminders" "10000"))
  (steps
    (click (button "Remind"))
    (expect-work (jobs = 10000))
    (click (button "Start clock"))
    (await (text "The clock runs"))
    (expect-visible (text "10000 reminders wait"))
    ; Two threads run every job and one ends their waits. At most four more do
    ; what blocks, such as writing to storage. None is there for a waiting job.
    (expect-work (jobs-open = 10001) (job-threads <= 7))
    (click (button "Stop clock"))
    (await (text "All reminders rang"))
    (expect-work (jobs-open = 0) (jobs-faulted = 0) (job-threads <= 7) (job-allocations-open = 0))))
