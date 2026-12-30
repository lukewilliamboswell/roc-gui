import HostName
import Hosted
import ServiceWire

## Private startup authority. The public module exposes the types without
## exposing their constructors, the canonical table or the hosted calls.
GrantHost := [].{
	Grant :: { data : [Http(List(Str)), Workers, Sqlite, Tcp(List(Endpoint)), Cmd(List(Str)), Files, Clipboard, OpenUrls(List(Str)), OpenFiles], register! : () => {} }
	Config :: { grants : List(Grant) }

	Problem := [
		ListedTwice({ entry : U64, grant : Str }),
		TooManyOrigins({ entry : U64, count : U64 }),
		NotAnOrigin({ entry : U64, origin : Str }),
		RepeatedOrigin({ entry : U64, origin : Str }),
		TooManyEndpoints({ entry : U64, count : U64 }),
		NotAnEndpoint({ entry : U64, host : Str, port : U16 }),
		RepeatedEndpoint({ entry : U64, host : Str, port : U16 }),
		TooManyPrograms({ entry : U64, count : U64 }),
		NotAProgram({ entry : U64, path : Str }),
		RepeatedProgram({ entry : U64, path : Str }),
		TooManySchemes({ entry : U64, count : U64 }),
		NotAScheme({ entry : U64, scheme : Str }),
		FileScheme({ entry : U64, scheme : Str }),
		RepeatedScheme({ entry : U64, scheme : Str }),
	].{
		is_eq : _
	}

	## Where a job may connect.
	Endpoint : [Exact(Str, U16), AnyHostOn(U16), AnyEndpoint]

	Origin : { secure : U8, host : Str, port : U16 }

	config : List(Grant) -> Config
	config = |grants| { grants: grants }

	http : List(Str) -> Grant
	http = |origins| {
		data: Http(origins),
		register!: || registered(Hosted.register_http!()),
	}

	workers : Grant
	workers = {
		data: Workers,
		register!: || registered(Hosted.register_workers!()),
	}

	sqlite : Grant
	sqlite = {
		data: Sqlite,
		register!: || registered(Hosted.register_sqlite!()),
	}

	tcp : List(Endpoint) -> Grant
	tcp = |endpoints| {
		data: Tcp(endpoints),
		register!: || registered(Hosted.register_tcp!()),
	}

	cmd : List(Str) -> Grant
	cmd = |programs| {
		data: Cmd(programs),
		register!: || registered(Hosted.register_cmd!()),
	}

	## Every app has the file service, so nothing registers for this grant.
	files : Grant
	files = {
		data: Files,
		register!: || {},
	}

	## Every app has the clipboard service too.
	clipboard : Grant
	clipboard = {
		data: Clipboard,
		register!: || {},
	}

	## And the service that gives links and files to other apps.
	open_urls : List(Str) -> Grant
	open_urls = |schemes| {
		data: OpenUrls(schemes),
		register!: || {},
	}

	open_files : Grant
	open_files = {
		data: OpenFiles,
		register!: || {},
	}

	## Called by the host after validating the table, once at startup.
	register! : Config => {}
	register! = |configured| {
		for grant in configured.grants {
			(grant.register!)()
		}
	}

	## Encode immutable authority without running any of the registrations.
	seal : Config -> Try(List(U8), Problem)
	seal = |configured| {
		var $sections = Dict.empty()
		var $entry = 0.U64
		for grant in configured.grants {
			$entry = $entry + 1
			entry = $entry
			(feature, name) = match grant.data {
				Http(_) => (1.U8, "Grants.http")
				Workers => (2, "Grants.workers")
				Sqlite => (4, "Grants.sqlite")
				Tcp(_) => (5, "Grants.tcp")
				Cmd(_) => (6, "Grants.cmd")
				Files => (7, "Grants.files")
				Clipboard => (8, "Grants.clipboard")
				OpenUrls(_) => (10, "Grants.open_urls")
				OpenFiles => (11, "Grants.open_files")
			}
			if $sections.contains(feature) {
				return Err(ListedTwice({ entry, grant: name }))
			}
			body = match grant.data {
				Http(origins) => seal_origins(entry, origins)?
				Tcp(endpoints) => seal_endpoints(entry, endpoints)?
				Cmd(programs) => seal_programs(entry, programs)?
				OpenUrls(schemes) => seal_schemes(entry, schemes)?
				_ => []
			}
			$sections = $sections.insert(feature, body)
		}
		bytes = [1.U8, 2, 4, 5, 6, 7, 8, 10, 11].fold(
			ServiceWire.put_u32([], $sections.len().to_u32_wrap()),
			|out, feature| match $sections.get(feature) {
				Ok(body) => ServiceWire.put_u32(out.append(feature), body.len().to_u32_wrap()).concat(body)
				Err(_) => out
			},
		)
		Ok(bytes)
	}

	## Whether this is the name of a URL's scheme (RFC 3986, section 3.1).
	is_scheme : Str -> Bool
	is_scheme = |text| match HostName.ascii_lower(text).to_utf8() {
		[first, .. as rest] => is_letter(first) and rest.all(|byte| is_letter(byte) or (byte >= '0' and byte <= '9') or ['+', '-', '.'].contains(byte))
		[] => Bool.False
	}

	## Parse precisely one origin, dropping ASCII case and an optional DNS dot.
	parse_origin : Str -> Try(Origin, [InvalidOrigin])
	parse_origin = |written| {
		(scheme, authority) = match written.split_on("://") {
			[scheme_text, authority_text] => (HostName.ascii_lower(scheme_text), authority_text)
			_ => return Err(InvalidOrigin)
		}
		(secure, default_port) = match scheme {
			"http" => (0.U8, 80.U16)
			"https" => (1, 443)
			_ => return Err(InvalidOrigin)
		}
		(host, port) = match authority.split_on(":") {
			[host_text] => (host_text, default_port)
			[host_text, port_text] => {
				parsed_port = HostName.decimal(port_text, 5, 65535) ? |_| InvalidOrigin
				if parsed_port == 0 {
					return Err(InvalidOrigin)
				}
				(host_text, parsed_port)
			}
			_ => return Err(InvalidOrigin)
		}
		canonical_host = HostName.name(host) ? |_| InvalidOrigin
		Ok({ secure, host: canonical_host, port })
	}

	explain : Problem -> Str
	explain = |problem| match problem {
		ListedTwice({ entry, grant }) => "grants entry ${entry.to_str()} cannot be sealed: ${grant} is listed twice"
		TooManyOrigins({ entry, count }) => "grants entry ${entry.to_str()}, Grants.http, cannot be sealed: it lists ${count.to_str()} origins and the limit is 64"
		NotAnOrigin({ entry, origin }) => "grants entry ${entry.to_str()}, Grants.http, cannot be sealed: ${quote_origin(origin)} is not an exact origin; write a scheme, a host and an optional port, such as \"https://api.github.com\""
		RepeatedOrigin({ entry, origin }) => "grants entry ${entry.to_str()}, Grants.http, cannot be sealed: ${quote_origin(origin)} repeats an origin"
		TooManyEndpoints({ entry, count }) => "grants entry ${entry.to_str()}, Grants.tcp, cannot be sealed: it lists ${count.to_str()} endpoints and the limit is 64"
		NotAnEndpoint({ entry, host, port }) => "grants entry ${entry.to_str()}, Grants.tcp, cannot be sealed: ${show_endpoint(host, port)} is not an endpoint; write a host without a scheme or a wildcard and a port above 0, such as Exact(\"imap.example.com\", 993)"
		RepeatedEndpoint({ entry, host, port }) => "grants entry ${entry.to_str()}, Grants.tcp, cannot be sealed: ${show_endpoint(host, port)} repeats an endpoint"
		TooManyPrograms({ entry, count }) => "grants entry ${entry.to_str()}, Grants.cmd, cannot be sealed: it lists ${count.to_str()} programs and the limit is 64"
		NotAProgram({ entry, path }) => "grants entry ${entry.to_str()}, Grants.cmd, cannot be sealed: ${quote_origin(path)} is not the path of a program; write all of it from the first slash, such as \"/usr/bin/codesign\""
		RepeatedProgram({ entry, path }) => "grants entry ${entry.to_str()}, Grants.cmd, cannot be sealed: ${quote_origin(path)} is listed twice"
		TooManySchemes({ entry, count }) => "grants entry ${entry.to_str()}, Grants.open_urls, cannot be sealed: it lists ${count.to_str()} schemes and the limit is 64"
		NotAScheme({ entry, scheme }) => "grants entry ${entry.to_str()}, Grants.open_urls, cannot be sealed: ${quote_origin(scheme)} is not a scheme; write what comes before the colon of a URL, such as \"https\""
		FileScheme({ entry, .. }) => "grants entry ${entry.to_str()}, Grants.open_urls, cannot be sealed: \"file\" would open any path; add Grants.open_files and open a file that the app holds with Workspace.open_file"
		RepeatedScheme({ entry, scheme }) => "grants entry ${entry.to_str()}, Grants.open_urls, cannot be sealed: ${quote_origin(scheme)} is listed twice"
	}
}

