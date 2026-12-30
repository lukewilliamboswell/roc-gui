import time.ClockTime
import time.GregorianDate

## Write dates, times and numbers as the user's region does.
##
## `boot.region` holds the user's [Region]. Each function only reads it, so a view, a
## job and an `expect` can all format, and none of them asks the host.
Format := [].{

	## How one region writes dates, times and numbers. `boot.region` and
	## `App.environment({})` give the user's.
	##
	## Its parts are in a box, so a cell or a signal that holds it copies one reference.
	Region :: { parts : Box(Parts) }.{
		is_eq : Region, Region -> Bool
		is_eq = |Region.(a), Region.(b)| Box.unbox(a.parts) == Box.unbox(b.parts)

		## Encode a region's conventions for `Wire.Sendable` or other Roc codecs.
		encoder_for = |format| {
			encode = WireConventions.encoder_for(format)
			|r, state| encode(WireConventions.(Format.conventions(r)), state)
		}

		## Decode a region's conventions and rebuild its compiled date/time parts.
		parser_for = |format| {
			parse = WireConventions.parser_for(format)
			|state| {
				{ value: WireConventions.(c), rest } = parse(state)?
				Ok({ value: Format.region(c), rest })
			}
		}
	}

	## What the host reports of a region. The patterns are those of Unicode, as in
	## `"d MMM y"`. `least_before` is how many digits stand before the last group
	## at least, which is 2 where 1234 has no separator and 12.345 has one.
	Conventions : {
		digits : List(Str),
		decimal : Str,
		grouping : Str,
		minus : Str,
		last_group : U64,
		other_groups : U64,
		least_before : U64,
		date : Str,
		time : Str,
		months : List(Str),
		morning : Str,
		afternoon : Str,
	}

	## For readers of boot bytes and tests: read the patterns once, so formatting does not. A pattern that
	## cannot be read gives the form of ISO 8601: `2028-05-03` and `14:30`.
	region : Conventions -> Region
	region = |c| {
		said = {
			..c,
			digits: if (c.digits.len() == 10) c.digits else latin,
			decimal: if (c.decimal.is_empty()) "." else c.decimal,
			minus: if (c.minus.is_empty()) "-" else c.minus,
			other_groups: if (c.other_groups == 0) c.last_group else c.other_groups,
			least_before: c.least_before.max(1),
			# The special space before AM looks like any other, so a text to compare with would
			# seem equal and not be. A date keeps its spaces.
			time: c.time.replace_each("\u(202f)", " ").replace_each("\u(a0)", " "),
		}
		Region.({ parts: Box.box({ said, date: date_parts(said) ?? iso_date, time: time_parts(said) ?? iso_time }) })
	}

	## For writers of boot bytes: what the host reported, as [region] keeps it.
	conventions : Region -> Conventions
	conventions = |Region.({ parts })| Box.unbox(parts).said

	## The region of a spec that sets none: English as in the United States.
	en_us : Region
	en_us = Format.region(american)

	## A date with the short name of its month: `May 3, 2028`, `3 May 2028` or, where that
	## is usual, `03.05.2028`. It is always in the Gregorian calendar.
	date : GregorianDate, Region -> Str
	date = |day, Region.({ parts })| {
		r = Box.unbox(parts)
		c = r.said
		fields = day.to_fields()
		r.date.fold(
			"",
			|text, part| text.concat(
				match part {
					Text(literal) => literal
					Year => number(c.digits, c.minus, fields.year)
					ShortYear => padded(c.digits, fields.year.abs() % 100)
					Month => number(c.digits, c.minus, fields.month.to_i64())
					PaddedMonth => padded(c.digits, fields.month.to_i64())
					MonthName => c.months.get(fields.month.to_u64() - 1) ?? ""
					Day => number(c.digits, c.minus, fields.day.to_i64())
					PaddedDay => padded(c.digits, fields.day.to_i64())
				},
			),
		)
	}

	## The hour and minute on a clock of 12 or 24 hours, as the user has chosen:
	## `2:30 PM` or `14:30`.
	time : ClockTime, Region -> Str
	time = |clock, Region.({ parts })| {
		r = Box.unbox(parts)
		c = r.said
		{ hour, minute, .. } = clock.to_fields()
		r.time.fold(
			"",
			|text, part| text.concat(
				match part {
					Text(literal) => literal
					Hour(clock_hours, width) => {
						shown = on_clock(hour, clock_hours)
						if (width == Padded) padded(c.digits, shown) else number(c.digits, c.minus, shown)
					}
					Minute => padded(c.digits, minute.to_i64())
					HalfDay => if (hour < 12) c.morning else c.afternoon
				},
			),
		)
	}

	## A whole number with its groups: `1,234,567`, `1.234.567` or `12,34,567`.
	integer : n, Region -> Str where [n.to_i128 : n -> I128]
	integer = |n, Region.({ parts })| {
		c = Box.unbox(parts).said
		text = n.to_i128().to_str()
		match text.to_utf8() {
			['-', .. as digits] => c.minus.concat(grouped(digits, c))
			digits => grouped(digits, c)
		}
	}

	## A number rounded to its places after the decimal separator. `Exactly(2)` gives
	## `0.50`, and `UpTo(2)` gives `0.5`. There are at most 9 places.
	decimal : Dec, [Exactly(U8), UpTo(U8)], Region -> Str
	decimal = |value, places, Region.({ parts })| {
		c = Box.unbox(parts).said
		(wanted, trims) = match places {
			Exactly(n) => (n.min(9), Bool.False)
			UpTo(n) => (n.min(9), Bool.True)
		}
		(negative, whole, after) = rounded(value, wanted.to_u64())
		kept = if (trims) without_last_zeros(after) else after
		sign = if (negative and (whole != ['0'] or kept.any(|digit| digit != '0'))) c.minus else ""
		number_text = grouped(whole, c)
		if (kept.is_empty()) sign.concat(number_text) else "${sign}${number_text}${c.decimal}${in_digits(c.digits, kept)}"
	}

	## The size of a file, where 1 KB is 1,000 bytes, as in Finder: `999 B`, `1.6 MB` or
	## `1,6 MB`. The units are the same in every language.
	bytes : U64, Region -> Str
	bytes = |count, Region.({ parts })| {
		c = Box.unbox(parts).said
		if count < 1_000 {
			return in_digits(c.digits, count.to_str().to_utf8()).concat(" B")
		}
		var $step = 100.U64
		for unit in [" KB", " MB", " GB"] {
			tenths = to_nearest(count, $step)
			if tenths < 10_000 {
				return one_place(tenths, c).concat(unit)
			}
			$step = $step * 1_000
		}
		one_place(to_nearest(count, $step), c).concat(" TB")
	}
}

