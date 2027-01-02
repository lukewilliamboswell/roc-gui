(test "a turn does not touch the 10,000 reminders that wait"
  (setup
    (storage "wait-ms" "3600000")
    (storage "reminders" "10000"))
  (steps
    (click (button "Remind"))
    ; The clock is stopped already, so this turn asks for nothing. A copy of
    ; what waits would take 8 bytes for each reminder at the very least.
    (click (button "Stop clock"))
    (expect-work (turns = 1) (jobs-open = 10000) (allocated-bytes <= 50000))))
