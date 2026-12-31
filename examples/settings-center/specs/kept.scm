(test "settings of the last launch are there again"
  (setup
    (storage "theme" "dark")
    (storage "text-size" "16")
    (storage "clock" "off")
    (storage "name" "Ada")
    (storage "about" "Writes programs."))
  (steps
    (expect-value (select "Theme") "dark")
    (expect-value (slider "Text size") "16")
    (expect-visible (text "Ada"))
    (click (button "Dates and times"))
    (expect-value (switch "24-hour clock") "false")
    (click (button "Profile"))
    (expect-value (textbox "About you") "Writes programs.")))
