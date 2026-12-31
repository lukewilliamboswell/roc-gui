; The bounds hold at every size, so none of these counts grows. What grows is
; what the application allocates: `rows` makes the whole view again, and in
; `rows-signals` the first write of a turn copies the table's index.
(test "changing one record costs the same however many there are"
  (setup
    (peers "../rows-signals")
    (sizes "rows" 100 1000 10000))
  (steps
    ; The first press moves the focus, for which GPUI draws all that is in
    ; sight again. The second draws the record and what holds it.
    (click (button "Count Record 2"))
    (expect-work (turns = 1) (commands = 1) (nodes-changed = 1) (frame-elements <= 95) (frame-views <= 17) (frame-parts <= 18))
    (click (button "Count Record 2"))
    (expect-work (turns = 1) (commands = 1) (command-bytes <= 16) (nodes-changed = 1) (nodes-removed = 0) (frame-elements <= 20) (frame-views <= 4) (frame-parts <= 18))
    (expect-growth linear)
    (expect-visible (text "2"))

    ; One record is no longer selected and another is.
    (click (button "Select Record 2"))
    (click (button "Select Record 3"))
    (expect-work (turns = 1) (commands <= 3) (nodes-changed <= 3) (frame-elements <= 95) (frame-parts <= 18))
    (expect-growth linear)
    (expect-visible (text "Record 3 selected"))

    ; Selecting it again changes nothing.
    (click (button "Select Record 3"))
    (expect-work (turns = 1) (commands = 0) (nodes-changed = 0) (frame-elements <= 20) (frame-views <= 4))

    (click (button "Delete Record 3"))
    (expect-work (turns = 1) (commands <= 3) (nodes-changed <= 2) (nodes-removed = 11) (frame-elements <= 95) (frame-parts <= 19))
    (expect-growth linear)
    (expect-absent (text "Record 3"))
    (expect-visible (text "Nothing selected"))

    (click (button "Add"))
    (expect-work (turns = 1) (commands <= 41) (nodes-changed = 12) (nodes-removed = 0) (frame-elements <= 95) (frame-parts <= 18))
    (expect-growth linear)

    ; Two records change places, which changes neither.
    (click (button "Swap ends"))
    (expect-work (turns = 1) (commands = 2) (nodes-changed = 0) (nodes-removed = 0) (frame-elements <= 95) (frame-parts <= 19))
    (expect-growth linear)))
