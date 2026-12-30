## The platform's private hosted functions. `GrantHost` calls the grant
## registration functions during startup. `Effects` supplies the worker
## runtime with lambdas for synchronous effects on handles. A worker's
## `File` and `Builder` methods call them through the files and builders
## that carry the effects.
##
## The platform root binds these functions to the host. A worker
## may call the file effects while running a task or a preparation. The `append!`, `append_file!` and
## `finish!` statuses are 0 done, 1 over the job's output bound (`append!`
## only), 2 not an open builder, and 3 a builder the call that opened it
## has left behind.
##
## A token names a handle in the instance's own heap, and is read from its
## `Box(U64)`. Roc can drop the box as it reads the token, so no other hosted
## call may run between that read and the call that uses the token, not even in
## a later argument of the call. A file's handle stays open until the job's
## call returns, whatever runs in between.
Hosted := [].{

	## Ask for the `len` bytes at `start` of the file behind `token`.
	## `WaitHost.read!` then waits until they are here, and `read_bytes!` gives
	## them. Answers 0, or 1 when the job does not hold that range.
	read! : U64, U64, U64 => U8

	## What `read!` asked for: exactly as many bytes, or an empty list when the
	## host can no longer read the file. The list is fresh and owned by Roc.
	read_bytes! : () => List(U8)

	## Ask for the SHA-256 digest of the range `start`, `len` of the file behind
	## `token`. Answers as `read!`, and `read_bytes!` then gives the 32 bytes. With 1 or
	## 2 for the last number, the job reports how far it is with each piece: the bytes
	## read, after as many as the fourth number says, of an unknown total or of the fifth
	## number. It then answers 144 where a job can't report.
	digest! : U64, U64, U64, U64, U64, U8 => U8

	## The size in bytes of the file behind `token` (a file the job was
	## sent, or one a builder finished).
	size! : U64 => U64

	## The media type (UTF-8) of the file behind `token`, or an empty list
	## when it is unknown.
	mime! : U64 => List(U8)

	## A fresh handle in the instance's heap, with no object behind it yet:
	## `open!` makes it a builder and `stored!` a file. More live handles than
	## the heap holds is a `resource_limit` fault of the job's instance.
	mint! : () => Box(U64)

	## Make the handle `token` an empty builder of a file named `name`
	## (UTF-8) of media type `mime`. Answers 0.
	open! : U64, List(U8), List(U8) => U8

	## Append a copy of `bytes` to the builder `token`. Answers 0 when it
	## did, 1 when the job's output would exceed its bound (nothing was
	## appended), 2 when `token` is not an open builder, 3 when the call that
	## opened it has returned.
	append! : U64, List(U8) => U8

	## Ask to append the range `start`, `len` of the file behind `file` to the
	## builder `token`. Answers as `append!`, never 1. After 0, `WaitHost.read!`
	## waits until the bytes are there. A failure ends the job.
	append_file! : U64, U64, U64, U64 => U8

	## Make the builder `token` the immutable file it wrote. The handle stays
	## the same. Answers 0, 2 when `token` is not an open builder, or 3 when
	## the call that opened it has returned. A finished builder takes
	## nothing more.
	finish! : U64 => U8

	## Ask to store the range `start`, `len` of the file behind `token` under
	## a key (UTF-8). Answers 0 at once. `WaitHost.stored!` then waits until the
	## operation has ended, and `answer_stored!` says how. Only a task's job may
	## ask, because a preparation can't wait. The other two work alike.
	store! : U64, U64, U64, List(U8) => U8

	## Ask for the file stored under a key.
	stored! : List(U8) => U8

	## Ask to remove the file stored under a key.
	remove_stored! : List(U8) => U8

	## Ask for a file of the app's `assets/`, named by its path there (UTF-8).
	## `answer_stored!` gives 0, 3 or 7. A name that leads to no asset ends the app.
	asset! : List(U8) => U8

	## How the operation that this job asked for last ended: 0 done, 1
	## unreadable, 3 unavailable, 5 the disk is full, 6 nothing is stored, 7 no
	## descriptor is free, or 8 the key is too long. A file goes behind the
	## fresh handle `token` (from `mint!`). The others give 0 for it.
	answer_stored! : U64 => U8

	## Register each optional service during the main-thread startup pass.
	## The status is 0 when registered or 254 outside the main-thread context.
	register_sqlite! : () => U8
	register_tcp! : () => U8
	register_cmd! : () => U8
	register_http! : () => U8
	register_workers! : () => U8
}
