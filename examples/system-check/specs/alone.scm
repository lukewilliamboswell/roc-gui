(test "a specification reaches nothing outside unless it says so"
  (steps
    (click (button "Connect"))
    (await (text "The check failed: Unavailable(NoFixture)"))
    (click (button "Run a program"))
    (await (text "The program did not run: Unavailable(NoFixture)"))))