## Keep malformed written origins on one line of the startup diagnostic.
quote_origin : Str -> Str
quote_origin = |arg| {
	shown = arg
		.replace_each("\\", "\\\\")
		.replace_each("\"", "\\\"")
		.replace_each("\u(0000)", "\\u(0000)")
		.replace_each("\r", "\\r")
		.replace_each("\n", "\\n")
		.replace_each("\u(000B)", "\\u(000B)")
		.replace_each("\u(000C)", "\\u(000C)")
		.replace_each("\u(0085)", "\\u(0085)")
		.replace_each("\u(2028)", "\\u(2028)")
		.replace_each("\u(2029)", "\\u(2029)")
	"\"${shown}\""
}

registered : U8 -> {}
registered = |status| match status {
	0 => {}
	254 => crash "grants can only be registered on the main thread at launch"
	_ => crash "the host returned an unknown grant registration status"
}

seal_origins : U64, List(Str) -> Try(List(U8), GrantHost.Problem)
seal_origins = |entry, origins| {
	if origins.len() > 64 {
		return Err(TooManyOrigins({ entry, count: origins.len() }))
	}
	var $seen = Dict.empty()
	var $parsed = []
	for written in origins {
		origin = GrantHost.parse_origin(written) ? |_| NotAnOrigin({ entry, origin: written })
		key = (origin.secure, origin.host, origin.port)
		if $seen.contains(key) {
			return Err(RepeatedOrigin({ entry, origin: written }))
		}
		$seen = $seen.insert(key, {})
		$parsed = $parsed.append(origin)
	}
	Ok($parsed.sort_with(compare_origin).fold(ServiceWire.put_u32([], origins.len().to_u32_wrap()), write_origin))
}

