(test "a folder that is gone is said in words, and the terminal goes on"
  (setup (live-effects cmd) (env "HOME" "/no/such/folder"))
  (steps
    (type "pwd")
    (press "Enter")
    (await (text "The folder is not there any more. This terminal is in / now."))
    (type "echo here")
    (press "Enter")
    (await (text "here"))))
