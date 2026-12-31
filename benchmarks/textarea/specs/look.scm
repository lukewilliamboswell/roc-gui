(test "a note is written, signed and saved"
  (setup (storage "bytes" "2000"))
  (steps
    (click (textbox "Note"))
    (press "primary+End")
    (type " The end.")
    (expect-visible (text "2009 bytes"))
    (screenshot "light")
    (appearance dark)
    (screenshot "dark")
    (click (button "Save"))
    (expect-visible (text "Saved"))
    (expect-disabled (button "Save") true)))
