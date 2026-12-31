; Each step of the drag is a turn that sends one shape. The canvas is one
; picture, so the host draws all of it again, with an element for each layer
; that has a name.
(test "a drag sends the layer that moves"
  (setup (sizes "shapes" 100 1000 10000))
  (steps
    (expect-growth linear)
    (drag (shape "Layer 50") 30 20)
    (expect-work (turns <= 8) (commands <= 8) (command-bytes <= 300) (nodes-changed <= 8) (frame-views <= 2))
    (expect-growth linear)
    (drag (shape "Layer 50") -30 20)
    (expect-work (turns <= 8) (commands <= 8) (command-bytes <= 300) (nodes-changed <= 8) (frame-views <= 2))
    (expect-growth linear)))
