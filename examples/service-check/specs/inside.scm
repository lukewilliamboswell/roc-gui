(test "a job gives a folder and a file back to the page"
  (steps
    (write-file "a/inside/deep.txt" "down here")
    (click (button "Choose a folder"))
    (folder "a")
    (await (text "Chose a"))
    (click (button "Step inside"))
    (await (text "Have inside and deep.txt"))
    (click (button "List"))
    (await (text "inside has 1: deep.txt"))
    (click (button "Step inside"))
    (await (text "Nothing inside: Failed(\"NotFound\")"))))
