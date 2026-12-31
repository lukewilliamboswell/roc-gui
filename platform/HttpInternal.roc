import engine.EngineHost
import FileInternal
import ServiceWire

## What the host answers to an HTTP request.
HttpInternal := [].{

	## Why there is no response. A response with any status is no failure.
	HttpFailure : [
		## `Grants.http` doesn't list the server, or a redirect led to one that it doesn't list.
		## A person can also take the grant back while the app runs.
		NotGranted,

		## The URL is not absolute, or its scheme is not `http` or `https`.
		InvalidUrl,

		## The request was not sent. The name of this header is no HTTP token, its value has a
		## line break or a NUL, or the header belongs to the connection, as `Host` and
		## `Content-Length` do.
		RefusedHeader({ name : Str }),

		## The computer has no connection to a network.
		Offline,

		## No server has this name.
		NameNotFound,

		## The server takes no connection at this port.
		Unreachable,

		## The connection ended before the whole answer came.
		ConnectionLost,

		## The server's certificate was refused, or the two found no way to encrypt.
		Tls([UnknownIssuer, Expired, HandshakeFailed]),

		## The server redirected more than 20 times.
		TooManyRedirects,

		## The body is longer than the request's `max_bytes`.
		TooLarge,

		## The disk has no room for the body.
		DiskFull,

		## The app holds as many files as it can.
		TooManyHandles,

		## The file to send has gone or changed since the app got it. Ask the user for it again.
		FileUnreadable,

		## The request's `timeout` ran out, or nothing moved for 10 minutes and it had none.
		Timeout,

		## Too many requests are in flight.
		Refused,

		## Something else, as the system names it. The domain `http` is an answer that is
		## no HTTP. Show or log it, and don't match on it.
		Unavailable({ domain : Str, code : I64 }),
	]

	## The server's answer. `body` is a file on the disk, which goes when the app lets go of it.
	Response : { status : U16, headers : List((Str, Str)), body : FileInternal.File }

	## Read a response or the reason that there is none.
	http_answer : EngineHost.ServiceOutcome -> Try(Response, HttpFailure)
	http_answer = |outcome| match outcome {
		Answered({ tag: 21, payload, handles: [handle] }) => {
			{ status, headers, end } = ServiceWire.response_head(payload) ?? bad_answer("a response needs a whole head")
			match FileInternal.read_snapshot(payload, end, handle) {
				Ok({ file, end: last }) if last == payload.len() => Ok({ status, headers, body: file })
				_ => bad_answer("a response needs one whole file record")
			}
		}
		Answered({ tag: 2, payload: [class, .. as rest], handles: [] }) => Err(failure(class, rest))
		Answered({ tag: 7, payload: [], handles: [] }) => Err(Timeout)
		Answered({ tag: 253, payload: [], handles: [] }) => Err(NotGranted)
		Refused => Err(Refused)
		_ => bad_answer("wrong outcome for an HTTP request")
	}
}

## The classes of tag 2, in the order of `HttpFailure.payload` in the host.
failure : U8, List(U8) -> HttpInternal.HttpFailure
failure = |class, rest| match (class, rest) {
	(1, []) => InvalidUrl
	(2, _) => match ServiceWire.get_str(rest, 0) {
		Ok((name, end)) if end == rest.len() => RefusedHeader({ name: name })
		_ => bad_answer("a refused header needs its name")
	}
	(3, []) => Offline
	(4, []) => NameNotFound
	(5, []) => Unreachable
	(6, []) => ConnectionLost
	(7, []) => Tls(UnknownIssuer)
	(8, []) => Tls(Expired)
	(9, []) => Tls(HandshakeFailed)
	(10, []) => TooManyRedirects
	(11, []) => TooLarge
	(12, []) => DiskFull
	(13, []) => TooManyHandles
	(14, _) => match (ServiceWire.get_i64(rest, 0), ServiceWire.get_str(rest, 8)) {
		(Ok(code), Ok((domain, end))) if end == rest.len() => Unavailable({ domain, code })
		_ => bad_answer("a failure of the system needs its code and domain")
	}
	(15, []) => FileUnreadable
	_ => bad_answer("unknown HTTP failure")
}

bad_answer : Str -> value
bad_answer = |reason| crash "contract: HTTP service result: ${reason}"

failed : List(U8) -> Try(HttpInternal.Response, HttpInternal.HttpFailure)
failed = |payload| HttpInternal.http_answer(Answered({ tag: 2, payload, handles: [] }))

expect failed([1]) == Err(InvalidUrl) and failed([8]) == Err(Tls(Expired)) and failed([13]) == Err(TooManyHandles) and failed([15]) == Err(FileUnreadable)
expect failed(ServiceWire.put_str([2], "Host")) == Err(RefusedHeader({ name: "Host" }))
expect failed(ServiceWire.put_str(ServiceWire.put_i64([14], -5), "os")) == Err(Unavailable({ domain: "os", code: -5 }))
expect HttpInternal.http_answer(Answered({ tag: 253, payload: [], handles: [] })) == Err(NotGranted)
