import engine.EngineHost
import Clock
import HostName
import ServiceWire
import TcpHost

## Talk to a server over TCP from a worker job, in a protocol that
## `Engine.http` doesn't speak. List `Grants.tcp` and `Grants.workers`.
##
## A job that waits for the server holds no worker, so other jobs run meanwhile.
## `connect_tls!` encrypts what it sends and checks who the server is. `connect!`
## does neither.
Tcp := [].{

	ConnectProps := {
		## A DNS name, `localhost` or an IP address.
		host : Str,
		port : U16,

		## Covers the name lookup and every address tried. On macOS the
		## person is asked when the app first reaches an address on the local
		## network, and can take longer than this.
		connect_timeout : [Ms(Clock.Milliseconds)] ?? Ms(5_000),

		## The longest that a read waits, and that a write waits for the server to
		## take more. A long write that moves on does not time out, and nor does a
		## long line that keeps coming.
		io_timeout : [Ms(Clock.Milliseconds), Unlimited] ?? Ms(30_000),

		## Only for `connect_tls!`: who may vouch for the server. `SystemAnd(pem)`
		## adds the certificates of a company's own authority, for example, to the
		## system's: at most 64 of them in 1 MiB of PEM text.
		roots : [System, SystemAnd(List(U8))] ?? System,
	}

	## What the system reported for a failure that has no tag of its own. `NoFixture`:
	## a spec makes no connections unless it has `(live-effects tcp)`.
	Cause : [Posix(I32), Dns(I32), Tls(I32), NoFixture]

	ConnectError : [
		## `Grants.tcp` does not list this host and port.
		NotGranted,

		## The host is neither a name nor an address, or the port is 0.
		InvalidEndpoint,
		NameNotFound,
		Refused,
		Unreachable,

		## The person did not let the app use the local network, or has not yet.
		LocalNetworkDenied,
		TimedOut,

		## The job, or the app, has as many open as it may.
		TooManyConnections({ limit : U64 }),
		Unavailable(Cause),
		WrongContext,
	]

	## Why TLS did not start. Nothing that the app writes was sent.
	TlsError : [
		## Nobody whom the system or `roots` trusts vouches for the server, or it left
		## out a certificate in between.
		UnknownIssuer,

		## The certificate is out of date, or not valid yet.
		Expired,

		## The certificate is for another host.
		NameMismatch,

		## `roots` is not PEM text of certificates alone, or has too many.
		InvalidRoots,

		## Another failure, with the number of the TLS alert, or 0 without one. The server may not speak TLS.
		HandshakeFailed(I32),
	]

	ConnectTlsError : [
		Tls(TlsError),
		NotGranted,
		InvalidEndpoint,
		NameNotFound,
		Refused,
		Unreachable,
		LocalNetworkDenied,
		TimedOut,
		TooManyConnections({ limit : U64 }),
		Unavailable(Cause),
		WrongContext,
	]

	## `Closed`: the server ended and every byte was read, or the connection was
	## closed here. It doesn't say that an answer is whole. A protocol has to say
	## where one ends, by its length or by a mark.
	IoError : [Closed, Reset, TimedOut, TooLarge({ limit : U64 }), Unavailable(Cause), WrongContext]

	## Why there is no next line. `TooLarge`: more than 1 MiB came without a `\n`.
	## `Unended`: the server ended in the middle of a line, and this is what came of
	## it. It can be a last line, or one that was cut off.
	LineError : [Unended(List(U8)), BadUtf8, Closed, Reset, TimedOut, TooLarge({ limit : U64 }), Unavailable(Cause), WrongContext]

	## Open a connection. The host checks the grant before it looks up the name.
	connect! : ConnectProps => Try(Connection, ConnectError)
	connect! = |props| {
		token = opened(TcpHost.connect!(connect_request(props, Plain)))?
		Ok(adopt!(token))
	}

	## Open a connection with TLS 1.2 or later. It checks that the certificate is
	## for `host`, in date and vouched for, and there is no way to turn that off.
	## `connect_timeout` covers the handshake too.
	##
	## The connection is read and written like a plain one. `Closed` says that the
	## server ended, also here, and nothing here tells whether somebody on the way cut
	## the end off. So a protocol has to say where an answer ends, by its length or
	## by a mark.
	connect_tls! : ConnectProps => Try(Connection, ConnectTlsError)
	connect_tls! = |props| {
		token = opened_tls(TcpHost.connect!(connect_request(props, Encrypted)))?
		Ok(adopt!(token))
	}

	## An open connection, for the job that opened it. It closes at `close!`, when
	## its last copy is dropped, and when the job ends.
	Connection :: { handle : EngineHost.HostHandle }.{

		## The next bytes, at most `max` of them and at most 1 MiB. Waits until
		## there are some, so the answer is empty only when `max` is 0. After
		## `TimedOut` you can read again, and no byte is lost.
		read! : Connection, U64 => Try(List(U8), IoError)
		read! = |connection, max| io_bytes(TcpHost.read!(connection.handle.token(), max))

		## Send every byte. `Ok` says that the system has them, not that the server has
		## read them. A write that fails or times out closes the connection, because
		## nobody knows how much of it was sent.
		write! : Connection, List(U8) => Try({}, IoError)
		write! = |connection, bytes| io_bytes(TcpHost.write!(connection.handle.token(), bytes)).map_ok(|_| {})

		## Everything that the server sends, in chunks of at most 64 KiB, until it
		## ends. A failure is the last item.
		chunks : Connection -> Stream(Try(List(U8), IoError))
		chunks = |connection| Stream.custom(
			Reading,
			Err(Unknown),
			|state| match state {
				Ended => Err(NoMore)
				Reading =>
					match connection.read!(65_536) {
						Ok(bytes) => Ok((Ok(bytes), Reading))
						Err(Closed) => Err(NoMore)
						Err(problem) => Ok((Err(problem), Ended))
					}
			},
		)

		## Everything that the server sends, a line at a time, without the `\n` or
		## `\r\n` that ends it. The stream ends when the server ends after a whole
		## line. A failure is the last item, and `Unended(bytes)` is one. A line has
		## at most 1 MiB before its `\n`.
		##
		## The host keeps what no line has given yet, so you can stop in the middle,
		## write, and go on with `lines` or `read!`. After `BadUtf8` that is with the
		## line behind the bad one, and after `TimedOut` no byte is lost.
		lines : Connection -> Stream(Try(Str, LineError))
		lines = |connection| Stream.custom(
			Reading,
			Err(Unknown),
			|state| match state {
				Ended => Err(NoMore)
				Reading =>
					match line_text(TcpHost.line!(connection.handle.token())) {
						Ok(line) => Ok((Ok(line), Reading))
						Err(Closed) => Err(NoMore)
						Err(problem) => Ok((Err(problem), Ended))
					}
			},
		)

		## Close now. What `write!` sent still reaches the server. One that is
		## closed already stays closed.
		close! : Connection => Try({}, [WrongContext])
		close! = |connection| match TcpHost.close!(connection.handle.token()) {
			0 | 48 => Ok({})
			254 => Err(WrongContext)
			_ => crash "contract: malformed TCP close answer"
		}

		## Equal connections are the same open connection.
		is_eq : Connection, Connection -> Bool
		is_eq = |a, b| a.handle.is_eq(b.handle)

		to_inspect : Connection -> Str
		to_inspect = |_| "Connection"
	}

	## Private to the platform's tests: every answer has one tag.
	decode_opened : List(U8) -> Try(U64, ConnectError)
	decode_opened = |answer| opened(answer)

	decode_opened_tls : List(U8) -> Try(U64, ConnectTlsError)
	decode_opened_tls = |answer| opened_tls(answer)

	decode_io : List(U8) -> Try(List(U8), IoError)
	decode_io = |answer| io_bytes(answer)

	decode_line : List(U8) -> Try(Str, LineError)
	decode_line = |answer| line_text(answer)
}

