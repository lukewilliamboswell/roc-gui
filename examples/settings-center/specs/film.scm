; What `gui film` shows in the README.
(test "settings take effect while they are set"
  (setup (window 800 500))
  (steps
    (click (select "Theme"))
    (click (option "Dark"))
    (expect-value (select "Theme") "dark")
    (drag (slider "Text size") 50 0)
    (expect-visible (slider "Text size"))
    (click (button "Reading"))
    (click (switch "Monospaced text"))
    (expect-value (switch "Monospaced text") "true")
    (click (textbox "Search settings"))
    (type "clock")
    (expect-visible (text "1 setting has “clock”"))
    (click (switch "24-hour clock"))
    (expect-visible (text "For example: 3 May 2028, 2:30 PM"))))
