## The hosted function behind `Worker.report_progress!`. Only `Worker` calls it,
## so an app whose jobs never report links nothing for it.
ProgressHost := [].{

	## How much of a job is done, of a total when the last number is 1 and of
	## an unknown one when it is 0. It never waits. Answers 0; 144 in a job of a
	## stream; or 254 outside a worker task's job, as in a preparation.
	report! : U64, U64, U8 => U8
}
