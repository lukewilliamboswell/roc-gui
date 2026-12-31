; The program goes through all todos in a turn, so what it allocates grows with
; them. So does the text that it keeps, which is one command. What it changes in
; the window and what is drawn does not grow.
(test "one todo costs the same among many"
  (setup (sizes "sample" 10 100 1000))
  (steps
    ; A letter that changes no more than the hint stays in the island.
    (type "ab")
    (expect-work (turns = 2) (commands = 1) (nodes-changed = 1))
    (expect-growth constant)
    (press "Enter")
    (expect-work (turns = 1) (commands <= 64) (frame-elements <= 80))
    (expect-growth linear)
    (click (checkbox "Errand 2"))
    (expect-work (turns = 1) (commands = 6) (nodes-changed = 4) (frame-elements <= 80) (frame-views <= 20))
    (expect-growth linear)
    (click (button "Edit Errand 3"))
    (expect-work (turns = 1) (commands <= 40) (nodes-changed = 7) (nodes-removed = 7) (frame-elements <= 80))
    (expect-growth linear)
    (type "x")
    (expect-work (turns = 1) (commands = 1) (nodes-changed = 1))
    (expect-growth linear)
    (press "Escape")
    (expect-work (turns = 1) (commands <= 40) (nodes-changed = 7) (nodes-removed = 7) (frame-elements <= 80))
    (expect-growth linear)
    (click (button "Remove Errand 4"))
    (expect-work (turns = 1) (commands = 4) (nodes-removed = 7) (frame-elements <= 80))
    (expect-growth linear)))
