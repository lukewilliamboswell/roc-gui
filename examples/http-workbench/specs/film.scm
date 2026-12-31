; What `gui film` shows in the README.
(test "a request is written, waited for and answered"
  (setup (window 900 562))
  (steps
    (click (textbox "Path"))
    (type "plants?bed=north")
    (click (button "Send"))
    (expect-visible (text "Waiting for the answer…"))
    (stub-http "http://localhost:8080/plants?bed=north" :status 200 :headers (("Content-Type" "application/json") ("Cache-Control" "no-store") ("X-Request-Id" "b7c1")) :body "{\"bed\":\"north\",\"plants\":[{\"name\":\"Bean\",\"height_cm\":180},{\"name\":\"Basil\",\"height_cm\":40},{\"name\":\"Thyme\",\"height_cm\":20}],\"next\":null}")
    (await (textbox "Body of the answer"))
    (expect-visible (text "200 OK"))
    (drag (split "Request and answer") -160 0)
    (expect-visible (textbox "Body of the answer"))
    (click (tab "Headers (4)"))
    (expect-text (group "x-request-id") "x-request-idb7c1")
    (click (tab "Body"))
    (expect-visible (textbox "Body of the answer"))))
