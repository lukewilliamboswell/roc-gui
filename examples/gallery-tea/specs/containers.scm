(test "containers scroll, split and list their children"
  (setup
    (peers "../gallery-signals"))
  (steps
    (click (tab "Containers"))
    (screenshot "containers-light")
    (appearance dark)
    (screenshot "containers-dark")
    (appearance light)
    (expect-dump (window :gap 0 :open-height 640 :open-width 900 :title Gallery
                   (tabs :label Pages :padding-left 12 :padding-top 6 :value containers :on change
                     (tab :value controls "Controls")
                     (tab :value text "Text")
                     (tab :value containers "Containers")
                     (tab :value drawing "Drawing"))
                   (scroll :gap 16 :grow true :label Page :padding 20
                     (column :gap 16 :label Containers
                       (split :border-color #d9d9df/#48484a :border-width 1 :collapsible true :height 260 :label Panes :max 500 :min 120 :size 260 :step 16 :on resize
                         (list :count 1000 :gap 0 :label Rows :row-height 28 :start 0 :on window
                           (row :align center :height 44 :padding-left 12
                             (text "Row 1"))
                           (row :align center :height 28 :padding-left 12
                             (text "Row 2"))
                           (row :align center :height 28 :padding-left 12
                             (text "Row 3"))
                           (row :align center :height 44 :padding-left 12
                             (text "Row 4"))
                           (row :align center :height 28 :padding-left 12
                             (text "Row 5"))
                           (row :align center :height 28 :padding-left 12
                             (text "Row 6"))
                           (row :align center :height 44 :padding-left 12
                             (text "Row 7"))
                           (row :align center :height 28 :padding-left 12
                             (text "Row 8"))
                           (row :align center :height 28 :padding-left 12
                             (text "Row 9"))
                           (row :align center :height 44 :padding-left 12
                             (text "Row 10"))
                           (row :align center :height 28 :padding-left 12
                             (text "Row 11"))
                           (row :align center :height 28 :padding-left 12
                             (text "Row 12"))
                           (row :align center :height 44 :padding-left 12
                             (text "Row 13"))
                           (row :align center :height 28 :padding-left 12
                             (text "Row 14"))
                           (row :align center :height 28 :padding-left 12
                             (text "Row 15"))
                           (row :align center :height 44 :padding-left 12
                             (text "Row 16"))
                           (row :align center :height 28 :padding-left 12
                             (text "Row 17"))
                           (row :align center :height 28 :padding-left 12
                             (text "Row 18"))
                           (row :align center :height 44 :padding-left 12
                             (text "Row 19"))
                           (row :align center :height 28 :padding-left 12
                             (text "Row 20"))
                           (row :align center :height 28 :padding-left 12
                             (text "Row 21"))
                           (row :align center :height 44 :padding-left 12
                             (text "Row 22"))
                           (row :align center :height 28 :padding-left 12
                             (text "Row 23"))
                           (row :align center :height 28 :padding-left 12
                             (text "Row 24"))
                           (row :align center :height 44 :padding-left 12
                             (text "Row 25"))
                           (row :align center :height 28 :padding-left 12
                             (text "Row 26"))
                           (row :align center :height 28 :padding-left 12
                             (text "Row 27"))
                           (row :align center :height 44 :padding-left 12
                             (text "Row 28"))
                           (row :align center :height 28 :padding-left 12
                             (text "Row 29"))
                           (row :align center :height 28 :padding-left 12
                             (text "Row 30"))
                           (row :align center :height 44 :padding-left 12
                             (text "Row 31"))
                           (row :align center :height 28 :padding-left 12
                             (text "Row 32"))
                           (row :align center :height 28 :padding-left 12
                             (text "Row 33"))
                           (row :align center :height 44 :padding-left 12
                             (text "Row 34"))
                           (row :align center :height 28 :padding-left 12
                             (text "Row 35"))
                           (row :align center :height 28 :padding-left 12
                             (text "Row 36"))
                           (row :align center :height 44 :padding-left 12
                             (text "Row 37"))
                           (row :align center :height 28 :padding-left 12
                             (text "Row 38"))
                           (row :align center :height 28 :padding-left 12
                             (text "Row 39"))
                           (row :align center :height 44 :padding-left 12
                             (text "Row 40")))
                         (scroll :axis both :label Wide :padding 12
                           (text :font-face monospace :text-overflow nowrap "1: this pane scrolls both ways, because its lines are wide and there are many of them")
                           (text :font-face monospace :text-overflow nowrap "2: this pane scrolls both ways, because its lines are wide and there are many of them")
                           (text :font-face monospace :text-overflow nowrap "3: this pane scrolls both ways, because its lines are wide and there are many of them")
                           (text :font-face monospace :text-overflow nowrap "4: this pane scrolls both ways, because its lines are wide and there are many of them")
                           (text :font-face monospace :text-overflow nowrap "5: this pane scrolls both ways, because its lines are wide and there are many of them")
                           (text :font-face monospace :text-overflow nowrap "6: this pane scrolls both ways, because its lines are wide and there are many of them")
                           (text :font-face monospace :text-overflow nowrap "7: this pane scrolls both ways, because its lines are wide and there are many of them")
                           (text :font-face monospace :text-overflow nowrap "8: this pane scrolls both ways, because its lines are wide and there are many of them")
                           (text :font-face monospace :text-overflow nowrap "9: this pane scrolls both ways, because its lines are wide and there are many of them")
                           (text :font-face monospace :text-overflow nowrap "10: this pane scrolls both ways, because its lines are wide and there are many of them")
                           (text :font-face monospace :text-overflow nowrap "11: this pane scrolls both ways, because its lines are wide and there are many of them")
                           (text :font-face monospace :text-overflow nowrap "12: this pane scrolls both ways, because its lines are wide and there are many of them")
                           (text :font-face monospace :text-overflow nowrap "13: this pane scrolls both ways, because its lines are wide and there are many of them")
                           (text :font-face monospace :text-overflow nowrap "14: this pane scrolls both ways, because its lines are wide and there are many of them")
                           (text :font-face monospace :text-overflow nowrap "15: this pane scrolls both ways, because its lines are wide and there are many of them")
                           (text :font-face monospace :text-overflow nowrap "16: this pane scrolls both ways, because its lines are wide and there are many of them")
                           (text :font-face monospace :text-overflow nowrap "17: this pane scrolls both ways, because its lines are wide and there are many of them")
                           (text :font-face monospace :text-overflow nowrap "18: this pane scrolls both ways, because its lines are wide and there are many of them")
                           (text :font-face monospace :text-overflow nowrap "19: this pane scrolls both ways, because its lines are wide and there are many of them")
                           (text :font-face monospace :text-overflow nowrap "20: this pane scrolls both ways, because its lines are wide and there are many of them")
                           (text :font-face monospace :text-overflow nowrap "21: this pane scrolls both ways, because its lines are wide and there are many of them")
                           (text :font-face monospace :text-overflow nowrap "22: this pane scrolls both ways, because its lines are wide and there are many of them")
                           (text :font-face monospace :text-overflow nowrap "23: this pane scrolls both ways, because its lines are wide and there are many of them")
                           (text :font-face monospace :text-overflow nowrap "24: this pane scrolls both ways, because its lines are wide and there are many of them")))
                       (tabs :label Documents :value one :on change :on close
                         (tab :closable true :value one "First")
                         (tab :closable true :value two "Second")
                         (tab :value three "Pinned"))
                       (row :align center
                         (stack :align end :label Inbox
                           (column :bg #f3f3f7/#2c2c2e :border-color #d9d9df/#48484a :border-width 1 :height 56 :padding 12 :radius 8 :width 120
                             (text "Inbox"))
                           (text :bg #c62828 :fg #ffffff :font-size 11 :padding-left 6 :padding-right 6 :radius 9 "12"))
                         (divider)
                         (text "The spacer pushes")
                         (spacer)
                         (text "these apart"))
                       (row :align start :gap 16
                         (row :label Wrapped :width 320 :wrap true
                           (text :bg #f3f3f7/#2c2c2e :border-color #d9d9df/#48484a :border-width 1 :padding 6 :radius 8 "These")
                           (text :bg #f3f3f7/#2c2c2e :border-color #d9d9df/#48484a :border-width 1 :padding 6 :radius 8 "small")
                           (text :bg #f3f3f7/#2c2c2e :border-color #d9d9df/#48484a :border-width 1 :padding 6 :radius 8 "boxes")
                           (text :bg #f3f3f7/#2c2c2e :border-color #d9d9df/#48484a :border-width 1 :padding 6 :radius 8 "wrap")
                           (text :bg #f3f3f7/#2c2c2e :border-color #d9d9df/#48484a :border-width 1 :padding 6 :radius 8 "onto")
                           (text :bg #f3f3f7/#2c2c2e :border-color #d9d9df/#48484a :border-width 1 :padding 6 :radius 8 "a")
                           (text :bg #f3f3f7/#2c2c2e :border-color #d9d9df/#48484a :border-width 1 :padding 6 :radius 8 "further")
                           (text :bg #f3f3f7/#2c2c2e :border-color #d9d9df/#48484a :border-width 1 :padding 6 :radius 8 "line")
                           (text :bg #f3f3f7/#2c2c2e :border-color #d9d9df/#48484a :border-width 1 :padding 6 :radius 8 "when")
                           (text :bg #f3f3f7/#2c2c2e :border-color #d9d9df/#48484a :border-width 1 :padding 6 :radius 8 "one")
                           (text :bg #f3f3f7/#2c2c2e :border-color #d9d9df/#48484a :border-width 1 :padding 6 :radius 8 "is")
                           (text :bg #f3f3f7/#2c2c2e :border-color #d9d9df/#48484a :border-width 1 :padding 6 :radius 8 "full"))
                         (drop-zone :filters image :folders true :grow true :label "Drop zone" :on drop
                           (text "Drop pictures or folders here, or paste them.")))
                       (paste-files :filters image :folders true :on paste)))
                   (shortcut :keymap-down "pa-----2:F1" :on keydown)))

    ; The program makes only the rows that the list asks for.
    (expect-visible (text "Row 1"))
    (scroll (list "Rows") 0 9000)
    (expect-absent (text "Row 1"))
    (screenshot "list-middle")
    (scroll (list "Rows") 0 100000)
    (expect-visible (text "Row 1000"))
    (screenshot "list-end")

    ; The divider follows the pointer, and stops at the limits.
    (drag (split "Panes") 60 0)
    (expect-value (split "Panes") "320")
    (drag (split "Panes") 1000 0)
    (expect-value (split "Panes") "500")

    (drag (split "Panes") -200 0)
    (scroll (scroll "Wide") 300 0)
    (scroll (scroll "Wide") 0 200)
    (screenshot "scrolled")
    (click (tab "Second"))
    (expect-value (tabs "Documents") "two")

    ; Files come from another program, and the zone takes pictures and folders.
    (write-file "in/sun.svg" "<svg/>")
    (write-file "in/moon.PNG" "")
    (write-file "in/notes.txt" "Notes")
    (drop-files (group "Drop zone") "in/sun.svg" "in/notes.txt" "in")
    (await (text "Given: sun.svg, in/, and 1 refused"))
    (screenshot "dropped")
    (paste-files "in/moon.PNG")
    (await (text "Given: moon.PNG"))
    (paste-files "in/notes.txt")
    (await (text "Given: nothing, and 1 refused"))
    (appearance dark)
    (screenshot "drop-zone-dark")))
