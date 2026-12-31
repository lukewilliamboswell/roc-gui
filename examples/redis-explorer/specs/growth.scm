(test "a server with many keys costs no more to look into"
  (setup
    (server "127.0.0.1:6379" "fixture/server.py" size)
    (sizes 4000 16000 64000))
  (steps
    (await (text "The first 1,000"))
    (press "ArrowDown")
    (await (text "stream, 2 items, never expires"))
    (expect-growth constant)
    (click (button "More keys"))
    (await (text "The first 2,000"))
    (expect-growth constant)
    (click (button "queue:mail"))
    (await (text "letter 1"))
    (expect-growth constant)
    ; The server gives every name that it has to look at, and one comes back.
    (press "primary+f")
    (type "visit:000777")
    (expect-growth constant)
    (press "Enter")
    (await (button "visit:000777"))
    (expect-growth linear)))
