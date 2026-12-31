(test "a change costs the same however many came before it"
  (setup
    (sizes 4 16 64))
  (steps
    (click (switch "Compact rows") :times size)
    (expect-growth linear)
    (click (slider "Text size"))
    (press "ArrowRight")
    ; One number and the size of the window's text.
    (expect-work (turns = 1) (nodes-changed <= 4) (requests = 0))
    (expect-growth constant)
    (press "primary+f")
    (expect-growth constant)
    (type "clock")
    (expect-growth constant)
    (click (button "Reading"))
    (expect-growth constant)))
