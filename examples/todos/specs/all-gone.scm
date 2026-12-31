(test "an empty list stays empty"
  (setup (storage "todos" ""))
  (steps
    (expect-visible (text "Nothing to do"))
    (expect-visible (text "All done. Commas separate several todos."))))
