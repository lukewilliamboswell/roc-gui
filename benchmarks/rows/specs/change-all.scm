(test "changing every record costs as much for each"
  (setup
    (peers "../rows-signals")
    (sizes "rows" 100 1000 10000))
  (steps
    (expect-growth linear)
    (expect-work (turns = 1) (frame-elements <= 95) (frame-views <= 17))

    (click (button "Count every tenth"))
    (expect-growth linear)
    (expect-work (turns = 1) (frame-elements <= 95) (frame-views <= 17))

    ; New records in the place of all the old.
    (click (button "Fill"))
    (expect-growth linear)
    (expect-work (turns = 1) (frame-elements <= 95) (frame-views <= 17))

    (click (button "Clear"))
    (expect-growth linear)
    (expect-work (turns = 1) (nodes-changed <= 2) (frame-elements <= 20))
    (expect-visible (text "0 records"))))
