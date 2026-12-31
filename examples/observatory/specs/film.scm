; What `gui film` shows in the README. It stays with counts, because times and
; the description of a run are those of the machine that made the recording.
(test "three recordings say how costs grow, and two are compared"
  (setup
    (window 800 500)
    (recording "small" "../../benchmarks/waits" "growth" :size 16)
    (recording "medium" "../../benchmarks/waits" "growth" :size 64)
    (recording "large" "../../benchmarks/waits" "growth" :size 256))
  (steps
    (copy-recording "small" "small.db")
    (copy-recording "medium" "medium.db")
    (copy-recording "large" "large.db")
    (click (tab "Growth"))
    (click (button "Open…"))
    (files "small.db" "medium.db" "large.db")
    (await (text "Counts at three sizes"))
    (await-jobs)
    (expect-visible (text "every step grows as its specification declares"))
    (scroll (list "Growth") 0 320)
    (expect-visible (list "Growth"))
    (click (tab "Compare"))
    (await-jobs)
    (expect-visible (text "Counts side by side"))))
