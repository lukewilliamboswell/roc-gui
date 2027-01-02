(test "jobs use databases, and find out when a file is none"
  (steps
    (click (button "Database"))
    (await (text "2 birds; another file is Refused(Forbidden)"))
    (write-file "a.db" "This is no database, and it is long enough that nobody could take it for an empty one.")
    (click (button "Choose files"))
    (files "a.db")
    (await (text "Chose 1"))
    (click (button "Open as database"))
    (await (text "The file is no database: Sql({ code: 26, message: \"file is not a database\" })"))
    (expect-work (jobs-open = 0) (jobs-faulted = 0) (job-allocations-open = 0))))
