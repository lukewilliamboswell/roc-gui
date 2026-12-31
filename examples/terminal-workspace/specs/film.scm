; What `gui film` shows in the README. The commands need only the shell.
(test "one terminal works while a person uses the other"
  (setup (window 900 562) (env "HOME" "/usr") (live-effects cmd))
  (steps
    (click (textbox "Command for Terminal 1"))
    (type "seq -f 'GET /plants/%g 200' 400; sleep 99")
    (press "Enter")
    (await (text "GET /plants/400 200"))
    (expect-visible (text "Running…"))
    (click (button "Split"))
    (type "printf 'plum\\nfig\\npear\\n' | sort")
    (press "Enter")
    (await (button "Run in Terminal 2"))
    (expect-visible (within (list "Output of Terminal 2") (text "plum")))
    (click (textbox "Find in Terminal 1"))
    (type "/37")
    (expect-visible (text "GET /plants/37 200"))))
