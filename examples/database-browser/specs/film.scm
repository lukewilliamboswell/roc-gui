; What `gui film` shows in the README.
(test "a table is chosen, and a statement asks it a question"
  (setup (window 800 500))
  (steps
    (copy-file "fixture/garden.db" "garden.db")
    (click (button "Choose a database…"))
    (files "garden.db")
    (await (button "plant"))
    (click (button "plant"))
    (await (text "12 rows"))
    (click (button "Row 1"))
    (expect-visible (scroll "Record"))
    (click (textbox "SQL"))
    (press "primary+a")
    (type "SELECT name, height_cm FROM plant\nWHERE height_cm > 50 ORDER BY name")
    (click (button "Run"))
    (await (text "6 rows"))
    (expect-visible (text "Tomato"))))
