; A file that is not a capture gives a sentence.
(test "a file that is no capture is refused"
  (setup
    (recording "report" "../../benchmarks/waits" "report"))
  (steps
    (write-file "notes.db" "These are only notes, and they are long enough for a first page.")
    (press "primary+o")
    (files "notes.db")
    (await (text "The file is not a capture"))
    (press "alt+2")
    (await-jobs)
    (expect-visible (text "The file is not a capture"))
    (press "primary+o")
    (cancel-files)
    (expect-visible (text "The file is not a capture"))

    ; Another one still opens.
    (copy-recording "report" "report.db")
    (press "primary+o")
    (files "report.db")
    (await (within (list "Moments") (button 1)))
    (expect-absent (text "The file is not a capture"))))
