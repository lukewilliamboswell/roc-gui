; The heights of the messages come from their text. Only those in sight are
; laid out. The application goes through all of them to see which changed.
(test "messages of any height cost what is in sight"
  (setup (sizes "rows" 100 1000 10000))
  (steps
    (expect-work (turns = 1) (frame-elements <= 60) (frame-views <= 3))
    (expect-growth linear)
    (click (button "Mark Message 1 read"))
    (expect-work (turns = 1) (commands = 4) (nodes-changed = 4) (frame-elements <= 60) (frame-views <= 3))
    (expect-growth linear)
    (scroll (list "Inbox") 0 400)
    (expect-work (turns = 0) (commands = 0) (frame-elements <= 60) (frame-views <= 3))
    (expect-growth constant)

    ; Every message gets another text.
    (click (select "Messages"))
    (click (option "Long"))
    (expect-work (turns = 1) (frame-elements <= 60))
    (expect-growth linear)
    (scroll (list "Inbox") 0 400)
    (expect-work (turns = 0) (commands = 0) (frame-elements <= 60) (frame-views <= 3))
    (expect-growth constant)

    ; And more elements.
    (click (select "Messages"))
    (click (option "With details"))
    (expect-work (turns = 1) (frame-elements <= 100))
    (expect-growth linear)
    (scroll (list "Inbox") 0 400)
    (expect-work (turns = 0) (commands = 0) (frame-elements <= 100) (frame-views <= 3))
    (expect-growth constant)))
