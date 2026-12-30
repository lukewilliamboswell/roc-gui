## The hosted function behind a streaming task's updates. Only
## `WorkerRuntime.stream!` calls it, so an app without a streaming task links
## nothing for it. The worker runtime (`host/zig/src/stream.zig`) defines it.
StreamHost := [].{

	## Give the page one update, the bytes of a `Wire` payload. While the page has
	## too much to read, the job waits here without a thread. Answers 0; 144 in a
	## job that is no stream; 145 for an update over the limit; or 254 when the
	## caller may not wait.
	emit! : List(U8) => U8
}
