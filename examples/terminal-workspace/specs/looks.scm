(test "the window has its parts, in light and dark"
  (setup (live-effects cmd))
  (steps
    (screenshot "empty")
    (type "cd /usr; seq 40; echo a problem; false")
    (press "Enter")
    (await (text "Ended with status 1."))
    (click (button "Split"))
    (type "printf 'waiting\\n\\n'; sleep 100")
    (press "Enter")
    (await (text "waiting"))
    (screenshot "light")
    (appearance dark)
    (screenshot "dark")))
