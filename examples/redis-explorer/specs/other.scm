(test "the person hears why there are no keys: other"
  (setup (server "127.0.0.1:6379" "fixture/server.py" "other"))
  (steps
    (await (text "What answers at 127.0.0.1:6379 is not Redis."))
    (click (button "Find"))
    (await (text "What answers at 127.0.0.1:6379 is not Redis."))
    (expect-work (jobs-open = 0) (jobs-faulted = 0) (job-allocations-open = 0))))
