(test "the person hears why there are no keys: gone"
  (setup (server "127.0.0.1:6379" "fixture/server.py" "gone"))
  (steps
    (await (text "Nothing answers at 127.0.0.1:6379. Start Redis there, and try it again."))
    (click (button "Find"))
    (await (text "Nothing answers at 127.0.0.1:6379. Start Redis there, and try it again."))
    (expect-work (jobs-open = 0) (jobs-faulted = 0) (job-allocations-open = 0))))
