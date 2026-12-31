(test "a newer request takes the place of the older one"
  (setup
    ; No reminder rings while this runs, so each one is still open.
    (storage "wait-ms" "3600000")
    (storage "reminders" "256"))
  (steps
    (click (button "Restart"))
    (expect-work (turns = 1) (requests = 256) (requests-open = 256))
    (click (button "Restart"))
    (expect-work (turns = 1) (requests = 256) (requests-open = 256))
    ; The checks are answered one after another. A turn more would be the
    ; answer to a reminder that was cancelled.
    (click (button "Check"))
    (await (text "The reminders are checked"))
    (expect-work (turns = 257) (requests = 256) (requests-open = 256))))
