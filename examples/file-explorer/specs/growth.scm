(test "a folder of many files costs a screen of rows"
  (setup
    (sizes 200 800 3200))
  (steps
    (write-file "work/note-#.txt" "a line" :times size)
    (press "primary+o")
    (folder "work")
    (await (button "note-1.txt"))
    ; The folder is read and sorted once.
    (expect-growth linear)
    (click (button "Sort by name"))
    (expect-growth constant)
    (click (within (list "Files") (button 2)))
    (await (textbox "Start of the file"))
    (expect-growth constant)
    (press "ArrowDown")
    ; The last file has a textbox of that name too.
    (await-jobs)
    (expect-visible (textbox "Start of the file"))
    (expect-growth constant)
    (press "primary+f")
    (type "note-1.")
    (expect-visible (text "1 item"))
    ; Each name is compared.
    (expect-growth linear)))
