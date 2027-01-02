; The picture is part of the first turn. Each later change of how it looks is
; a word, however large the picture is.
(test "a picture crosses to the host once"
  (setup (sizes "bytes" 10000 100000 1000000))
  (steps
    (expect-work (turns = 1) (frame-elements <= 8))
    (expect-growth linear)
    (click (checkbox "Gray"))
    (expect-work (turns = 1) (commands = 2) (command-bytes <= 80) (nodes-changed = 2) (frame-elements <= 8))
    (expect-growth constant)
    (click (checkbox "Whole drawing"))
    (expect-work (turns = 1) (commands = 2) (command-bytes <= 80) (nodes-changed = 2) (frame-elements <= 8))
    (expect-growth constant)))
