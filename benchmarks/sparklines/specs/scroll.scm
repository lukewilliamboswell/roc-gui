(test "a line that comes into sight says its width and changes nothing"
  (setup (sizes "rows" 100 1000 3000))
  (steps
    (scroll (list "Services") 0 300)
    (expect-work (turns <= 8) (commands = 0) (nodes-changed = 0) (frame-elements <= 80) (frame-views <= 20))
    (expect-growth constant)))
