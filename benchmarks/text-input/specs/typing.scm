; A keystroke looks through every setting, which is work for the application.
; What reaches the host and what it draws is the page of matches in sight.
(test "typing costs the page in sight, however many settings there are"
  (setup (sizes "rows" 100 1000 10000))
  (steps
    (expect-focused (textbox "Search settings"))
    (type "E")
    (expect-work (turns = 1) (commands <= 230) (nodes-changed <= 75) (nodes-removed <= 66) (frame-elements <= 40) (frame-views <= 18))
    (expect-growth linear)

    ; The matches stay the same, so only the field and the text in it change.
    (type "d")
    (expect-work (turns = 1) (commands = 1) (command-bytes <= 32) (nodes-changed = 1) (frame-elements <= 6) (frame-views <= 2))
    (expect-growth linear)
    (type "i")
    (expect-work (turns = 1) (commands = 1) (command-bytes <= 32) (nodes-changed = 1) (frame-elements <= 6) (frame-views <= 2))
    (expect-value (textbox "Search settings") "Edi")
    (expect-visible (text "Editor: option 2"))
    (expect-absent (text "Privacy: option 3"))

    (press "Enter")
    (expect-work (turns = 1) (commands <= 230) (nodes-changed <= 75) (frame-elements <= 40) (frame-views <= 18))
    (expect-growth linear)
    (expect-value (textbox "Search settings") "")
    (expect-visible (text "Privacy: option 3"))))
