(test "a shell that can't start is said in words"
  (steps
    (type "echo hello")
    (press "Enter")
    (await (text "The shell did not start. Try it again."))
    (expect-visible (button "Run in Terminal 1"))))
