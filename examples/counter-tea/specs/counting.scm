(test "the counter counts with its buttons and keys"
  (setup
    (peers "../counter-signals"))
  (steps
    (expect-visible (text "0"))
    (expect-disabled (button "Reset") true)

    ; Each click changes the number and what its neighbours allow.
    (click (button "Increase") :times 3)
    (expect-visible (text "3"))
    (expect-disabled (button "Reset") false)
    (click (button "Decrease"))
    (expect-visible (text "2"))

    ; The keys do the same, whatever has the focus.
    (press "ArrowUp" :times 2)
    (expect-visible (text "4"))
    (press "ArrowDown")
    (expect-visible (text "3"))

    (click (button "Reset"))
    (expect-visible (text "0"))
    (expect-disabled (button "Reset") true)
    ; Both frontends make this tree.
    (expect-dump (window :bg #f2efe6 :fg #1f1c17 :gap 20 :open-height 260 :open-width 420 :padding 32 :title Counter
                   (text :fg #8c8474 :font-size 15 "Counter")
                   (text :font-size 64 :font-weight 600 "0")
                   (row :gap 12 :label Controls
                     (button :label Decrease :on click "−")
                     (button :enabled false :on click "Reset")
                     (button :label Increase :on click "+"))
                   (shortcut :keymap-down "pa-----7:ArrowUp" :on keydown)
                   (shortcut :keymap-down "pa-----9:ArrowDown" :on keydown)))))
