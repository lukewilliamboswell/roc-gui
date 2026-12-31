; Everything costs what is in sight, and nothing the length of the log.
(test "a long list costs what is in sight"
  (setup
    (peers "../virtual-list-signals")
    (sizes "rows" 10000 100000 1000000))
  (steps
    (expect-work (turns = 1) (nodes-changed <= 400) (frame-elements <= 110) (frame-views <= 24))
    (expect-growth constant)

    ; Rows that are there already move without the application's help.
    (scroll (list "Entries") 0 60)
    (expect-work (turns = 0) (commands = 0) (frame-elements <= 110) (frame-views <= 24))

    ; The end of the page is near, so the list asks for another.
    (scroll (list "Entries") 0 2000)
    (expect-work (turns = 1) (nodes-changed <= 1100) (frame-elements <= 110) (frame-views <= 24))
    (expect-growth constant)

    ; Far beyond the page: rows without content are in sight until it answers.
    (scroll (list "Entries") 0 200000)
    (expect-work (turns = 1) (nodes-changed <= 1100) (frame-elements <= 110) (frame-views <= 24))
    (expect-growth constant)

    (click (button "Last"))
    (expect-work (turns <= 2) (nodes-changed <= 1100) (frame-elements <= 110) (frame-views <= 24))
    (expect-growth constant)

    (click (button "First"))
    (expect-work (turns <= 2) (nodes-changed <= 1100) (frame-elements <= 110) (frame-views <= 24))
    (expect-growth constant)
    (expect-visible (text "Entry 1"))
    (click (button "Select Entry 2"))
    (expect-visible (text "Entry 2 selected"))))
