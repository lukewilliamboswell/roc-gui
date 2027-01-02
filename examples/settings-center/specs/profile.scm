(test "a profile is saved when it is asked for, and not before"
  (setup
    (storage "name" "Ada"))
  (steps
    (click (button "Profile"))
    (expect-disabled (button "Save") true)
    (expect-disabled (button "Revert") true)
    (click (textbox "About you"))
    (type "Writes programs.")
    (expect-visible (text "Not saved yet"))
    (screenshot "profile")
    (click (button "Revert"))
    (expect-value (textbox "About you") "")

    ; A profile needs a name.
    (click (textbox "About you"))
    (type "x")
    (click (textbox "Name"))
    (press "primary+a")
    (press "Delete")
    (expect-visible (text "A profile needs a name."))
    (expect-disabled (button "Save") true)
    (press "primary+s")
    (expect-visible (text "Not saved yet"))
    (type "Grace")
    (press "Enter")
    (expect-absent (text "Not saved yet"))
    (expect-visible (text "Grace"))))
