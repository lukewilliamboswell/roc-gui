(test "a folder from another program opens by a drop and by a paste"
  (steps
    (write-file "work/a.txt" "a")
    (write-file "other/b.txt" "b")
    (drop-files (group "Folder to open") "work/a.txt")
    (await (text "Only a folder that can be read opens here."))
    (screenshot "refused")
    (drop-files (group "Folder to open") "work")
    (await (button "a.txt"))
    ; The field for the filter has the focus, and gets no text of it.
    (press "primary+f")
    (paste-files "other")
    (await (button "b.txt"))
    (expect-value (textbox "Filter") "")
    (expect-absent (button "a.txt"))))
