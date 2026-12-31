; Every query of the pack is there, and answers what the tool answers.
(test "a query answers what the tool answers"
  (setup
    (recording "report" "../../benchmarks/waits" "report"))
  (steps
    (copy-recording "report" "report.db")
    (press "primary+o")
    (files "report.db")
    (await (text "The verdict"))
    (press "alt+3")
    (await (text "The longest ticks"))
    (expect-query (list "Answers") "ticks" "report" :part 200)
    (screenshot "light")
    (press "primary+c")
    (await (text "Copied"))

    ; The menu of queries by its keys: from `ticks` on to `effects`.
    (click (select "Query"))
    (press "ArrowDown" :times 6)
    (press "Enter")
    (await (text "Requests by service"))
    (expect-query (list "Answers") "effects" "report" :part 200)
    (click (select "Query"))
    (press "ArrowDown")
    (press "Enter")
    (await (text "Jobs by how they ended"))
    (expect-query (list "Answers") "jobs" "report" :part 200)

    ; A tick in an answer opens on the timeline, and the way back is short.
    (click (within (list "Answers") (button 1)))
    (await (within (list "Detail") (text "The tick")))
    (press "alt+ArrowLeft")
    (await (text "Jobs by how they ended"))))
