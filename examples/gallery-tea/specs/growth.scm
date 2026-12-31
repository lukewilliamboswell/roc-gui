(test "a change is drawn where it is, and a long list costs what is in sight"
  (setup
    (peers "../gallery-signals")
    (sizes 8 32 128))
  (steps
    ; One text changes, so its part of the page is drawn again and not the rest.
    (press "F1")
    (expect-work (turns = 1) (nodes-changed = 1) (frame-elements <= 30) (frame-views <= 3))

    ; A long way down the list there are no more rows than at its start.
    (click (tab "Containers"))
    (press "Tab" :times 2)
    (expect-focused (list "Rows"))
    (press "PageDown" :times size)
    (expect-growth linear)
    (press "PageDown" :times 8)
    (expect-work (turns <= 4) (nodes-removed <= 800) (frame-elements <= 200))

    (click (tab "Second"))
    (expect-work (turns = 1) (nodes-changed <= 2))
    (expect-growth constant)))
