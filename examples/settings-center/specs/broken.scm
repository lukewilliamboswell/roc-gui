(test "a saved setting that can't be read is named, and the rest is kept"
  (setup
    (storage "text-size" "enormous")
    (storage "wrap" "perhaps")
    (storage "day" "year"))
  (steps
    (expect-visible (text "What was saved can't be read, so this is as it was at first: Text size, Wrap long lines."))
    (expect-value (slider "Text size") "14")
    (screenshot "notice")
    (click (button "Dates and times"))
    (expect-value (select "Day format") "year")
    (click (button "Reset settings…"))
    (click (button "Reset"))
    (click (button "Appearance"))
    (expect-absent (text "What was saved can't be read, so this is as it was at first: Text size, Wrap long lines."))))
