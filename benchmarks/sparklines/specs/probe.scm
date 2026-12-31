; A thousand canvases of 48 bars. A sample changes the bars of one, and a
; scroll mounts nothing.
(test "a sample redraws one line of the dashboard"
  (setup (sizes "rows" 10 100 1000))
  (steps
    (expect-work (frame-elements <= 70) (frame-views <= 16))
    (expect-growth linear)
    (click (button "Probe service-2"))
    (expect-work (turns = 1) (commands <= 65) (nodes-changed <= 51) (allocations <= 480))
    (click (button "Probe service-2"))
    (expect-work (turns = 1) (commands <= 65) (nodes-changed <= 51) (allocations <= 480) (frame-elements <= 9) (frame-views <= 4))
    (expect-growth linear)
    (expect-visible (text "75 ms" 1))))
