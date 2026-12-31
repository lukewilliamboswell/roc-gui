(test "jobs use databases and stored files"
  (steps
    (click (button "Database"))
    (await (text "2 birds; another file is Refused(Forbidden)"))
    (click (button "Store in a job"))
    (await (text "3 lines, then Missing"))
    (write-file "a.db" "This is no database, and it is long enough that nobody could take it for an empty one.")
    (click (button "Choose files"))
    (files "a.db")
    (await (text "Chose 1 and refused 0"))
    (click (button "Open as database"))
    (await (text "The file is no database: Sql({ code: 26, message: \"file is not a database\" })"))
    (expect-work (jobs-open = 0) (jobs-faulted = 0) (job-allocations-open = 0))))