Parts : { said : Format.Conventions, date : List(DatePart), time : List(TimePart) }

## Private nominal wrapper so `Format.Region` can derive `encoder_for` and `parser_for`
## for any Roc codec format without pulling wire dependencies into `Format`.
WireConventions := Format.Conventions.{
	encoder_for : _
	parser_for : _
}

DatePart : [Text(Str), Year, ShortYear, Month, PaddedMonth, MonthName, Day, PaddedDay]

## The four clocks of Unicode: `H` has the hours 0 to 23, `k` 1 to 24, `h` 1 to 12 and `K` 0 to 11.
TimePart : [Text(Str), Hour([From0To23, From1To24, From1To12, From0To11], [Plain, Padded]), Minute, HalfDay]

latin = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"]

american : Format.Conventions
american = {
	digits: latin,
	decimal: ".",
	grouping: ",",
	minus: "-",
	last_group: 3,
	other_groups: 3,
	least_before: 1,
	date: "MMM d, y",
	time: "h:mm a",
	months: ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"],
	morning: "AM",
	afternoon: "PM",
}

on_clock : U8, [From0To23, From1To24, From1To12, From0To11] -> I64
on_clock = |hour, clock| {
	shown = match clock {
		From0To23 => hour
		From1To24 => if (hour == 0) 24 else hour
		From1To12 => if (hour % 12 == 0) 12 else hour % 12
		From0To11 => hour % 12
	}
	shown.to_i64()
}

iso_date : List(DatePart)
iso_date = [Year, Text("-"), PaddedMonth, Text("-"), PaddedDay]

iso_time : List(TimePart)
iso_time = [Hour(From0To23, Padded), Text(":"), Minute]

date_parts : Format.Conventions -> Try(List(DatePart), [Unknown])
date_parts = |{ date, months, .. }| {
	var $parts = []
	for piece in pieces(date) ? |_| Unknown {
		part = match piece {
			Literal(text) => Text(text)
			Letters("y") | Letters("yyyy") => Year
			Letters("yy") => ShortYear
			Letters("M") => Month
			Letters("MM") => PaddedMonth
			Letters("MMM") if months.len() == 12 => MonthName
			Letters("d") => Day
			Letters("dd") => PaddedDay
			_ => return Err(Unknown)
		}
		$parts = $parts.append(part)
	}
	if ($parts.is_empty()) Err(Unknown) else Ok($parts)
}

