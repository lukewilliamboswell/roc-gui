(test "a request costs the same however many were sent before"
  (setup (sizes 40 160 640))
  (steps
    (stub-http "http://localhost:8080/" :status 200 :body "fine")
    (press "Enter" :times size)
    (expect-growth linear)
    (await (text "200 OK"))
    (await (textbox "Body of the answer"))
    (press "Enter")
    (await-jobs)
    (expect-growth constant)
    (type "x")
    (expect-growth constant)))
