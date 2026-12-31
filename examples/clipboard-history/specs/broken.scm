(test "a stored history that can't be read is said and not thrown away"
  (setup (storage "history" "this is no history"))
  (steps
    (expect-visible (text "What was kept can't be read. It stays as it is until you keep something new."))
    (expect-visible (text "Nothing is kept yet."))
    (click (textbox "Text to keep"))
    (type "new")
    (press "primary+Enter")
    (expect-visible (text "1 text kept"))))
