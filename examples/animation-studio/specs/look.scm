(test "the studio in both appearances"
  (steps
    (click (button "Add rectangle"))
    (click (button "Add ellipse"))
    (drag (shape "Layer 4") 60 140)
    (click (button "Forward ten frames") :times 7)
    (drag (shape "Title card") 100 180)
    (screenshot "light")
    (appearance dark)
    (screenshot "dark")

    ; Many layers scroll in their panel and push nothing out of the window.
    (click (button "Add rectangle") :times 20)
    (expect-visible (text "Layers (24)"))
    (expect-visible (button "Play"))
    (expect-visible (group "Status bar"))
    (screenshot "many")))
