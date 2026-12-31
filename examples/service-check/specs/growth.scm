(test "each request costs the same, whatever else is open"
  (setup
    (sizes 4 16 64))
  (steps
    (click (button "Wait a second") :times size)
    (expect-growth linear)
    (click (button "Read the note"))
    (await (text "Not done: Missing"))
    (expect-work (turns = 2) (requests = 1) (commands <= 4) (nodes-changed <= 2))
    (advance-time 1000)
    (expect-visible (text "It rang at 1000"))
    (expect-growth linear)))
