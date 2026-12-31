(test "a person decides about leaving what is not saved"
  (steps
    (click (button "Unsaved"))
    (expect-visible (text "Started for nobody, light, not saved"))
    (close-window)
    (stay)
    (click (button "Quit"))
    (stay)
    (expect-visible (text "Started for nobody, light, not saved"))
    (close-window)
    (leave)
    (expect-ended)))