time_parts : Format.Conventions -> Try(List(TimePart), [Unknown])
time_parts = |{ time, .. }| {
	var $parts = []
	for piece in pieces(time) ? |_| Unknown {
		part = match piece {
			Literal(text) => Text(text)
			Letters("H") => Hour(From0To23, Plain)
			Letters("HH") => Hour(From0To23, Padded)
			Letters("k") => Hour(From1To24, Plain)
			Letters("kk") => Hour(From1To24, Padded)
			Letters("h") => Hour(From1To12, Plain)
			Letters("hh") => Hour(From1To12, Padded)
			Letters("K") => Hour(From0To11, Plain)
			Letters("KK") => Hour(From0To11, Padded)
			Letters("m") | Letters("mm") => Minute
			# `B` is the part of the day, such as the evening. Taiwan uses it, where morning
			# and afternoon read right, too.
			Letters("a") | Letters("B") => HalfDay
			_ => return Err(Unknown)
		}
		$parts = $parts.append(part)
	}
	if ($parts.is_empty()) Err(Unknown) else Ok($parts)
}

Piece : [Literal(Str), Letters(Str)]

## Split a Unicode date pattern into runs of one letter and the text between them. Text in
## quotes is not letters, and two quotes are one.
pieces : Str -> Try(List(Piece), [Unclosed])
pieces = |pattern| {
	bytes = pattern.to_utf8()
	var $found = []
	var $text = []
	var $quoted = Bool.False
	var $at = 0.U64
	while $at < bytes.len() {
		byte = bytes.get($at) ?? 0
		if byte == '\'' {
			if bytes.get($at + 1) == Ok('\'') {
				$text = $text.append(byte)
				$at = $at + 2
			} else {
				$quoted = !$quoted
				$at = $at + 1
			}
		} else if !$quoted and is_letter(byte) {
			if !$text.is_empty() {
				$found = $found.append(Literal(Str.from_utf8_lossy($text)))
				$text = []
			}
			start = $at
			while bytes.get($at) == Ok(byte) {
				$at = $at + 1
			}
			$found = $found.append(Letters(Str.from_utf8_lossy(bytes.sublist({ start, len: $at - start }))))
		} else {
			$text = $text.append(byte)
			$at = $at + 1
		}
	}
	if $quoted {
		return Err(Unclosed)
	}
	Ok(if ($text.is_empty()) $found else $found.append(Literal(Str.from_utf8_lossy($text))))
}

is_letter : U8 -> Bool
is_letter = |byte| (byte >= 'a' and byte <= 'z') or (byte >= 'A' and byte <= 'Z')

number : List(Str), Str, I64 -> Str
number = |digits, minus, n| {
	text = in_digits(digits, n.abs().to_str().to_utf8())
	if (n < 0) minus.concat(text) else text
}

padded : List(Str), I64 -> Str
padded = |digits, n| {
	text = n.to_str().to_utf8()
	in_digits(digits, if (n < 10) ['0'].concat(text) else text)
}

## Write ASCII digits in those of the region.
in_digits : List(Str), List(U8) -> Str
in_digits = |digits, text| if (digits.first() == Ok("0")) Str.from_utf8_lossy(text) else text.fold("", |out, digit| out.concat(digits.get((digit - '0').to_u64()) ?? ""))

grouped : List(U8), Format.Conventions -> Str
grouped = |digits, c| {
	count = digits.len()
	if c.last_group == 0 or c.grouping.is_empty() or count < c.last_group + c.least_before {
		return in_digits(c.digits, digits)
	}
	before = count - c.last_group
	first = if (before % c.other_groups == 0) c.other_groups else before % c.other_groups
	var $text = in_digits(c.digits, digits.take_first(first))
	var $at = first
	while $at < count {
		len = if ($at < before) c.other_groups else c.last_group
		$text = "${$text}${c.grouping}${in_digits(c.digits, digits.sublist({ start: $at, len }))}"
		$at = $at + len
	}
	$text
}

one_place : U64, Format.Conventions -> Str
one_place = |tenths, c| "${grouped((tenths // 10).to_str().to_utf8(), c)}${c.decimal}${in_digits(c.digits, (tenths % 10).to_str().to_utf8())}"

to_nearest : U64, U64 -> U64
to_nearest = |n, step| n // step + (if (n % step >= step - n % step) 1 else 0)

## Whether a number is negative, and its digits before and after the decimal separator.
rounded : Dec, U64 -> (Bool, List(U8), List(U8))
rounded = |value, places| {
	text = value.to_str().to_utf8()
	(negative, plain) = match text {
		['-', .. as rest] => (Bool.True, rest)
		_ => (Bool.False, text)
	}
	dot = plain.find_first_index(|byte| byte == '.') ?? plain.len()
	whole = plain.take_first(dot)
	after = plain.drop_first(dot + 1)
	filled = after.take_first(places).concat(List.repeat('0', places - after.len().min(places)))
	all = whole.concat(filled)
	up = (after.get(places) ?? '0') >= '5'
	digits = if (up) plus_one(all) else all
	split = digits.len() - places
	(negative, digits.take_first(split), digits.drop_first(split))
}

