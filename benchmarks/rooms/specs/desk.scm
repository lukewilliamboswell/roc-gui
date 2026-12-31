; A turn renews the handlers of the desk and its island, and the note comes and
; goes with its name. The rooms hold thousands more of each. A copy of any of
; the three would take over 100,000 bytes at the largest size.
(test "the desk changes at the same cost however many rooms there are"
  (setup (sizes "rooms" 10 160 2560))
  (steps
    (expect-growth linear)
    (click (button "Guest arrives"))
    (click (button "Guest arrives"))
    (expect-visible (text "2 guests"))
    (expect-work (turns = 1) (commands = 1) (nodes-changed = 1) (allocations <= 200) (allocated-bytes <= 50000))
    (click (button "Write a note"))
    (expect-focused (textbox "Note"))
    (expect-work (turns = 1) (allocations <= 250) (allocated-bytes <= 60000))
    (click (button "Put the note away"))
    (expect-work (turns = 1) (allocations <= 250) (allocated-bytes <= 60000))
    ; The name of a room is found among all of them.
    (click (button "Call Room 7"))
    (expect-focused (textbox "Remark on Room 7"))
    (expect-work (turns = 1) (allocations <= 200) (allocated-bytes <= 50000))))
