(test "the pointer leaves a trail"
  (setup (storage "cells" "10000"))
  (steps
    (hover (group "Cell 5060"))
    (hover (group "Cell 5061"))
    (hover (group "Cell 5187"))
    (hover (group "Cell 5313"))
    (screenshot "light")
    (appearance dark)
    (screenshot "dark")))
