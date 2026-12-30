## The one written form of a host, so that a grant and a request that mean the
## same host compare equal.
HostName := [].{

	## An ASCII DNS name in lower case without its last dot, or a strict IPv4
	## address. Refuses what a resolver could read as a number in another form.
	name : Str -> Try(Str, [InvalidHost])
	name = |written| {
		host = HostName.ascii_lower(written)
		bare = host.drop_suffix(".")
		if bare.is_empty() or bare.count_utf8_bytes() > 253 {
			return Err(InvalidHost)
		}
		labels = bare.split_on(".")
		last = labels.last() ?? ""
		if digit_label(last) {
			if host == bare and labels.len() == 4 and labels.all(|label| HostName.decimal(label, 3, 255).is_ok()) {
				Ok(bare)
			} else {
				Err(InvalidHost)
			}
		} else if hex_label(last) or !labels.all(dns_label) {
			Err(InvalidHost)
		} else {
			Ok(bare)
		}
	}

	## The same, or an IPv6 address, with or without brackets. The answer has no
	## brackets, and an address is as RFC 5952 writes it. An IPv4 address inside an
	## IPv6 one and a zone are refused: each names a host that has a form already,
	## or that only one Mac knows.
	any : Str -> Try(Str, [InvalidHost])
	any = |written|
		if written.contains(":") {
			address = if (written.starts_with("[") and written.ends_with("]")) written.drop_prefix("[").drop_suffix("]") else written
			ipv6(address)
		} else {
			HostName.name(written)
		}

	## A whole number without leading zeros, of at most `width` digits.
	decimal : Str, U64, U32 -> Try(U16, [InvalidHost])
	decimal = |text, width, maximum| {
		bytes = text.to_utf8()
		if bytes.is_empty() or bytes.len() > width or (bytes.len() > 1 and bytes.first() == Ok('0')) {
			return Err(InvalidHost)
		}
		var $value = 0.U32
		for byte in bytes {
			if !digit(byte) {
				return Err(InvalidHost)
			}
			$value = $value * 10 + (byte - '0').to_u32()
		}
		if ($value > maximum) Err(InvalidHost) else Ok($value.to_u16_wrap())
	}

	ascii_lower : Str -> Str
	ascii_lower = |text| Str.from_utf8(text.to_utf8().map(|byte| if (byte >= 'A' and byte <= 'Z') byte + 32 else byte)) ?? crash "ASCII case conversion preserves UTF-8"
}

dns_label : Str -> Bool
dns_label = |label| {
	bytes = label.to_utf8()
	bytes.len() <= 63
		and alphanumeric(bytes.first() ?? 0)
		and alphanumeric(bytes.last() ?? 0)
		and bytes.all(|byte| alphanumeric(byte) or byte == '-')
}

digit_label : Str -> Bool
digit_label = |label| !label.is_empty() and label.to_utf8().all(digit)

## These labels can be interpreted as hexadecimal IPv4 parts by URL parsers.
hex_label : Str -> Bool
hex_label = |label| label.starts_with("0x") and label.to_utf8().drop_first(2).all(|byte| hex_digit(byte))

digit : U8 -> Bool
digit = |byte| byte >= '0' and byte <= '9'

hex_digit : U8 -> Bool
hex_digit = |byte| digit(byte) or (byte >= 'a' and byte <= 'f')

alphanumeric : U8 -> Bool
alphanumeric = |byte| digit(byte) or (byte >= 'a' and byte <= 'z')

ipv6 : Str -> Try(Str, [InvalidHost])
ipv6 = |written| {
	groups = match HostName.ascii_lower(written).split_on("::") {
		[whole] => {
			all = parse_groups(whole)?
			if all.len() == 8 {
				all
			} else {
				return Err(InvalidHost)
			}
		}
		[before, after] => {
			(head, tail) = (parse_groups(before)?, parse_groups(after)?)
			if head.len() + tail.len() > 7 {
				return Err(InvalidHost)
			}
			head.concat(List.repeat(0, 8 - head.len() - tail.len())).concat(tail)
		}
		_ => return Err(InvalidHost)
	}
	match groups {
		[0, 0, 0, 0, 0, 0xffff, _, _] => Err(InvalidHost)
		_ => Ok(show_ipv6(groups))
	}
}

parse_groups : Str -> Try(List(U16), [InvalidHost])
parse_groups = |text| {
	if text.is_empty() {
		return Ok([])
	}
	var $groups = []
	for part in text.split_on(":") {
		bytes = part.to_utf8()
		if bytes.is_empty() or bytes.len() > 4 or !bytes.all(hex_digit) {
			return Err(InvalidHost)
		}
		$groups = $groups.append(bytes.fold(0.U16, |sum, byte| sum * 16 + (if (digit(byte)) byte - '0' else byte - 'a' + 10).to_u16()))
	}
	Ok($groups)
}

## The first of the longest runs of zero groups, if it has more than one.
show_ipv6 : List(U16) -> Str
show_ipv6 = |groups| {
	var $best = { start: 0, len: 0 }
	var $run = { start: 0, len: 0 }
	var $at = 0
	for group in groups {
		$run = if (group == 0) { ..$run, len: $run.len + 1 } else { start: $at + 1, len: 0 }
		if $run.len > $best.len {
			$best = $run
		}
		$at = $at + 1
	}
	best = $best
	if best.len < 2 {
		show_groups(groups)
	} else {
		"${show_groups(groups.take_first(best.start))}::${show_groups(groups.drop_first(best.start + best.len))}"
	}
}

show_groups : List(U16) -> Str
show_groups = |groups| Str.join_with(groups.map(show_hex), ":")

show_hex : U16 -> Str
show_hex = |group| {
	digits = [12, 8, 4, 0].map(|shift| group.shr_zf_wrap(shift).to_u8_wrap().bitwise_and(15))
	shown = digits.drop_first(digits.find_first_index(|value| value != 0) ?? 3)
	Str.from_utf8(shown.map(|value| if (value < 10) '0' + value else 'a' + value - 10)) ?? crash "hexadecimal digits are UTF-8"
}

expect HostName.any("IMAP.Example.COM.") == Ok("imap.example.com")
expect HostName.any("127.0.0.1") == Ok("127.0.0.1")
expect ["", ".", "a..b", "-a", "a_b", "127.1", "0x7f.1", "1.2.3.4.", "*.example.com", "https://example.com", "a b"].all(|host| HostName.any(host) == Err(InvalidHost))

expect [("::1", "::1"), ("[::1]", "::1"), ("::", "::"), ("0:0:0:0:0:0:0:1", "::1"), ("2001:DB8:0:0:1:0:0:1", "2001:db8::1:0:0:1"), ("2001:db8:0:1:1:1:1:1", "2001:db8:0:1:1:1:1:1"), ("fe80::00a1", "fe80::a1"), ("1::", "1::")].all(|(written, host)| HostName.any(written) == Ok(host))
expect ["::ffff:1.2.3.4", "::ffff:102:304", "1:2:3:4:5:6:7", "1:2:3:4:5:6:7:8:9", "1::2::3", ":::", "fe80::1%en0", "12345::", "[::1", "1:2:3:4::5:6:7:8", ":1"].all(|host| HostName.any(host) == Err(InvalidHost))
