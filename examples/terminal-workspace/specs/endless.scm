(test "a command that never stops printing can be stopped, and typing goes on"
  (setup (live-effects cmd))
  (steps
    (type "yes")
    (press "Enter")
    (await (within (list "Output of Terminal 1") (text "y")))
    (expect-work (jobs-open = 1))
    ; The page draws and hears each letter between the updates.
    (type "echo after")
    (expect-work (turns <= 100))
    (press "Escape")
    (expect-visible (text "Stopped."))
    (press "Enter")
    (await (text "after"))
    (await (button "Run in Terminal 1"))
    (expect-work (jobs-open = 0) (job-allocations-open = 0))))
