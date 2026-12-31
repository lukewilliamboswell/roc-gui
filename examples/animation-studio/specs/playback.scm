(test "playback moves on with the clock and stops"
  (steps
    (click (button "Play"))
    (expect-visible (text "Playing"))
    (advance-time 500)
    (expect-visible (text "Frame 10 of 120"))
    (click (button "Pause"))
    (expect-visible (text "Paused at frame 10"))
    (expect-work (requests-open = 0))
    (advance-time 500)
    (expect-visible (text "Frame 10 of 120"))
    ; After the last frame it starts again.
    (click (button "Play"))
    (advance-time 5550)
    (expect-visible (text "Frame 0 of 120"))))
