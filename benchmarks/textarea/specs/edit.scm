; An editor and its application say the whole text to each other, so bytes grow
; with the note. The number of commands and what is drawn do not.
(test "an edit of a long note is one change"
  (setup (sizes "bytes" 1000 10000 100000))
  (steps
    (expect-growth linear)
    (click (button "Sign"))
    (expect-work (turns = 1) (commands <= 4) (nodes-changed <= 4) (allocations <= 80) (frame-elements <= 8) (frame-views <= 2))
    (expect-growth linear)
    (click (textbox "Note"))
    (type "x")
    (expect-work (turns = 1) (commands <= 2) (nodes-changed = 2) (allocations <= 80) (frame-elements <= 8) (frame-views <= 2))
    (expect-growth linear)
    (type "y")
    (expect-work (turns = 1) (commands = 2) (nodes-changed = 2) (allocations <= 80) (frame-elements <= 8) (frame-views <= 2))
    (expect-growth linear)
    (expect-visible (text "Not saved"))

    ; The caret moves without the application.
    (press "ArrowUp")
    (expect-work (turns = 0) (commands = 0))))
