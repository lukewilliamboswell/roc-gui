(test "asking again for every reminder costs in step with their number"
  (setup
    (storage "wait-ms" "3600000")
    (sizes "reminders" 16 256 4096))
  (steps
    (click (button "Restart"))
    (expect-growth linear)
    ; This cancels every request under its key and asks for a new one.
    (click (button "Restart"))
    (expect-growth linear)))
