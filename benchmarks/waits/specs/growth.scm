(test "reminders cost the page and the jobs in step with their number"
  (setup
    (storage "wait-ms" "3600000")
    (sizes "reminders" 16 256 4096))
  (steps
    (click (button "Remind"))
    (expect-growth linear)
    ; Every answer has a turn of its own while the reminders wait. Reminders
    ; that ring share turns as they happen to arrive, so they can't be counted.
    (click (button "Check"))
    (await (text "The reminders are checked"))
    (expect-growth linear)))
