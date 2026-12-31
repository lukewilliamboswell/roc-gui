(test "a folder of many pictures reads those in sight"
  (setup (sizes 400 1600 6400))
  (steps
    (copy-file "fixture/day.png" "p/picture-#.png" :times size)
    (press "primary+o")
    (folder "p")
    (await (within (button "picture-1.png") (image)))
    ; One job lists the folder, and one reads each row near the window.
    (expect-work (jobs = 17))
    (press "ArrowRight")
    (press "ArrowRight")
    ; The next one is found among all.
    (expect-growth linear)
    (press "Enter")
    (await (image "picture-10.png"))
    (expect-growth linear)
    (click (checkbox "Gray"))
    (expect-growth constant)
    (press "primary+f")
    (type "picture-77.")
    (expect-visible (text "1 picture"))
    ; Every name is read, sorted and compared, and one picture is shown.
    (click (button "Read again"))
    (await-jobs)
    (expect-visible (within (button "picture-77.png") (image)))
    (expect-growth linear)))