plus_one : List(U8) -> List(U8)
plus_one = |digits| match digits {
	[.. as rest, '9'] => plus_one(rest).append('0')
	[.. as rest, last] => rest.append(last + 1)
	[] => ['1']
}

without_last_zeros : List(U8) -> List(U8)
without_last_zeros = |digits| match digits {
	[.. as rest, '0'] => without_last_zeros(rest)
	_ => digits
}

german = Format.region({ ..american, decimal: ",", grouping: ".", date: "d. MMM y", time: "HH:mm" })

indian = Format.region({ ..american, other_groups: 2 })

polish = Format.region({ ..american, decimal: ",", grouping: "\u(a0)", least_before: 2 })

arabic = Format.region({ ..american, digits: ["٠", "١", "٢", "٣", "٤", "٥", "٦", "٧", "٨", "٩"], decimal: "٫", grouping: "٬", date: "dd/MM/y" })

may = GregorianDate.from_fields({ year: 2028, month: 5, day: 3 }) ?? crash "a day in the calendar"

at : U8, U8 -> ClockTime
at = |hour, minute| ClockTime.from_fields({ hour, minute, second: 0, microsecond: 0 }) ?? crash "a time of a day"

expect [Format.en_us, german, arabic].map(|r| Format.date(may, r)) == ["May 3, 2028", "3. May 2028", "٠٣/٠٥/٢٠٢٨"]

expect [at(0, 5), at(9, 0), at(12, 0), at(23, 59)].map(|clock| (Format.time(clock, Format.en_us), Format.time(clock, german))) == [("12:05 AM", "00:05"), ("9:00 AM", "09:00"), ("12:00 PM", "12:00"), ("11:59 PM", "23:59")]

## Quoted letters are text. A pattern with another letter, an open quote or a missing
## month name gives the form of ISO 8601.
expect {
	written = |date| Format.date(may, Format.region({ ..american, date }))
	["d 'de' MMM y", "y'年'M'月'd'日'", "d.MM.y 'o''clock'", "EEE d", "d 'de", ""].map(written) == ["3 de May 2028", "2028年5月3日", "3.05.2028 o'clock", "2028-05-03", "2028-05-03", "2028-05-03"]
		and Format.date(may, Format.region({ ..american, months: [] })) == "2028-05-03"
		and Format.time(at(14, 30), Format.region({ ..american, time: "h:mm z" })) == "14:30"
}

## Japan with a clock of 12 hours, and Taiwan.
expect {
	japanese = Format.region({ ..american, time: "aK:mm", morning: "午前", afternoon: "午後" })
	taiwanese = Format.region({ ..american, time: "Bh:mm", morning: "上午", afternoon: "下午" })
	from_1 = Format.region({ ..american, time: "k:mm" })
	times = [at(0, 5), at(12, 0), at(15, 5)]
	[japanese, taiwanese, from_1].map(|r| times.map(|clock| Format.time(clock, r)))
		== [["午前0:05", "午後0:00", "午後3:05"], ["上午12:05", "下午12:00", "下午3:05"], ["24:05", "12:00", "15:05"]]
}

expect [0.I64, -999, 1234, 1234567].map(|n| Format.integer(n, Format.en_us)) == ["0", "-999", "1,234", "1,234,567"]

expect Format.integer(1234567.U64, indian) == "12,34,567" and Format.integer(1234.U64, polish) == "1234" and Format.integer(12345.U64, polish) == "12\u(a0)345" and Format.integer(1234.U64, arabic) == "١٬٢٣٤" and Format.integer(-9_223_372_036_854_775_808.I64, german) == "-9.223.372.036.854.775.808"

expect [(1234.5, Exactly(2)), (0.005, Exactly(2)), (-0.004, Exactly(2)), (999.96, UpTo(1)), (0.5, UpTo(4)), (-2.5, Exactly(0)), (9.99, Exactly(1))].map(|(value, places)| Format.decimal(value, places, german)) == ["1.234,50", "0,01", "0,00", "1.000", "0,5", "-3", "10,0"]

expect [0, 999, 1_000, 999_949, 999_950, 1_567_890, 4_294_967_296, 18_446_744_073_709_551_615].map(|count| Format.bytes(count, Format.en_us)) == ["0 B", "999 B", "1.0 KB", "999.9 KB", "1.0 MB", "1.6 MB", "4.3 GB", "18,446,744.1 TB"]

expect Format.bytes(1_567_890, german) == "1,6 MB"
