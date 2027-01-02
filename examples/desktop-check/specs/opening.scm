(test "a file that the person has opens in its program"
  (steps
    (click (button "Asset"))
    (await (text "Chose 1"))
    (click (button "Open the file"))
    (await (text "Not done: NotSaved"))
    (write-file "notes.txt" "a note")
    (click (button "Choose files"))
    (files "notes.txt")
    (await (text "Chose 1"))
    (click (button "Open the file"))
    (await (text "Opened the file"))
    (expect-opened "notes.txt")))
