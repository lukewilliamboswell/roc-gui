; This is the text that the application keeps, which an `expect` in `Todos.roc`
; holds it to.
(test "the todos of the last time are there"
  (setup (storage "todos" "x Milk\n- Bread\n- Eggs"))
  (steps
    (expect-visible (text "2 of 3 open"))
    (expect-value (checkbox "Milk") "true")
    (expect-value (checkbox "Bread") "false")
    ; A new todo is another one than those from the last time.
    (type "Tea")
    (press "Enter")
    (click (button "Remove Tea"))
    (expect-visible (checkbox "Milk"))
    (expect-visible (text "2 of 3 open"))))
