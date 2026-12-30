## The hosted functions of effects that wait. While one waits, its job holds
## no thread, so other jobs run. Only a worker task's job may wait.
##
## The worker runtime (`host/zig/src/jobs.zig`) defines these functions, and
## only the module that offers an effect imports them, so an app that never
## waits links nothing for it.
WaitHost := [].{

	## Wait at least this many milliseconds. Answers 0, or 254 at once when
	## the caller may not wait.
	sleep! : U64 => U8

	## Wait this many milliseconds before another look for what other work
	## frees, such as a lock. The second number is how often the caller has
	## looked for it since it first had to wait. This is the Mac's own time,
	## even in a spec, because only that work ends the wait. Answers as `sleep!`.
	look_again! : U64, U64 => U8

	## Wait until the stored-file operation that this job asked for last has
	## ended (`Hosted.store!` and the others). Answers 0.
	stored! : () => U8

	## Wait until the range that this job asked for last has been read
	## (`Hosted.read!`, `Hosted.digest!` and `Hosted.append_file!`). Answers 0, or
	## 1 when the file changed or could not be read. An append that fails ends the
	## job. A preparation may wait here.
	read! : () => U8
}