## An endpoint of any host shows an empty one.
show_endpoint : Str, U16 -> Str
show_endpoint = |host, port| if (host.is_empty()) "port ${port.to_str()}" else "${quote_origin(host)} on port ${port.to_str()}"

## Each endpoint is `form:u8 host:str port:u16`. The form is 0 for one host, 1
## for any host on a port and 2 for any endpoint.
seal_endpoints : U64, List(GrantHost.Endpoint) -> Try(List(U8), GrantHost.Problem)
seal_endpoints = |entry, endpoints| {
	if endpoints.len() > 64 {
		return Err(TooManyEndpoints({ entry, count: endpoints.len() }))
	}
	var $seen = Dict.empty()
	var $parsed = []
	for written in endpoints {
		(form, host, port, shown) = match written {
			Exact(text, number) => (0.U8, HostName.any(text) ?? "", number, text)
			AnyHostOn(number) => (1, "", number, "")
			AnyEndpoint => (2, "", 0, "")
		}
		if (form == 0 and host.is_empty()) or (form != 2 and port == 0) {
			return Err(NotAnEndpoint({ entry, host: shown, port }))
		}
		if $seen.contains((form, host, port)) {
			return Err(RepeatedEndpoint({ entry, host: shown, port }))
		}
		$seen = $seen.insert((form, host, port), {})
		$parsed = $parsed.append({ secure: form, host, port })
	}
	Ok($parsed.sort_with(compare_origin).fold(ServiceWire.put_u32([], endpoints.len().to_u32_wrap()), write_origin))
}

## Programs are paths, each a length and its bytes, as they are written.
seal_programs : U64, List(Str) -> Try(List(U8), GrantHost.Problem)
seal_programs = |entry, programs| {
	if programs.len() > 64 {
		return Err(TooManyPrograms({ entry, count: programs.len() }))
	}
	var $seen = Set.empty()
	for path in programs {
		if !path.starts_with("/") or path.to_utf8().contains(0) {
			return Err(NotAProgram({ entry, path }))
		}
		if $seen.contains(path) {
			return Err(RepeatedProgram({ entry, path }))
		}
		$seen = $seen.insert(path)
	}
	Ok(programs.fold(ServiceWire.put_u32([], programs.len().to_u32_wrap()), ServiceWire.put_str))
}

