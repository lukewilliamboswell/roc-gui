(test "both frontends show the same table"
  (setup
    (peers "../rows-signals")
    (storage "rows" "4"))
  (steps
    (click (button "Count every tenth"))
    (click (button "Select Record 2"))
    (click (button "Swap ends"))
    (screenshot "light")
    (appearance dark)
    (screenshot "dark")
    (expect-dump (window :gap 12 :open-height 560 :open-width 720 :padding 16 :title Records
                   (row :label Actions
                     (button :on click "Fill")
                     (button :on click "Add")
                     (button :on click "Count every tenth")
                     (button :on click "Swap ends")
                     (button :on click "Clear"))
                   (row :justify between
                     (text "4 records")
                     (text :fg #6c6c72/#98989f "Record 2 selected"))
                   (list :border-color #d9d9df/#48484a :border-width 1 :gap 0 :grow true :label Records :radius 6 :row-height 36
                     (row :align center :border-bottom 1 :border-color #d9d9df/#48484a :height 36 :padding-left 12 :padding-right 16
                       (text :grow true :text-overflow ellipsis "Record 1")
                       (text :font-face monospace :text-align end :width 48 "1")
                       (button :font-size 12 :height 24 :label "Count Record 1" :padding-bottom 0 :padding-top 0 :on click "Count")
                       (button :font-size 12 :height 24 :label "Select Record 1" :padding-bottom 0 :padding-top 0 :on click "Select")
                       (button :font-size 12 :height 24 :label "Delete Record 1" :padding-bottom 0 :padding-top 0 :on click "Delete"))
                     (row :align center :border-bottom 1 :border-color #d9d9df/#48484a :height 36 :padding-left 12 :padding-right 16
                       (text :grow true :text-overflow ellipsis "Record 3")
                       (text :font-face monospace :text-align end :width 48 "0")
                       (button :font-size 12 :height 24 :label "Count Record 3" :padding-bottom 0 :padding-top 0 :on click "Count")
                       (button :font-size 12 :height 24 :label "Select Record 3" :padding-bottom 0 :padding-top 0 :on click "Select")
                       (button :font-size 12 :height 24 :label "Delete Record 3" :padding-bottom 0 :padding-top 0 :on click "Delete"))
                     (row :align center :bg #dcebff/#1f3a5c :border-bottom 1 :border-color #d9d9df/#48484a :height 36 :padding-left 12 :padding-right 16
                       (text :grow true :text-overflow ellipsis "Record 2")
                       (text :font-face monospace :text-align end :width 48 "0")
                       (button :font-size 12 :height 24 :label "Count Record 2" :padding-bottom 0 :padding-top 0 :on click "Count")
                       (button :font-size 12 :height 24 :label "Select Record 2" :padding-bottom 0 :padding-top 0 :on click "Select")
                       (button :font-size 12 :height 24 :label "Delete Record 2" :padding-bottom 0 :padding-top 0 :on click "Delete"))
                     (row :align center :border-bottom 1 :border-color #d9d9df/#48484a :height 36 :padding-left 12 :padding-right 16
                       (text :grow true :text-overflow ellipsis "Record 4")
                       (text :font-face monospace :text-align end :width 48 "0")
                       (button :font-size 12 :height 24 :label "Count Record 4" :padding-bottom 0 :padding-top 0 :on click "Count")
                       (button :font-size 12 :height 24 :label "Select Record 4" :padding-bottom 0 :padding-top 0 :on click "Select")
                       (button :font-size 12 :height 24 :label "Delete Record 4" :padding-bottom 0 :padding-top 0 :on click "Delete")))))))
