; What `gui film` shows in the README.
(test "a shape is given two places, and moves between them"
  (setup (window 1180 738))
  (steps
    (drag (shape "Title card") 20 100)
    (click (button "Forward ten frames") :times 4)
    (drag (shape "Title card") 300 -90)
    (expect-visible (text "Keyframes in document: 2"))
    (click (button "Back ten frames") :times 4)
    (click (button "Play"))
    (advance-time 2400)
    (expect-visible (text "Playing"))))
