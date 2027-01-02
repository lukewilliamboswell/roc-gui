(test "a run has many files, and files of the application"
  (steps
    (write-file "a/note #.txt" "the same" :times 3)
    (copy-file "assets/data/words.txt" "a/words.txt")
    (click (button "Choose a folder"))
    (folder "a")
    (await (text "Chose a"))
    (click (button "List"))
    (await (text "a has 4: note 1.txt, note 2.txt, note 3.txt, words.txt"))
    (click (button "Choose files"))
    (files "a/words.txt")
    (await (text "Chose 1 and refused 0"))
    (click (button "Read"))
    (await (text "words.txt: one\ntwo"))))
