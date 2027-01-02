(test "much output costs by its lines, and typing does not"
  (setup (live-effects cmd) (sizes 500 2000 8000))
  (steps
    (type "seq " size)
    (expect-growth constant)
    (press "Enter")
    (await (button "Run in Terminal 1"))
    ; The lines come in as many turns as time allows, so their work has a bound:
    ; however many come, only those near the window are drawn.
    (expect-work (jobs = 1) (commands <= 1500) (nodes-changed <= 2000))
    (type "echo next")
    (expect-growth constant)
    (press "primary+f")
    (type "77")
    ; Every line is looked at.
    (expect-growth linear)))
