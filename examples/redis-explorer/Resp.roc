## The protocol of Redis, as pure functions: a command as bytes, and what the
## server's bytes say. https://redis.io/docs/latest/develop/reference/protocol-spec/
Resp := [].{

	Reply : [Simple(Str), Problem(Str), Number(I64), Bytes(List(U8)), Missing, Many(List(Resp.Item))]

	## An item of a list. Lists in lists are flat here: each has its length
	## before its items, which is all that the replies to this application need.
	Item : [Text(List(U8)), Count(I64), Nothing, Group(U64)]

	command : List(List(U8)) -> List(U8)
	command = |parts| parts.fold(
		"*${parts.len().to_str()}\r\n".to_utf8(),
		|out, part| out.concat("$${part.len().to_str()}\r\n".to_utf8()).concat(part).concat([13, 10]),
	)

	## The first reply in these bytes and what follows it. `Short`: the rest has
	## not come yet. `Strange`: no Redis says this.
	read : List(U8) -> Try((Reply, List(U8)), [Short, Strange])
	read = |bytes| {
		(mark, line, start) = head(bytes, 0)?
		match mark {
			'+' => Ok((Simple(Str.from_utf8_lossy(line)), bytes.drop_first(start)))
			'-' => Ok((Problem(Str.from_utf8_lossy(line)), bytes.drop_first(start)))
			'*' => {
				var $left = length(line)?
				var $at = start
				var $items = []
				if $left < 0 {
					return Ok((Missing, bytes.drop_first(start)))
				}
				while $left > 0 {
					(item, next) = one(bytes, $at)?
					$items = $items.append(item)
					$at = next
					$left = match item {
						Group(more) => $left - 1 + more.to_i64_wrap()
						_ => $left - 1
					}
				}
				Ok((Many($items), bytes.drop_first($at)))
			}
			_ => {
				(item, next) = one(bytes, 0)?
				reply = match item {
					Text(text) => Bytes(text)
					Count(n) => Number(n)
					_ => Missing
				}
				Ok((reply, bytes.drop_first(next)))
			}
		}
	}
}

one : List(U8), U64 -> Try((Resp.Item, U64), [Short, Strange])
one = |bytes, at| {
	(mark, line, start) = head(bytes, at)?
	match mark {
		'+' => Ok((Text(line), start))
		':' => Ok((Count(length(line)?), start))
		'*' => {
			count = length(line)?
			Ok((if (count < 0) Nothing else Group(count.to_u64_wrap()), start))
		}
		'$' => {
			count = length(line)?
			size = count.to_u64_wrap()
			if count < 0 {
				Ok((Nothing, start))
			} else if count > 536_870_912 {
				Err(Strange)
			} else if bytes.len() < start + size + 2 {
				Err(Short)
			} else {
				Ok((Text(bytes.sublist({ start, len: size })), start + size + 2))
			}
		}
		_ => Err(Strange)
	}
}

## The mark of what is at `at`, the rest of its line, and where the next line is.
head : List(U8), U64 -> Try((U8, List(U8), U64), [Short, Strange])
head = |bytes, at| {
	mark = bytes.get(at) ? |_| Short
	if !(['+', '-', ':', '$', '*'].contains(mark)) {
		return Err(Strange)
	}
	var $end = at + 1
	while (bytes.get($end) ?? 13) != 13 {
		$end = $end + 1
	}
	if (bytes.len() < $end + 2) Err(Short) else Ok((mark, bytes.sublist({ start: at + 1, len: $end - at - 1 }), $end + 2))
}

length : List(U8) -> Try(I64, [Short, Strange])
length = |line| I64.from_str(Str.from_utf8_lossy(line)).map_err(|_| Strange)

expect Resp.command(["GET".to_utf8(), "a".to_utf8()]) == "*2\r\n$3\r\nGET\r\n$1\r\na\r\n".to_utf8()
expect Resp.read("+PONG\r\n:1".to_utf8()) == Ok((Simple("PONG"), ":1".to_utf8()))
expect Resp.read("-ERR no\r\n".to_utf8()) == Ok((Problem("ERR no"), []))
expect Resp.read(":-2\r\n".to_utf8()) == Ok((Number(-2), []))
expect Resp.read("$2\r\nab\r\n".to_utf8()) == Ok((Bytes("ab".to_utf8()), []))
expect Resp.read("$-1\r\n".to_utf8()) == Ok((Missing, []))
expect Resp.read("*2\r\n$1\r\n0\r\n*2\r\n$1\r\na\r\n$1\r\nb\r\n+".to_utf8()) == Ok((Many([Text("0".to_utf8()), Group(2), Text("a".to_utf8()), Text("b".to_utf8())]), "+".to_utf8()))
expect Resp.read("*1\r\n$5\r\nab".to_utf8()) == Err(Short)
expect Resp.read("$2".to_utf8()) == Err(Short)
expect Resp.read("HTTP/1.1 400\r\n".to_utf8()) == Err(Strange)
expect Resp.read("$x\r\n".to_utf8()) == Err(Strange)
