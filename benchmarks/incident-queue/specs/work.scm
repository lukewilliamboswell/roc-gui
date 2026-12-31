; Each action names the incident that it changes. The bounds hold at every
; size. What grows is the bytes that a write to the table copies.
(test "work on one incident leaves the queue alone"
  (setup (sizes "rows" 100 1000 10000))
  (steps
    (expect-work (turns = 1) (frame-elements <= 110) (frame-views <= 4))
    (expect-growth linear)

    (click (button "Acknowledge incident 2"))
    (expect-work (turns = 1) (commands = 3) (nodes-changed = 3) (allocations <= 80) (frame-elements <= 110) (frame-views <= 4))
    (expect-growth linear)

    ; A field opens, takes a note and closes.
    (click (button "Note on incident 2"))
    (expect-work (turns = 1) (commands <= 10) (nodes-changed <= 4) (nodes-removed <= 3) (frame-elements <= 110))
    (expect-growth linear)
    (click (textbox "Note for incident 2"))
    (type "R")
    (expect-work (turns = 1) (commands <= 1) (nodes-changed <= 1) (allocations <= 80) (frame-elements <= 110))
    (expect-growth linear)
    (press "Enter")
    (expect-absent (textbox "Note for incident 2"))

    (click (button "Promote incident 5"))
    (expect-work (turns = 1) (commands = 1) (nodes-changed = 0) (nodes-removed = 0) (frame-elements <= 110))
    (expect-growth linear)
    (click (button "Replace incident 3"))
    (expect-work (turns = 1) (commands <= 5) (nodes-changed <= 21) (nodes-removed <= 20) (frame-elements <= 110))
    (expect-growth linear)
    (click (button "Dismiss incident 4"))
    (expect-work (turns = 1) (commands <= 3) (nodes-changed <= 2) (nodes-removed <= 20) (frame-elements <= 110))
    (expect-growth linear)
    (click (button "Add urgent"))
    (expect-work (turns = 1) (commands <= 4) (nodes-changed <= 21) (nodes-removed = 0) (frame-elements <= 110))
    (expect-growth linear)))
