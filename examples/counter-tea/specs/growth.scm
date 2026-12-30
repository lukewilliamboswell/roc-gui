(test "a click costs the same however high the counter is"
  (setup
    (peers "../counter-signals")
    (sizes 4 16 64))
  (steps
    (click (button "Increase") :times size)
    (expect-growth linear)

    (click (button "Increase"))
    (expect-work (turns = 1) (nodes-changed <= 2) (nodes-removed = 0) (frame-elements <= 8))
    (expect-growth constant)))
