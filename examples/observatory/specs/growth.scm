; Three sizes of one specification say how its costs grow.
(test "three captures show growth"
  (setup
    (recording "small" "../../benchmarks/waits" "growth" :size 16)
    (recording "medium" "../../benchmarks/waits" "growth" :size 64)
    (recording "large" "../../benchmarks/waits" "growth" :size 256))
  (steps
    (copy-recording "small" "small.db")
    (copy-recording "medium" "medium.db")
    (copy-recording "large" "large.db")
    (press "primary+o")
    (files "small.db" "medium.db")
    (await (text "The verdict"))
    (press "alt+5")
    (await (text "Growth needs three captures of one specification that has (sizes …) and (expect-growth …), one of each size."))
    ; They come in any order.
    (press "primary+o")
    (files "large.db")
    (await (text "Counts at three sizes"))
    (expect-query (list "Growth") "growth" "small" "medium" "large" :part 100)
    (screenshot "light")))
