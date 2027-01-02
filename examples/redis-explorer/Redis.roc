import pf.Tcp
import pf.Worker
import Resp

## What the page asks of the server, each in a job with a connection of its own.
## Nothing here changes the server. Each error is a sentence for the person.
Redis := [].{

	host : Str
	host = "127.0.0.1"

	port : U16
	port = 6379

	address : Str
	address = "${host}:${port.to_str()}"

	## A key is any bytes. `name` is how it is shown.
	Key : { bytes : List(U8), name : Str }

	Found : { keys : List(Key), cursor : Str, total : U64 }

	Value : { kind : Str, expires : [Never, In(U64)], total : U64, rows : List({ left : Str, right : Str }), text : Str }

	## So many keys, and so many items or bytes of a value, come at once.
	most_keys : U64
	most_keys = 1_000

	most_items : U64
	most_items = 1_000

	most_bytes : U64
	most_bytes = 65_536

	scan : Worker.Task({ wanted : Str, cursor : Str }, Found, Str)
	scan = Worker.task({
		name: "roc-gui/redis-explorer/scan",
		run!: |{ wanted, cursor }| {
			server = open!()?
			total = match ask!(server, words(["DBSIZE"]))? {
				Number(count) => count.to_u64_wrap()
				other => return Err(strange(other))
			}
			var $cursor = cursor
			var $keys = []
			var $is_over = Bool.False
			while !$is_over {
				match ask!(server, words(["SCAN", $cursor, "MATCH", Redis.pattern(wanted), "COUNT", "500"]))? {
					Many([Text(next), Group(_), .. as found]) => {
						$cursor = Str.from_utf8_lossy(next)
						$keys = $keys.concat(found.keep_oks(|item| text_of(item).map_ok(|bytes| { bytes, name: Str.from_utf8_lossy(bytes) })))
						$is_over = $cursor == "0" or $keys.len() >= Redis.most_keys
					}
					other => return Err(strange(other))
				}
			}
			_ = server.close!()
			Ok({ keys: Redis.merged($keys, []), cursor: $cursor, total })
		},
	})

	value : Worker.Task(List(U8), Value, Str)
	value = Worker.task({
		name: "roc-gui/redis-explorer/value",
		run!: |key| {
			server = open!()?
			kind = match ask!(server, of(key, "TYPE", []))? {
				Simple("none") => return Err("This key is not there any more.")
				Simple(word) => word
				other => return Err(strange(other))
			}
			expires = match ask!(server, of(key, "PTTL", []))? {
				Number(ms) => if (ms < 0) Never else In(ms.to_u64_wrap())
				other => return Err(strange(other))
			}
			(count_with, read_with, more) = match kind {
				"string" => ("STRLEN", "GETRANGE", ["0", (Redis.most_bytes - 1).to_str()])
				"list" => ("LLEN", "LRANGE", ["0", last_item])
				"set" => ("SCARD", "SSCAN", ["0", "COUNT", some_items])
				"hash" => ("HLEN", "HSCAN", ["0", "COUNT", some_items])
				"zset" => ("ZCARD", "ZRANGE", ["0", last_item, "WITHSCORES"])
				"stream" => ("XLEN", "XRANGE", ["-", "+", "COUNT", some_items])
				_ => return Err("Redis Explorer can't show a value of the type “${kind}”.")
			}
			total = match ask!(server, of(key, count_with, []))? {
				Number(count) => count.to_u64_wrap()
				other => return Err(strange(other))
			}
			reply = ask!(server, of(key, read_with, more))?
			_ = server.close!()
			nothing = { kind: Redis.kind_name(kind), expires, total, rows: [], text: "" }
			match (kind, reply) {
				("string", Bytes(bytes)) => Ok({ ..nothing, text: Str.from_utf8_lossy(bytes) })
				("list", Many(items)) => Ok({ ..nothing, rows: items.map_with_index(|item, index| { left: index.to_str(), right: shown(item) }) })
				("set", Many([_, Group(_), .. as items])) => Ok({ ..nothing, rows: items.map(|item| { left: shown(item), right: "" }) })
				("hash", Many([_, Group(_), .. as items])) => Ok({ ..nothing, rows: pairs(items) })
				("zset", Many(items)) => Ok({ ..nothing, rows: pairs(items) })
				("stream", Many(items)) => Ok({ ..nothing, rows: entries(items) })
				(_, other) => Err(strange(other))
			}
		},
	})

	## What the person writes is part of a name, unless it has a sign of a
	## pattern.
	pattern : Str -> Str
	pattern = |wanted| {
		part = wanted.trim()
		if (part.is_empty()) "*" else if (["*", "?", "["].any(|sign| part.contains(sign))) part else "*${part}*"
	}

	## Keys in order, each once. A server may give one twice.
	merged : List(Key), List(Key) -> List(Key)
	merged = |some, more| some.concat(more).sort_with(|a, b| in_order(a.bytes, b.bytes)).fold(
		[],
		|kept, key| match kept.last() {
			Ok(before) if before.bytes == key.bytes => kept
			_ => kept.append(key)
		},
	)

	kind_name : Str -> Str
	kind_name = |kind| if (kind == "zset") "sorted set" else kind

	broken : Worker.Error(Str) -> Str
	broken = |problem| match problem {
		Failed(why) => why
		NotSent(why) => Worker.explain_not_sent(why)
		_ => "The job ended early. Try it again."
	}
}

