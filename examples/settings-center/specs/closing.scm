(test "closing asks about a profile that is not saved, unless told not to"
  (steps
    (click (button "Profile"))
    (click (textbox "Name"))
    (type "Ada")
    (close-window)
    (stay)
    (expect-value (textbox "Name") "Ada")
    (click (button "Closing"))
    (click (switch "Ask about unsaved changes"))
    (close-window)
    (expect-ended)))
