; A scroll region mounts and draws all that it holds, so that the keyboard and
; assistive technology reach it. Its cost is the size of the content. The
; `virtual-list` benchmark shows the other choice.
(test "scrolling draws all that is mounted and asks nothing of the application"
  (setup (sizes "rows" 100 1000 10000))
  (steps
    (expect-growth linear)
    (scroll (scroll "Stops") 0 60)
    (expect-work (turns = 0) (commands = 0) (nodes-changed = 0) (allocations = 0))
    (expect-growth linear)
    (scroll (scroll "Stops") 0 60)
    (expect-work (turns = 0) (commands = 0) (nodes-changed = 0) (allocations = 0))
    (expect-growth linear)

    (click (button "Save Stop 8"))
    (expect-work (turns = 1) (commands = 2) (nodes-changed = 2))
    (expect-visible (text "Stop 8 saved"))

    ; With the focus in place a press draws only what it presses.
    (click (button "Save Stop 8"))
    (expect-work (turns = 1) (commands = 0) (nodes-changed = 0) (frame-elements <= 12) (frame-views <= 4))))
