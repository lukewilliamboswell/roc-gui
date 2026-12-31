import pf.Files
import pf.Http
import pf.Worker

## What the page says of an answer, and the job that reads its body.
Replies := [].{

	Body : [NotText, Text({ raw : Str, laid_out : Str, is_whole : Bool })]

	## The most of a body that the page shows.
	most : U64
	most = 262_144

	read : Worker.Task({ file : Files.File, is_json : Bool }, Body, Str)
	read = Worker.task({
		name: "roc-gui/http-workbench/read",
		run!: |{ file, is_json }| {
			bytes = file.read!({ start: 0, len: file.size().min(Replies.most) }) ? |_| "The body could not be read from the disk."
			is_whole = bytes.len() == file.size()
			Ok(
				if bytes.contains(0) {
					NotText
				} else {
					raw = Str.from_utf8_lossy(bytes)
					Text({ raw, laid_out: if (is_json and is_whole) Str.from_utf8_lossy(Replies.lay_out(bytes)) else raw, is_whole })
				},
			)
		},
	})

	## JSON with a line for each value. Only spaces outside of strings change,
	## so text that is no JSON keeps all its letters.
	lay_out : List(U8) -> List(U8)
	lay_out = |bytes| {
		var $out = List.with_capacity(bytes.len() * 2)
		var $depth = 0.U64
		var $in_string = Bool.False
		var $escaped = Bool.False

		# An opening bracket waits, because an empty pair stays on its line.
		var $opened = Bool.False
		for byte in bytes {
			if $in_string {
				$out = $out.append(byte)
				if $escaped {
					$escaped = Bool.False
				} else if byte == '\\' {
					$escaped = Bool.True
				} else if byte == '"' {
					$in_string = Bool.False
				}
			} else if byte == ' ' or byte == '\n' or byte == '\r' or byte == '\t' {
				{}
			} else {
				closes = byte == '}' or byte == ']'
				if closes {
					$depth = if ($depth == 0) 0 else $depth - 1
				}
				if $opened != closes {
					$out = line($out, $depth)
				}
				$opened = byte == '{' or byte == '['
				$out = $out.append(byte)
				if $opened {
					$depth = $depth + 1
				} else if byte == ',' {
					$out = line($out, $depth)
				} else if byte == ':' {
					$out = $out.append(' ')
				} else if byte == '"' {
					$in_string = Bool.True
				}
			}
		}
		$out
	}

	header : List((Str, Str)), Str -> Str
	header = |headers, wanted| match headers.find_first(|(name, _)| name.with_ascii_lowercased() == wanted) {
		Ok((_, value)) => value
		Err(_) => ""
	}

	failure : Http.HttpFailure, Str -> Str
	failure = |problem, origin| match problem {
		NotGranted => "The answer leads to another server. This application may only reach ${origin}."
		InvalidUrl => "The path can't be part of an address. Write a space as %20, and other letters in the same way."
		RefusedHeader({ name }) => "The header “${name}” can't be sent: its name or value is not allowed."
		Timeout => "There was no answer in time."
		Offline => "This computer has no network."
		NameNotFound => "The name of the server is not known."
		Unreachable => "Nothing answers at ${origin}. Is the server running?"
		ConnectionLost => "The connection broke before the answer was complete."
		Tls(UnknownIssuer) => "Nobody that this computer trusts vouches for the server."
		Tls(Expired) => "The server's certificate has run out."
		Tls(HandshakeFailed) => "No secure connection could be made."
		TooManyRedirects => "The server sends the request on and on."
		TooLarge => "The answer has more than 16 MB, so it was not taken."
		DiskFull => "There is no room on the disk for the answer."
		TooManyHandles => "Too many answers are open. Clear the history."
		FileUnreadable => "The file to send can't be read."
		Unavailable(_) => "What came back is not HTTP."
		Refused => "Too many requests are waiting."
	}

	reason : U16 -> Str
	reason = |status| match status {
		200 => "OK"
		201 => "Created"
		202 => "Accepted"
		204 => "No Content"
		301 => "Moved Permanently"
		302 => "Found"
		304 => "Not Modified"
		307 => "Temporary Redirect"
		308 => "Permanent Redirect"
		400 => "Bad Request"
		401 => "Unauthorized"
		403 => "Forbidden"
		404 => "Not Found"
		405 => "Method Not Allowed"
		409 => "Conflict"
		415 => "Unsupported Media Type"
		422 => "Unprocessable Content"
		429 => "Too Many Requests"
		500 => "Internal Server Error"
		501 => "Not Implemented"
		502 => "Bad Gateway"
		503 => "Service Unavailable"
		504 => "Gateway Timeout"
		_ => ""
	}
}

line : List(U8), U64 -> List(U8)
line = |out, depth| out.append('\n').concat(List.repeat(' ', depth * 2))

laid : Str -> Str
laid = |text| Str.from_utf8_lossy(Replies.lay_out(text.to_utf8()))

expect laid("{\"a\":[1, 2],\"b\":{}}") == "{\n  \"a\": [\n    1,\n    2\n  ],\n  \"b\": {}\n}"
expect laid("\"a \\\" {b\"") == "\"a \\\" {b\""
expect laid("[]") == "[]"
expect laid("]]") == "\n]\n]"
expect Replies.header([("Content-Type", "a/b")], "content-type") == "a/b"
