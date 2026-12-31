(test "a keyframe needs a layer"
  (steps
    ; Bare canvas under the middle of the stage.
    (click (canvas "Stage"))
    (expect-visible (text "No layer selected"))
    (click (button "Add keyframe"))
    (expect-visible (text "Select a layer before adding a keyframe"))
    (expect-absent (shape "Keyframe 0"))
    (click (button "Select Accent"))
    (click (button "Add keyframe"))
    (expect-visible (shape "Keyframe 0"))

    ; The selection leaves with its layer, and does not return with it.
    (click (button "Add rectangle"))
    (click (button "Undo"))
    (expect-visible (text "No layer selected"))
    (click (button "Redo"))
    (expect-visible (text "Layers (3)"))
    (expect-visible (text "No layer selected"))))
