; The page costs what is in sight, however long the run was.
(test "a longer capture costs the page no more"
  (setup
    (sizes 256 1024 4096)
    (recording "run" "../../benchmarks/waits" "growth" :size size))
  (steps
    (copy-recording "run" "run.db")
    (press "primary+o")
    (files "run.db")
    (await (text "The verdict"))
    (press "alt+2")
    (await (within (list "Moments") (button 1)))
    (await (button "Closer"))
    (press "alt+ArrowDown")
    (await (within (list "Detail") (text "The tick")))
    (expect-work (turns <= 12) (nodes-changed <= 900) (frame-elements <= 700))
    (expect-growth constant)

    (scroll (list "Moments") 0 700)
    (expect-growth constant)

    (click (select "Order"))
    (press "ArrowDown")
    (press "Enter")
    (await (within (list "Moments") (button 1)))
    (expect-growth constant)))
