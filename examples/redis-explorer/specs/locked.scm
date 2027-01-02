(test "the person hears why there are no keys: locked"
  (setup (server "127.0.0.1:6379" "fixture/server.py" "locked"))
  (steps
    (await (text "This server wants a password, and Redis Explorer has none to give."))
    (click (button "Find"))
    (await (text "This server wants a password, and Redis Explorer has none to give."))
    (expect-work (jobs-open = 0) (jobs-faulted = 0) (job-allocations-open = 0))))
