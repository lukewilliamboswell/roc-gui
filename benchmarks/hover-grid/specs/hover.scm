; The bounds hold at every size: a cell that lights up draws itself, its row
; and what holds them, and the other rows are placed as they were. What grows
; is the application asking every row of cells whether it holds the one that
; changed.
(test "a cell lights up without the grid being drawn"
  (setup (sizes "cells" 100 1000 10000))
  (steps
    (expect-growth linear)
    (hover (group "Cell 7"))
    (expect-work (turns = 1) (commands = 1) (nodes-changed = 1) (frame-elements <= 8) (frame-views <= 5) (frame-parts <= 210))
    (expect-growth linear)

    ; One is left and another entered.
    (hover (group "Cell 8"))
    (expect-work (turns <= 2) (commands = 2) (nodes-changed = 2) (frame-elements <= 10) (frame-views <= 7) (frame-parts <= 210))
    (expect-growth linear)
    (hover (group "Cell 98"))
    (expect-work (turns <= 2) (commands = 2) (nodes-changed = 2) (frame-elements <= 10) (frame-views <= 7) (frame-parts <= 210))
    (expect-growth linear)

    ; Clearing the trail names the cells of the trail.
    (click (button "Clear"))
    (expect-work (commands <= 4) (nodes-changed <= 4))
    (expect-growth linear)))
