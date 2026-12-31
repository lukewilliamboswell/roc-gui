(test "the bars fill their column"
  (setup (storage "rows" "20"))
  (steps
    (screenshot "light")
    (appearance dark)
    (screenshot "dark")))
