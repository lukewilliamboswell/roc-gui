(test "a job waits between its updates, and gives way to the next"
  (steps
    (click (button "Count"))
    (await (text "Counted to 1"))
    (await (text "Counted to the end"))
    (click (button "Count"))
    (await (text "Counted to 2"))
    (click (button "Count"))
    (await (text "Counted to the end"))
    (expect-work (jobs-open = 0))))