## Schemes are lowercase, each a length and its bytes.
seal_schemes : U64, List(Str) -> Try(List(U8), GrantHost.Problem)
seal_schemes = |entry, schemes| {
	if schemes.len() > 64 {
		return Err(TooManySchemes({ entry, count: schemes.len() }))
	}
	var $seen = Set.empty()
	var $lower = []
	for written in schemes {
		scheme = HostName.ascii_lower(written)
		if !GrantHost.is_scheme(scheme) {
			return Err(NotAScheme({ entry, scheme: written }))
		}
		if scheme == "file" {
			return Err(
				FileScheme({ entry, scheme: written }),
			)
		}
		if $seen.contains(scheme) {
			return Err(RepeatedScheme({ entry, scheme: written }))
		}
		$seen = $seen.insert(scheme)
		$lower = $lower.append(scheme)
	}
	Ok($lower.fold(ServiceWire.put_u32([], schemes.len().to_u32_wrap()), ServiceWire.put_str))
}

is_letter : U8 -> Bool
is_letter = |byte| byte >= 'a' and byte <= 'z'

write_origin : List(U8), GrantHost.Origin -> List(U8)
write_origin = |out, { secure, host, port }|
	ServiceWire.put_str(out.append(secure), host).append(port.to_u8_wrap()).append(port.shr_zf_wrap(8).to_u8_wrap())

compare_origin : GrantHost.Origin, GrantHost.Origin -> [Before, Same, After]
compare_origin = |a, b|
	if a.secure < b.secure {
		Before
	} else if a.secure > b.secure {
		After
	} else {
		match compare_bytes(a.host.to_utf8(), b.host.to_utf8()) {
			Same => if (a.port < b.port) Before else if (a.port > b.port) After else Same
			order => order
		}
	}

compare_bytes : List(U8), List(U8) -> [Before, Same, After]
compare_bytes = |a, b| match (a, b) {
	([], []) => Same
	([], _) => Before
	(_, []) => After
	([x, .. as xs], [y, .. as ys]) => if (x < y) Before else if (x > y) After else compare_bytes(xs, ys)
}

## The same HTTP, worker and SQLite table is pinned in the host's decoder tests.
expect {
	http = GrantHost.http(["HTTPS://EXAMPLE.COM.:443", "http://127.0.0.1:9"])
	table = [
		3,
		0,
		0,
		0,
		1,
		38,
		0,
		0,
		0,
		2,
		0,
		0,
		0,
		0,
		9,
		0,
		0,
		0,
		'1',
		'2',
		'7',
		'.',
		'0',
		'.',
		'0',
		'.',
		'1',
		9,
		0,
		1,
		11,
		0,
		0,
		0,
		'e',
		'x',
		'a',
		'm',
		'p',
		'l',
		'e',
		'.',
		'c',
		'o',
		'm',
		187,
		1,
		2,
		0,
		0,
		0,
		0,
		4,
		0,
		0,
		0,
		0,
	]
	GrantHost.seal(GrantHost.config([GrantHost.sqlite, http, GrantHost.workers])) == Ok(table)
}

expect GrantHost.explain(ListedTwice({ entry: 2, grant: "Grants.sqlite" })) == "grants entry 2 cannot be sealed: Grants.sqlite is listed twice"
expect GrantHost.explain(TooManyOrigins({ entry: 1, count: 65 })) == "grants entry 1, Grants.http, cannot be sealed: it lists 65 origins and the limit is 64"
expect GrantHost.explain(NotAnOrigin({ entry: 1, origin: "https://example.com/" })) == "grants entry 1, Grants.http, cannot be sealed: \"https://example.com/\" is not an exact origin; write a scheme, a host and an optional port, such as \"https://api.github.com\""
expect GrantHost.explain(RepeatedOrigin({ entry: 1, origin: "https://EXAMPLE.com." })) == "grants entry 1, Grants.http, cannot be sealed: \"https://EXAMPLE.com.\" repeats an origin"

expect {
	origin = "https://example.com/\u(0000)\r\n"
	explained = GrantHost.explain(NotAnOrigin({ entry: 1, origin }))
	!explained.to_utf8().any(|byte| [0.U8, 10, 13].contains(byte))
}

expect {
	many = GrantHost.http(List.repeat("https://example.com", 65))
	GrantHost.seal(GrantHost.config([GrantHost.workers, many])) == Err(TooManyOrigins({ entry: 2, count: 65 }))
}

expect GrantHost.seal(GrantHost.config([GrantHost.sqlite, GrantHost.workers, GrantHost.sqlite])) == Err(ListedTwice({ entry: 3, grant: "Grants.sqlite" }))

