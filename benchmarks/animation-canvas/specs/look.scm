(test "a layer goes where it is dragged"
  (setup (storage "shapes" "1000"))
  (steps
    (drag (shape "Layer 950") 100 150)
    (expect-visible (text "1000 layers"))
    (screenshot "light")
    (appearance dark)
    (screenshot "dark")))
