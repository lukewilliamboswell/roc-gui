; The server answers last, so that no answer comes in the middle of a judged step.
(test "a request costs the same however many were sent before"
  (setup (sizes 40 160 640))
  (steps
    (press "Enter" :times size)
    (expect-growth linear)
    (press "Enter")
    (await-jobs)
    (expect-growth constant)
    (type "x")
    (expect-growth constant)
    (stub-http "http://localhost:8080/" :status 200 :body "fine")
    (await (text "200 OK"))
    (await (textbox "Body of the answer"))))
