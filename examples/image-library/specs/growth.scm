(test "a folder of many pictures reads those in sight"
  (setup (sizes 100 400 1600))
  (steps
    (copy-file "fixture/day.png" "p/picture-#.png" :times size)
    (press "primary+o")
    (folder "p")
    (await (within (button "picture-1.png") (image)))
    ; The names are read and sorted, and a screen of pictures.
    (expect-growth linear)
    (press "ArrowRight")
    (press "ArrowRight")
    ; The next one is found among all.
    (expect-growth linear)
    (press "Enter")
    (await (image "picture-10.png"))
    (expect-growth linear)
    (click (checkbox "Gray"))
    (expect-growth constant)))
