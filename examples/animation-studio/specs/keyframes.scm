(test "a layer moves from one keyframe to the next"
  (steps
    (expect-visible (text "Frame 0 of 120"))
    (click (button "Back ten frames"))
    (expect-visible (text "Already at the first frame"))

    ; The later key first, then the earlier: the order they are made in does
    ; not matter.
    (click (button "Forward ten frames") :times 4)
    (drag (shape "Title card") 200 200)
    (expect-visible (text "280, 270"))
    (click (button "Back ten frames") :times 3)
    (expect-visible (text "Frame 10 of 120"))
    (drag (shape "Title card") -100 -100)
    (expect-visible (text "180, 170"))
    (expect-visible (text "Keyframes in document: 2"))

    ; A third of the way in frames is a third of the way in pixels.
    (click (button "Forward ten frames"))
    (expect-visible (text "213, 203"))

    ; Before the first key and after the last nothing moves.
    (click (button "Forward ten frames") :times 4)
    (expect-visible (text "Frame 60 of 120"))
    (expect-visible (text "280, 270"))
    (click (button "Back ten frames") :times 6)
    (expect-visible (text "180, 170"))

    ; Another key at the same frame takes the place of the first.
    (click (button "Add keyframe") :times 2)
    (expect-visible (text "Keyframes in document: 3"))

    ; A press on the track goes to the frame there.
    (click (canvas "Timeline track"))
    (expect-visible (text "Frame 60 of 120"))
    (drag (canvas "Timeline track") 1000 0)
    (expect-visible (text "Frame 120 of 120"))
    (click (button "Forward ten frames"))
    (expect-visible (text "Already at the last frame"))))
