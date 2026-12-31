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
    ; The time line, the moments and the detail are asked for apart. Nothing in
    ; sight says that the last one came.
    (await-jobs)
    (expect-visible (button "Closer"))
    (press "alt+ArrowDown")
    (await-jobs)
    (expect-visible (within (list "Detail") (text "The tick")))
    (expect-work (turns <= 12) (nodes-changed <= 900) (frame-elements <= 700))
    (expect-growth constant)

    (scroll (list "Moments") 0 700)
    (await-jobs)
    (expect-growth constant)

    (click (select "Order"))
    (press "ArrowDown")
    (press "Enter")
    (await-jobs)
    (expect-growth constant)))
