(test "a quit waits for the jobs that save, and for no others"
  (steps
    (click (button "Count"))
    (click (button "Save twice"))
    (close-window)
    ; The page goes on, takes the answer and asks for the next job.
    (await (text "Saved the first"))
    (await-jobs)
    (expect-ended)))
