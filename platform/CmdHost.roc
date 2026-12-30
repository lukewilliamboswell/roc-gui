## The hosted functions behind `Cmd`. The ones that wait are the worker
## runtime's (`host/zig/src/cmd.zig`). An answer holds little-endian numbers and
## starts with a status byte, which `Cmd.roc` decodes.
CmdHost := [].{

	## Run a program to its end. After 0 come how it ended, the length of its
	## output as a `U64`, the output and the errors.
	output! : List(U8) => List(U8)

	## Start a program. After 0 comes its token.
	spawn! : List(U8) => List(U8)

	## The box of a program that `spawn!` started.
	boxed! : U64 => Box(U64)

	## What is there of the output, 0, or of the errors, 1, after 0. It is at most
	## 64 KiB, and 48 is the end.
	read! : U64, U8 => List(U8)

	## The next line of the output, after 0 and without its `\n` or `\r\n`.
	line! : U64 => List(U8)

	## Give the program every byte.
	write! : U64, List(U8) => List(U8)

	## How the program ended, after 0.
	wait! : U64 => List(U8)

	close_input! : U64 => U8

	kill! : U64 => U8
}
