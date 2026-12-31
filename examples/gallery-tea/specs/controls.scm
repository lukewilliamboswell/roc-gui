(test "every control works by pointer and by keyboard"
  (setup
    (peers "../gallery-signals"))
  (steps
    (screenshot "controls-light")
    (appearance dark)
    (screenshot "controls-dark")
    (appearance light)

    ; Buttons.
    (click (button "Press"))
    (expect-visible (text "The button was pressed."))
    (expect-disabled (button "Disabled") true)
    (expect-value (button "Bold") "true")
    (click (button "Bold"))
    (expect-value (button "Bold") "false")
    (click (button "Open the report"))
    (expect-visible (text "The report was opened."))

    (click (button "Learn more"))
    (expect-visible (text "The plain button was pressed."))

    ; Toggles.
    (click (checkbox "I agree"))
    (expect-value (checkbox "I agree") "true")
    (press "Space")
    (expect-value (checkbox "I agree") "false")
    (expect-disabled (checkbox "Always on") true)
    (press "Tab")
    (expect-focused (switch "Wireless"))
    (press "Space")
    (expect-value (switch "Wireless") "false")

    ; The slider moves by its step, and to its ends.
    (press "Tab")
    (expect-focused (slider "Volume"))
    (press "ArrowRight" :times 2)
    (expect-value (slider "Volume") "50")
    (press "Home")
    (expect-value (slider "Volume") "0")
    (press "End")
    (expect-value (slider "Volume") "100")
    (expect-visible (text "100"))
    (screenshot "slider-focused")

    ; A select opens, moves and chooses by keyboard, and by pointer.
    (press "Tab")
    (expect-focused (select "Fruit"))
    (press "Enter")
    (expect-expanded (select "Fruit") true)
    (press "ArrowDown")
    (screenshot "select-light")
    (press "Enter")
    (expect-expanded (select "Fruit") false)
    (expect-value (select "Fruit") "cherry")
    (click (select "Nothing chosen"))
    (click (option "Apple"))
    (expect-value (select "Fruit") "apple")

    ; A menu passes over what is disabled. Escape closes it.
    (click (menu "Actions"))
    (expect-disabled (menuitem "Archive") true)
    (press "ArrowDown")
    (screenshot "menu-light")
    (press "Escape")
    (expect-expanded (menu "Actions") false)
    (click (menu "Actions"))
    (click (menuitem "Rename"))
    (expect-visible (text "Rename was chosen."))

    ; A popover floats, and closes when a person presses elsewhere.
    (click (button "Details"))
    (expect-expanded (popover "Details") true)
    (click (checkbox "I agree here too"))
    (expect-value (checkbox "I agree") "true")
    (appearance dark)
    (screenshot "popover-dark")
    (appearance light)
    (press "Escape")
    (expect-expanded (popover "Details") false)

    ; A shortcut works whatever has the focus.
    (press "F1")
    (expect-visible (text "F1 was pressed."))
    (expect-dump (window :gap 0 :open-height 640 :open-width 900 :title Gallery
                   (tabs :label Pages :padding-left 12 :padding-top 6 :value controls :on change
                     (tab :value controls "Controls")
                     (tab :value text "Text")
                     (tab :value containers "Containers")
                     (tab :value drawing "Drawing"))
                   (scroll :gap 16 :grow true :label Page :padding 20
                     (column :align start :gap 18 :label Controls
                       (row :align center :label Buttons
                         (button :tooltip "A plain button" :on click "Press")
                         (button :enabled false :on click "Disabled")
                         (button :pressed false :on click "Bold")
                         (button :fg #0a66d6/#3d9bff :plain true :on click "Learn more")
                         (button :align start :gap 2 :label "Open the report" :on click
                           (column :gap 2
                             (text :font-weight 600 "Report")
                             (text :fg #6c6c72/#98989f :font-size 12 "4 pages"))))
                       (row :align center :gap 20 :label Toggles
                         (checkbox :checked true :on change "I agree")
                         (checkbox :checked true :enabled false :on change "Always on")
                         (switch :checked false :on change "Wireless"))
                       (row :align center :gap 12 :label Loudness
                         (text "Volume")
                         (slider :label Volume :max 100 :min 0 :step 5 :value 100 :width 240 :on change)
                         (text :font-face monospace "100"))
                       (row :align center :label Choices
                         (select :label Fruit :value apple :width 140 :on change
                           (option :value apple "Apple")
                           (option :value banana "Banana")
                           (option :value cherry "Cherry"))
                         (select :label "Nothing chosen" :placeholder "Choose…" :value "" :width 140 :on change
                           (option :value apple "Apple")
                           (option :value banana "Banana")
                           (option :value cherry "Cherry"))
                         (menu :caption Actions
                           (menu-item :on click "Rename")
                           (menu-item :enabled false :on click "Archive")
                           (divider)
                           (menu-item :on click "Remove…"))
                         (popover :label Details :on close
                           (button :on click "Details")
                           (text "A popover floats beside its anchor.")
                           (checkbox :checked true :on change "I agree here too"))
                         (popover :label Hint :show hover
                           (button :on click "Hint")
                           (text "This one shows on hover and on focus.")))
                       (text :fg #6c6c72/#98989f "F1 was pressed.")))
                   (shortcut :keymap-down "pa-----2:F1" :on keydown)))))
