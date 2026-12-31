(test "a part that is removed stops its clock"
  (setup
    (storage "wait-ms" "600")
    (storage "reminders" "1"))
  (steps
    (click (button "Show the ticker"))
    (await (text "The ticker runs"))
    (expect-work (jobs-open = 1))
    (click (button "Hide the ticker"))
    (expect-absent (text "The ticker runs"))
    ; The ticker ticks every 20 ms. While this reminder waits, nothing but its
    ; request and its answer takes a turn.
    (click (button "Remind"))
    (await (text "All reminders rang"))
    (expect-work (turns = 2) (jobs-open = 0) (job-allocations-open = 0))))
