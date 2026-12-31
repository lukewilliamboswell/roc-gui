; A choice names the one column that it changes. The bounds hold at every size.
; What grows for one column is the bytes that a write to the table copies.
(test "ticking one box leaves the others alone"
  (setup (sizes "rows" 100 1000 10000))
  (steps
    (expect-work (turns = 1) (frame-elements <= 40) (frame-views <= 20))
    (expect-growth linear)
    (click (checkbox "Column 2"))
    (expect-work (turns = 1) (commands = 2) (nodes-changed = 2) (allocations <= 70) (frame-elements <= 40) (frame-views <= 20))
    (click (checkbox "Column 2"))
    (expect-work (turns = 1) (commands = 2) (nodes-changed = 2) (allocations <= 70) (frame-elements <= 9) (frame-views <= 4))
    (expect-growth linear)

    (click (button "All"))
    (expect-work (turns = 1) (frame-elements <= 40) (frame-views <= 20))
    (expect-growth linear)
    (click (checkbox "Column 5"))
    (expect-work (turns = 1) (commands = 2) (nodes-changed = 2) (allocations <= 70))
    (click (button "None"))
    (expect-growth linear)))
