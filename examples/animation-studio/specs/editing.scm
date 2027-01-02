(test "layers are added, selected, moved and brought back"
  (steps
    (click (button "Add rectangle"))
    (expect-visible (text "Layers (3)"))
    (expect-visible (shape "Layer 3"))
    (click (button "Select Accent"))
    (expect-visible (text "Selected Accent"))
    (expect-visible (text "380, 160"))

    ; A press that moves nothing is not an edit.
    (click (shape "Title card"))
    (expect-visible (text "Selected Title card"))
    (click (button "Undo"))
    (expect-visible (text "Layers (2)"))
    (expect-disabled (button "Undo") true)

    ; A drag is one edit, however many steps it has.
    (drag (shape "Title card") 100 80)
    (expect-visible (text "Moved"))
    (expect-visible (text "180, 150"))
    (expect-visible (text "Keyframes in document: 1"))
    (click (button "Undo"))
    (expect-visible (text "80, 70"))
    (expect-visible (text "Keyframes in document: 0"))
    (click (button "Redo"))
    (expect-visible (text "180, 150"))

    ; The keyboard does the same. A new edit leaves nothing to redo.
    (press "primary+z")
    (expect-visible (text "80, 70"))
    (click (button "Add ellipse"))
    (expect-disabled (button "Redo") true)))