adopt! : U64 => Tcp.Connection
adopt! = |token| Tcp.Connection.({ handle: EngineHost.handle_from_box(TcpHost.boxed!(token)) })

## `port:u16 connect_ms:u32 has_io_timeout:u8 io_ms:u32 host:str security:u8`, and
## after a security of 2 `length:u32 pem`. A host that is none is empty, so that a
## job of another context hears of that first.
connect_request : Tcp.ConnectProps, [Plain, Encrypted] -> List(U8)
connect_request = |{ host, port, connect_timeout, io_timeout, roots }, security| {
	Ms(connect_ms) = connect_timeout
	(has_io_timeout, io_ms) = match io_timeout {
		Ms(ms) => (1, ms.to_u32())
		Unlimited => (0, 0)
	}
	[port.to_u8_wrap(), port.shr_zf_wrap(8).to_u8_wrap()]
		|> ServiceWire.put_u32(connect_ms.to_u32())
		|> List.append(has_io_timeout)
		|> ServiceWire.put_u32(io_ms)
		|> ServiceWire.put_str(HostName.any(host) ?? "")
		|> List.concat(
			match (security, roots) {
				(Plain, _) => [0]
				(Encrypted, System) => [1]
				(Encrypted, SystemAnd(pem)) => ServiceWire.put_u32([2], pem.len().to_u32_wrap()).concat(pem)
			},
		)
}

opened : List(U8) -> Try(U64, Tcp.ConnectError)
opened = |answer| match answer {
	[0, .. as token] if token.len() == 8 => Ok(limit(answer))
	[64] => Err(NameNotFound)
	[65] => Err(Refused)
	[66] => Err(Unreachable)
	[67] => Err(TimedOut)
	[68, ..] => Err(TooManyConnections({ limit: limit(answer) }))
	[69, ..] => Err(Unavailable(cause(answer)))
	[70] => Err(InvalidEndpoint)
	[71] => Err(LocalNetworkDenied)
	[253] => Err(NotGranted)
	[254] => Err(WrongContext)
	_ => crash "contract: malformed TCP connect answer"
}

