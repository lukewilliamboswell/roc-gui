(test "printed lines are found, and the newest is followed"
  (setup (live-effects cmd))
  (steps
    (type "seq 12000")
    (press "Enter")
    (await (button "Run in Terminal 1"))
    (await (text "12000"))
    (expect-absent (text "1"))
    (press "primary+f")
    (type "7777")
    (await (text "7777"))
    (expect-absent (text "12000"))))
