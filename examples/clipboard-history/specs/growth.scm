(test "a long history shows a window of rows"
  (setup
    (sizes 100 400 1600)
    (storage "history" "-text number #\n" :times size))
  (steps
    (expect-visible (button "Copy text number 1"))
    (click (button "Copy text number 2"))
    (expect-growth constant)
    ; Each text is looked at to find the next one.
    (press "ArrowDown")
    (expect-growth linear)
    (click (textbox "Text to keep"))
    (type "n")
    (expect-growth constant)
    ; The whole history is one value on the disk.
    (press "primary+Enter")
    (expect-growth linear)
    (press "primary+f")
    (type "text number")
    (expect-growth linear)))