expect {
	first = "https://example.com"
	repeat = "HTTPS://EXAMPLE.COM.:443"
	GrantHost.seal(GrantHost.config([GrantHost.http([first, repeat])])) == Err(RepeatedOrigin({ entry: 1, origin: repeat }))
}

expect {
	endpoints = [AnyEndpoint, Exact("IMAP.example.com.", 993), AnyHostOn(25), Exact("[::1]", 0x0102)]
	body = [4.U8, 0, 0, 0, 0, 3, 0, 0, 0, ':', ':', '1', 2, 1, 0, 16, 0, 0, 0].concat("imap.example.com".to_utf8()).concat([225, 3, 1, 0, 0, 0, 0, 25, 0, 2, 0, 0, 0, 0, 0, 0])
	GrantHost.seal(GrantHost.config([GrantHost.tcp(endpoints)])) == Ok(ServiceWire.put_u32([1, 0, 0, 0, 5], body.len().to_u32_wrap()).concat(body))
}

expect GrantHost.seal(GrantHost.config([GrantHost.tcp([Exact("*.example.com", 25)])])) == Err(NotAnEndpoint({ entry: 1, host: "*.example.com", port: 25 }))
expect GrantHost.seal(GrantHost.config([GrantHost.tcp([AnyHostOn(0)])])) == Err(NotAnEndpoint({ entry: 1, host: "", port: 0 }))
expect GrantHost.seal(GrantHost.config([GrantHost.tcp([Exact("::1", 1), Exact("[0:0::1]", 1)])])) == Err(RepeatedEndpoint({ entry: 1, host: "[0:0::1]", port: 1 }))
expect GrantHost.seal(GrantHost.config([GrantHost.tcp(List.repeat(AnyEndpoint, 65))])) == Err(TooManyEndpoints({ entry: 1, count: 65 }))
expect GrantHost.explain(NotAnEndpoint({ entry: 1, host: "a b", port: 25 })) == "grants entry 1, Grants.tcp, cannot be sealed: \"a b\" on port 25 is not an endpoint; write a host without a scheme or a wildcard and a port above 0, such as Exact(\"imap.example.com\", 993)"

expect GrantHost.seal(GrantHost.config([GrantHost.cmd(["/b", "/a"])])) == Ok([1, 0, 0, 0, 6, 16, 0, 0, 0, 2, 0, 0, 0, 2, 0, 0, 0, '/', 'b', 2, 0, 0, 0, '/', 'a'])
expect GrantHost.seal(GrantHost.config([GrantHost.open_files, GrantHost.open_urls(["HTTPS", "x-a.b+1"])])) == Ok([2, 0, 0, 0, 10, 24, 0, 0, 0, 2, 0, 0, 0, 5, 0, 0, 0, 'h', 't', 't', 'p', 's', 7, 0, 0, 0, 'x', '-', 'a', '.', 'b', '+', '1', 11, 0, 0, 0, 0])
expect ["", "https:", "https://", "1a", "a b", "é"].all(|scheme| GrantHost.seal(GrantHost.config([GrantHost.open_urls([scheme])])) == Err(NotAScheme({ entry: 1, scheme })))
expect GrantHost.seal(GrantHost.config([GrantHost.open_urls(["https", "File"])])) == Err(FileScheme({ entry: 1, scheme: "File" }))
expect GrantHost.seal(GrantHost.config([GrantHost.open_urls(["https", "HTTPS"])])) == Err(RepeatedScheme({ entry: 1, scheme: "HTTPS" }))
expect GrantHost.seal(GrantHost.config([GrantHost.open_urls(List.repeat("a", 65))])) == Err(TooManySchemes({ entry: 1, count: 65 }))
expect GrantHost.explain(NotAScheme({ entry: 1, scheme: "https://" })) == "grants entry 1, Grants.open_urls, cannot be sealed: \"https://\" is not a scheme; write what comes before the colon of a URL, such as \"https\""
expect GrantHost.seal(GrantHost.config([GrantHost.cmd(["codesign"])])) == Err(NotAProgram({ entry: 1, path: "codesign" }))
expect GrantHost.seal(GrantHost.config([GrantHost.cmd(["/a", "/a"])])) == Err(RepeatedProgram({ entry: 1, path: "/a" }))
expect GrantHost.seal(GrantHost.config([GrantHost.cmd(List.repeat("/a", 65))])) == Err(TooManyPrograms({ entry: 1, count: 65 }))
