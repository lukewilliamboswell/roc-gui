(test "the arrows and Enter are enough to copy"
  (setup (storage "history" "-one\n-two\n+three"))
  (steps
    (press "ArrowDown")
    (expect-focused (button "Copy three"))
    (press "ArrowDown")
    (press "ArrowDown")
    (press "ArrowDown")
    (expect-focused (button "Copy two"))
    (press "ArrowUp")
    (expect-focused (button "Copy one"))
    (press "Enter")
    (await (text "Copied. Paste it in any program."))
    (expect-clipboard "one")))