opened_tls : List(U8) -> Try(U64, Tcp.ConnectTlsError)
opened_tls = |answer| match answer {
	[79, kind, ..] => Err(Tls(distrust(kind, answer)))
	_ =>
		match opened(answer) {
			Ok(token) => Ok(token)
			Err(NotGranted) => Err(NotGranted)
			Err(InvalidEndpoint) => Err(InvalidEndpoint)
			Err(NameNotFound) => Err(NameNotFound)
			Err(Refused) => Err(Refused)
			Err(Unreachable) => Err(Unreachable)
			Err(LocalNetworkDenied) => Err(LocalNetworkDenied)
			Err(TimedOut) => Err(TimedOut)
			Err(TooManyConnections(most)) => Err(TooManyConnections(most))
			Err(Unavailable(code)) => Err(Unavailable(code))
			Err(WrongContext) => Err(WrongContext)
		}
}

distrust : U8, List(U8) -> Tcp.TlsError
distrust = |kind, answer| match kind {
	1 => UnknownIssuer
	2 => Expired
	3 => NameMismatch
	4 => InvalidRoots
	5 => HandshakeFailed((ServiceWire.get_u32(answer, 2) ?? crash "contract: a TCP answer lacks its code").to_i32_wrap())
	_ => crash "contract: a TCP answer names an unknown TLS failure"
}

io_bytes : List(U8) -> Try(List(U8), Tcp.IoError)
io_bytes = |answer| match answer {
	[0, .. as bytes] => Ok(bytes)
	[48] | [72] => Err(Closed)
	[74] => Err(Reset)
	[75] => Err(TimedOut)
	[76, ..] => Err(TooLarge({ limit: limit(answer) }))
	[77, ..] => Err(Unavailable(cause(answer)))
	[254] => Err(WrongContext)
	_ => crash "contract: malformed TCP answer"
}

line_text : List(U8) -> Try(Str, Tcp.LineError)
line_text = |answer| match answer {
	[78, .. as bytes] => Err(Unended(bytes))
	_ =>
		match io_bytes(answer) {
			Ok(bytes) => Str.from_utf8(bytes).map_err(|_| BadUtf8)
			Err(Closed) => Err(Closed)
			Err(Reset) => Err(Reset)
			Err(TimedOut) => Err(TimedOut)
			Err(TooLarge(most)) => Err(TooLarge(most))
			Err(Unavailable(code)) => Err(Unavailable(code))
			Err(WrongContext) => Err(WrongContext)
		}
}

limit : List(U8) -> U64
limit = |answer| ServiceWire.get_u64(answer, 1) ?? crash "contract: a TCP answer lacks its number"

cause : List(U8) -> Tcp.Cause
cause = |answer| {
	code = (ServiceWire.get_u32(answer, 2) ?? crash "contract: a TCP answer lacks its code").to_i32_wrap()
	match answer.get(1) {
		Ok(0) => NoFixture
		Ok(1) => Posix(code)
		Ok(2) => Dns(code)
		Ok(3) => Tls(code)
		_ => crash "contract: a TCP answer names an unknown source"
	}
}

expect {
	props = Tcp.ConnectProps.({ host: "AB.", port: 0x0102, connect_timeout: Ms(3), io_timeout: Unlimited })
	plain = [2, 1, 3, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 'a', 'b']
	connect_request(props, Plain) == plain.append(0)
		and connect_request(props, Encrypted) == plain.append(1)
		and connect_request({ ..props, roots: SystemAnd(['p']) }, Encrypted) == plain.concat([2, 1, 0, 0, 0, 'p'])
}

expect opened([0, 1, 0, 0, 0, 0, 0, 0, 0]) == Ok(1)
expect opened([68, 0, 1, 0, 0, 0, 0, 0, 0]) == Err(TooManyConnections({ limit: 256 }))
expect opened([69, 1, 13, 0, 0, 0]) == Err(Unavailable(Posix(13)))
expect opened([69, 2, 0xf0, 0xff, 0xff, 0xff]) == Err(Unavailable(Dns(-16)))
expect opened([69, 0, 0, 0, 0, 0]) == Err(Unavailable(NoFixture))
expect opened([69, 3, 0xf0, 0xff, 0xff, 0xff]) == Err(Unavailable(Tls(-16)))
expect opened_tls([0, 1, 0, 0, 0, 0, 0, 0, 0]) == Ok(1)
expect opened_tls([65]) == Err(Refused)
expect opened_tls([79, 1, 0, 0, 0, 0]) == Err(Tls(UnknownIssuer))
expect opened_tls([79, 5, 0xf0, 0xff, 0xff, 0xff]) == Err(Tls(HandshakeFailed(-16)))
expect io_bytes([0, 7]) == Ok([7])
expect io_bytes([0]) == Ok([])
expect line_text([0, 'a', 'b']) == Ok("ab")
expect line_text([0]) == Ok("")
expect line_text([0, 0xff]) == Err(BadUtf8)
expect line_text([75]) == Err(TimedOut)
expect line_text([78, 'a']) == Err(Unended(['a']))
expect io_bytes([48]) == Err(Closed)
expect io_bytes([76, 0, 0, 16, 0, 0, 0, 0, 0]) == Err(TooLarge({ limit: 1_048_576 }))
