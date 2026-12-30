## The hosted functions behind `Tcp`. The four that wait are the worker
## runtime's (`host/zig/src/tcp.zig`). An answer holds little-endian numbers and
## starts with a status byte, which `Tcp.roc` decodes.
TcpHost := [].{

	## Connect, with TLS or without. After 0 comes the token of the new connection.
	connect! : List(U8) => List(U8)

	## The box of a connection that `connect!` answered.
	boxed! : U64 => Box(U64)

	## At most this many bytes, after 0.
	read! : U64, U64 => List(U8)

	## The next line, after 0 and without its `\n` or `\r\n`. After 78 come the
	## bytes of one that the peer did not end.
	line! : U64 => List(U8)

	## Send every byte.
	write! : U64, List(U8) => List(U8)

	close! : U64 => U8
}
