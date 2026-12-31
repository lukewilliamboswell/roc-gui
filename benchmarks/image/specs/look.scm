(test "a drawing fits its room or fills it"
  (setup (storage "bytes" "20000"))
  (steps
    (expect-visible (image "Contour map"))
    (screenshot "whole")
    (click (checkbox "Whole drawing"))
    (click (checkbox "Gray"))
    (appearance dark)
    (screenshot "gray-dark")))
