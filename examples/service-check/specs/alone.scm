(test "a specification reaches nothing outside unless it says so"
  (steps
    (click (button "Check the service"))
    (await (text "The check failed: Unavailable(NoFixture)"))
    (click (button "Ask the system"))
    (await (text "The program did not run: Unavailable(NoFixture)"))))
