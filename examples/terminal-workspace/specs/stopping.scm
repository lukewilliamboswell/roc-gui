(test "output comes while a command runs, and stopping ends it"
  (setup (live-effects cmd))
  (steps
    (type "echo first; sleep 100; echo never")
    (press "Enter")
    (await (text "first"))
    (expect-visible (button "Stop Terminal 1"))
    ; One command runs at a time, and the next one can be written.
    (type "echo next")
    (press "Enter")
    (expect-value (textbox "Command for Terminal 1") "echo next")
    (press "Escape")
    (expect-visible (text "Stopped."))
    (press "Enter")
    (await (text "next"))
    (expect-absent (text "never"))
    (await (button "Run in Terminal 1"))
    (expect-work (requests-open = 0) (jobs-open = 0))))
