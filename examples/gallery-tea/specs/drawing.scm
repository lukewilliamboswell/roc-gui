(test "a canvas is drawn on and dragged"
  (setup
    (peers "../gallery-signals"))
  (steps
    (click (tab "Drawing"))
    (screenshot "drawing-light")
    (appearance dark)
    (screenshot "drawing-dark")
    (appearance light)
    (drag (shape "Card") 100 40)
    (screenshot "dragged")
    (expect-dump (window :gap 0 :open-height 640 :open-width 900 :title Gallery
                   (tabs :label Pages :padding-left 12 :padding-top 6 :value drawing :on change
                     (tab :value controls "Controls")
                     (tab :value text "Text")
                     (tab :value containers "Containers")
                     (tab :value drawing "Drawing"))
                   (scroll :gap 16 :grow true :label Page :padding 20
                     (column :align start :gap 16 :label Drawing
                       (row :gap 16
                         (image :label "Hills under a sun" :source "PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHdpZHRoPSIxMjAiIGhlaWdodD0iODAiPgogIDxyZWN0IHdpZHRoPSIxMjAiIGhlaWdodD0iODAiIHJ4PSI4IiBmaWxsPSIjOGZjN2U4Ii8+CiAgPGNpcmNsZSBjeD0iOTIiIGN5PSIyMiIgcj0iMTAiIGZpbGw9IiNmN2QxNTQiLz4KICA8cGF0aCBkPSJNMCA4MCBMNDAgMjggTDcyIDY2IEw4OCA0OCBMMTIwIDgwIFoiIGZpbGw9IiMzZjdkNTgiLz4KPC9zdmc+Cg==")
                         (image :grayscale true :height 80 :label "The hills in gray" :source "PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHdpZHRoPSIxMjAiIGhlaWdodD0iODAiPgogIDxyZWN0IHdpZHRoPSIxMjAiIGhlaWdodD0iODAiIHJ4PSI4IiBmaWxsPSIjOGZjN2U4Ii8+CiAgPGNpcmNsZSBjeD0iOTIiIGN5PSIyMiIgcj0iMTAiIGZpbGw9IiNmN2QxNTQiLz4KICA8cGF0aCBkPSJNMCA4MCBMNDAgMjggTDcyIDY2IEw4OCA0OCBMMTIwIDgwIFoiIGZpbGw9IiMzZjdkNTgiLz4KPC9zdmc+Cg==")
                         (image :fit cover :height 80 :label "The hills, cropped" :source "PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHdpZHRoPSIxMjAiIGhlaWdodD0iODAiPgogIDxyZWN0IHdpZHRoPSIxMjAiIGhlaWdodD0iODAiIHJ4PSI4IiBmaWxsPSIjOGZjN2U4Ii8+CiAgPGNpcmNsZSBjeD0iOTIiIGN5PSIyMiIgcj0iMTAiIGZpbGw9IiNmN2QxNTQiLz4KICA8cGF0aCBkPSJNMCA4MCBMNDAgMjggTDcyIDY2IEw4OCA0OCBMMTIwIDgwIFoiIGZpbGw9IiMzZjdkNTgiLz4KPC9zdmc+Cg==" :width 80))
                       (canvas :bg #f3f3f7/#2c2c2e :border-color #d9d9df/#48484a :border-width 1 :height 160 :label Chart :padding 12 :radius 8 :width 340 :on hover :on pointer
                         (shape :draw "line 20 140 300 140" :key axis-x :stroke #3a3a3c/#e5e5ea)
                         (shape :draw "line 20 10 20 140" :key axis-y :stroke #3a3a3c/#e5e5ea)
                         (shape :draw "path M 20 140 C 80 20 140 160 200 60 Q 250 10 300 40" :key curve :label Curve :stroke #1e88e5 :stroke-width 3)
                         (shape :draw "path M 300 140 L 290 135 L 290 145 Z" :fill #3a3a3c/#e5e5ea :key arrow)
                         (shape :draw "ellipse 194 54 12 12" :fill #e53935 :key point :label Point)
                         (shape :draw "ellipse 220 90 70 36" :key oval :stroke #8e24aa :stroke-width 2)
                         (shape :draw "rect 160 60 64 36 6" :fill #ffb300 :key card :label Card)
                         (shape :draw "text 160 70 64 12 center" :fill #1c1c1e :key caption :text "Drag me"))
                       (text :fg #6c6c72/#98989f "The pointer is at 93, 39, on caption.")
                       (row :bg #f3f3f7/#2c2c2e :border-color #d9d9df/#48484a :border-width 1 :height 80 :label Pad :padding 12 :radius 8 :width 240 :on inside :on size
                         (text "The pointer is outside. 240 by 80."))))
                   (shortcut :keymap-down "pa-----2:F1" :on keydown)))))