last_item : Str
last_item = (Redis.most_items - 1).to_str()

some_items : Str
some_items = Redis.most_items.to_str()

open! : () => Try(Tcp.Connection, Str)
open! = || Tcp.connect!({ host: Redis.host, port: Redis.port, io_timeout: Ms(10_000) }).map_err(
	|problem| match problem {
		Refused | Unreachable | NameNotFound => "Nothing answers at ${Redis.address}. Start Redis there, and try it again."
		TimedOut => "${Redis.address} did not answer in time. Try it again."
		NotGranted => "This application may not reach ${Redis.address}."
		TooManyConnections(_) => "Too many connections are open. Try it again."
		_ => "The connection to ${Redis.address} failed."
	},
)

words : List(Str) -> List(List(U8))
words = |parts| parts.map(|part| part.to_utf8())

## A command about a key.
of : List(U8), Str, List(Str) -> List(List(U8))
of = |key, name, more| [name.to_utf8(), key].concat(words(more))

## One command and its reply. An error of the server is an error here.
ask! : Tcp.Connection, List(List(U8)) => Try(Resp.Reply, Str)
ask! = |server, parts| {
	server.write!(Resp.command(parts)) ? cut
	var $bytes = []
	var $reply = Err(Short)
	while $reply == Err(Short) {
		$bytes = $bytes.concat(server.read!(1_048_576) ? cut)
		$reply = Resp.read($bytes)
	}
	match $reply {
		Ok((Problem(why), _)) => Err(refusal(why))
		Ok((reply, _)) => Ok(reply)
		Err(_) => Err(no_redis)
	}
}

cut : Tcp.IoError -> Str
cut = |problem| match problem {
	TimedOut => "The server stopped answering. Try it again."
	_ => "The server ended the connection. Try it again."
}

refusal : Str -> Str
refusal = |why| if (why.starts_with("NOAUTH")) "This server wants a password, and Redis Explorer has none to give." else "The server says: ${why}"

no_redis : Str
no_redis = "What answers at ${Redis.address} is not Redis."

strange : Resp.Reply -> Str
strange = |_| no_redis

text_of : Resp.Item -> Try(List(U8), [NoText])
text_of = |item| match item {
	Text(bytes) => Ok(bytes)
	_ => Err(NoText)
}

shown : Resp.Item -> Str
shown = |item| match item {
	Text(bytes) => Str.from_utf8_lossy(bytes)
	Count(n) => n.to_str()
	_ => ""
}

pairs : List(Resp.Item) -> List({ left : Str, right : Str })
pairs = |items| items.chunks_of(2).map(
	|pair| match pair {
		[left, right] => { left: shown(left), right: shown(right) }
		_ => { left: "", right: "" }
	},
)

## Each entry of a stream is a group of its id and a group of fields.
entries : List(Resp.Item) -> List({ left : Str, right : Str })
entries = |items| {
	var $rows = []
	var $rest = items
	var $is_over = Bool.False
	while !$is_over {
		match $rest {
			[Group(2), id, Group(count), .. as more] => {
				fields = pairs(more.take_first(count)).map(|{ left, right }| "${left}: ${right}")
				$rows = $rows.append({ left: shown(id), right: Str.join_with(fields, ", ") })
				$rest = more.drop_first(count)
			}
			_ => {
				$is_over = Bool.True
			}
		}
	}
	$rows
}

in_order : List(U8), List(U8) -> [Before, Same, After]
in_order = |x, y| {
	var $at = 0.U64
	while $at < x.len() and x.get($at) == y.get($at) {
		$at = $at + 1
	}
	match (x.get($at), y.get($at)) {
		(Err(_), Err(_)) => Same
		(Err(_), _) => Before
		(_, Err(_)) => After
		(Ok(a), Ok(b)) => if (a < b) Before else After
	}
}

expect Redis.pattern(" user ") == "*user*"
expect Redis.pattern("user:*") == "user:*"
expect Redis.pattern("") == "*"
expect {
	key = |name| { bytes: name.to_utf8(), name }
	Redis.merged([key("b"), key("a")], [key("ab"), key("b")]) == [key("a"), key("ab"), key("b")]
}
expect entries([Group(2), Text("1-0".to_utf8()), Group(2), Text("a".to_utf8()), Text("b".to_utf8()), Group(2), Text("2-0".to_utf8()), Group(0)]) == [{ left: "1-0", right: "a: b" }, { left: "2-0", right: "" }]
