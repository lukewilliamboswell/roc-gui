import Pack

## Whether the cost of an action grows as its specification declares, judged
## from its counts at three sizes. Counts repeat exactly, so the answer does
## not depend on the machine. Times are never judged.
##
## The method follows `observatory/queries/growth.sql` of roc-native-macos
## (e8f4e65, Copyright © 2026 Luke Boswell, UPL 1.0).
Growth := [].{

	Three : { small : U64, medium : U64, large : U64 }

	Declared : [Constant, Linear]

	Fit : [Holds, Exceeds(Str)]

	## Judge captures from their answers to the `growth` query. The error is a
	## sentence that says which captures it needs.
	read : List(List(List(Str))) -> Try({ tables : List(Pack.Table), grows : Bool }, Str)
	read = |captures| {
		runs = captures.map(|rows| rows.keep_oks(counted))
		first = match runs.first() {
			Ok([row, ..]) => row
			_ => return Err(three_needed)
		}
		is_kin = |rows| match rows {
			[row, ..] => row.spec == first.spec and row.digest == first.digest
			[] => Bool.False
		}
		sized = runs.map(|rows| { rows, size: rows.first().map_ok(|row| row.size) ?? 0 }).sort_with(|a, b| if (a.size < b.size) Before else if (a.size > b.size) After else Same)
		(small, medium, large) = match sized {
			[a, b, c] if runs.all(is_kin) and a.size < b.size and b.size < c.size => (a, b, c)
			_ => return Err(three_needed)
		}
		sizes = { small: small.size, medium: medium.size, large: large.size }
		# A run that ended early lacks the steps after its end, so ask every run.
		rows = [small, medium, large].map(|run| run.rows).join()
		places = rows.fold([], |seen, row| if (seen.any(|(place, _)| place == row.place)) seen else seen.append((row.place, row.declared)))
		problems = places.map(
			|(place, declared)| {
				of = |run| run.rows.keep_if(|row| row.place == place).map(|row| (row.counter, row.count))
				Growth.step({ declared, sizes, small: of(small), medium: of(medium), large: of(large) }).map(|message| "${place}: ${message}")
			},
		).join()
		at = |run, row| run.rows.find_first(|other| other.place == row.place and other.counter == row.counter).map_ok(|other| other.count.to_str()) ?? Pack.unknown
		finding = if (problems.is_empty()) [["every step grows as its specification declares"]] else problems.map(|problem| [problem])
		Ok({
			# Whether something grows faster than declared.
			grows: !problems.is_empty(),
			tables: [
				{ title: "The finding", note: "", columns: ["finding"], rows: finding },
				{
					title: "Counts at three sizes",
					note: "Each action is known by the line and the column of the step that asks for its growth.",
					columns: ["step", "declared", "counter", "at ${sizes.small.to_str()}", "at ${sizes.medium.to_str()}", "at ${sizes.large.to_str()}"],
					rows: small.rows.map(|row| [row.place, if (row.declared == Linear) "linear" else "constant", row.counter, row.count.to_str(), at(medium, row), at(large, row)]),
				},
			],
		})
	}

	## The problems of one action, from its counters at each size. A counter
	## that some run did not measure says nothing. An action without a
	## turn or an element drawn did nothing. The allocations that jobs hold
	## say how far the workers have come, not what the action cost.
	step : { declared : Declared, sizes : Three, small : List((Str, U64)), medium : List((Str, U64)), large : List((Str, U64)) } -> List(Str)
	step = |{ declared, sizes, small, medium, large }| {
		count = |counts, name| counts.find_first(|(known, _)| known == name).map_ok(|(_, n)| n)
		if [small, medium, large].any(|counts| (count(counts, "turns") ?? 0) == 0 and (count(counts, "frame-elements") ?? 0) == 0) {
			return ["the action before did nothing or was not reached at one of the sizes, so its cost can't be fitted"]
		}
		small.keep_if(|(counter, _)| counter != "job-allocations-open").keep_oks(
			|(counter, first)| {
				counts = { small: first, medium: count(medium, counter)?, large: count(large, counter)? }
				match Growth.fit({ counter, declared, sizes, counts }) {
					Exceeds(message) => Ok(message)
					Holds => Err(NotFound)
				}
			},
		)
	}

	## Fit one counter. The answer to a cost that grows too fast is a sentence.
	##
	## A constant cost fails when either step to a larger size raises it by
	## more than a power of 0.15 of the size. A linear cost is judged by what
	## each added item costs, so that a fixed part can't hide growth: the
	## items added last may cost a power of 0.15 more than those added first.
	## Allocated bytes may cost 0.35 more, because a buffer that grows doubles.
	fit : { counter : Str, declared : Declared, sizes : Three, counts : Three } -> Fit
	fit = |{ counter, declared, sizes, counts }| {
		least = floor(counter)
		first = raised(counts.small, counts.medium)
		second = raised(counts.medium, counts.large)
		(power, allowed) = match declared {
			Constant => {
				up = slope({ from: counts.small, to: counts.medium, least }, { from: sizes.small, to: sizes.medium })
				on = slope({ from: counts.medium, to: counts.large, least }, { from: sizes.medium, to: sizes.large })
				(if (up > on) up else on, 0.0)
			}
			Linear =>
				if second < least {
					(0.0, 1.0)
				} else {
					# Sizes stand for the middle of each step, on a logarithmic scale.
					per_first = at_least(first, least) / (sizes.medium - sizes.small).to_f64()
					per_second = second.to_f64() / (sizes.large - sizes.medium).to_f64()
					(1.0 + 2.0 * (ln(per_second) - ln(per_first)) / (ln(sizes.large.to_f64()) - ln(sizes.small.to_f64())), 1.0)
				}
		}
		slack = if (declared == Linear and counter == "allocated-bytes") 0.35 else 0.15
		if power <= allowed + slack {
			return Holds
		}
		saw = "${counts.small.to_str()}, ${counts.medium.to_str()} and ${counts.large.to_str()} at sizes ${sizes.small.to_str()}, ${sizes.medium.to_str()} and ${sizes.large.to_str()}"
		Exceeds(
			match declared {
				Constant => "expected ${counter} to stay constant, saw ${saw}, which grows as size^${two_places(power)}"
				Linear => "expected ${counter} to grow linearly, saw ${saw}, which grows as size^${two_places(power)}"
			},
		)
	}
}

three_needed : Str
three_needed = "Growth needs three captures of one specification that has (sizes …) and (expect-growth …), one of each size."

## A row of the `growth` query.
counted : List(Str) -> Try({ spec : Str, digest : Str, size : U64, place : Str, declared : Growth.Declared, counter : Str, count : U64 }, [Other])
counted = |row|
	match row {
		[spec, digest, size, line, column, declared, counter, count] => Ok({
			spec,
			digest,
			size: U64.from_str(size) ? |_| Other,
			place: "${line}:${column}",
			declared: if (declared == "linear") Linear else Constant,
			counter,
			count: U64.from_str(count) ? |_| Other,
		})
		_ => Err(Other)
	}

## The least change that says how a count grows. The slope between counts such
## as 1 and 2 means nothing, and allocations come in steps of whole buffers.
floor : Str -> U64
floor = |counter|
	match counter {
		"allocated-bytes" | "command-bytes" => 192
		_ => 8
	}

raised : U64, U64 -> U64
raised = |from, to| if (to > from) to - from else 0

at_least : U64, U64 -> F64
at_least = |count, least| (if (count > least) count else least).to_f64()

slope = |count, size|
	if raised(count.from, count.to) < count.least {
		0.0
	} else {
		(ln(at_least(count.to, count.least)) - ln(at_least(count.from, count.least))) / (ln(size.to.to_f64()) - ln(size.from.to_f64()))
	}

## The natural logarithm of a number above zero. The builtins have none.
ln : F64 -> F64
ln = |x| {
	var $m = x
	var $halvings = 0.0
	while $m >= 1.4142135623730951 {
		$m = $m / 2.0
		$halvings = $halvings + 1.0
	}
	while $m < 0.7071067811865476 {
		$m = $m * 2.0
		$halvings = $halvings - 1.0
	}
	u = ($m - 1.0) / ($m + 1.0)
	u2 = u * u
	$halvings * 0.6931471805599453 + 2.0 * u * (1.0 + u2 * (1.0 / 3.0 + u2 * (1.0 / 5.0 + u2 * (1.0 / 7.0 + u2 / 9.0))))
}

two_places : F64 -> Str
two_places = |x| {
	hundredths = (x * 100.0 + 0.5).to_u64_wrap()
	rest = hundredths % 100
	"${(hundredths // 100).to_str()}.${if (rest < 10) "0" else ""}${rest.to_str()}"
}

# ------------------------------------------------------------------- tests

sizes = { small: 10, medium: 100, large: 1000 }

# What jobs hold is not the cost of an action, and the threads they use are.
expect {
	of = |counter, count| [("turns", 1), (counter, count)]
	grows = |counter| !Growth.step({ declared: Constant, sizes, small: of(counter, 10), medium: of(counter, 100), large: of(counter, 1000) }).is_empty()
	grows("job-threads") and !grows("job-allocations-open")
}

fits = |declared, small, medium, large| Growth.fit({ counter: "commands", declared, sizes, counts: { small, medium, large } })

expect fits(Constant, 5, 5, 5) == Holds

# Too little to say anything.
expect fits(Constant, 1, 2, 4) == Holds

expect fits(Constant, 40, 40, 400) == Exceeds("expected commands to stay constant, saw 40, 40 and 400 at sizes 10, 100 and 1000, which grows as size^1.00")

# A count that falls does not grow.
expect fits(Constant, 400, 40, 40) == Holds

expect fits(Linear, 20, 200, 2000) == Holds

# A large fixed part does not hide the square.
expect fits(Linear, 50_100, 60_000, 1_050_000) == Exceeds("expected commands to grow linearly, saw 50100, 60000 and 1050000 at sizes 10, 100 and 1000, which grows as size^2.00")

expect fits(Linear, 1_020, 1_200, 3_000) == Holds

# It fills the window and then stays.
expect fits(Linear, 20, 60, 60) == Holds

expect fits(Linear, 100, 10_000, 1_000_000) != Holds

# A list's buffer doubled between the last two sizes.
expect Growth.fit({ counter: "allocated-bytes", declared: Linear, sizes: { small: 10, medium: 40, large: 160 }, counts: { small: 15_386, medium: 19_290, large: 40_026 } }) == Holds

expect Growth.step({ declared: Constant, sizes, small: [("turns", 1), ("commands", 2)], medium: [("turns", 1), ("commands", 2)], large: [("turns", 0), ("commands", 0)] }).len() == 1

# What one run did not measure is not judged.
expect Growth.step({ declared: Constant, sizes, small: [("turns", 1), ("allocations", 9)], medium: [("turns", 1)], large: [("turns", 1), ("allocations", 900)] }) == []

drew = |n| [("turns", 0), ("frame-elements", n)]

# A scroll costs what it draws, though it asks nothing of the application.
expect Growth.step({ declared: Linear, sizes, small: drew(20), medium: drew(200), large: drew(2000) }) == []

expect Growth.step({ declared: Constant, sizes, small: drew(20), medium: drew(200), large: drew(2000) }).len() == 1

expect Growth.step({ declared: Constant, sizes, small: drew(20), medium: drew(0), large: drew(20) }).len() == 1

run_at = |size, turns, commands| [["s", "d", size, "4", "5", "constant", "turns", turns], ["s", "d", size, "4", "5", "constant", "commands", commands]]

# Captures come in any order.
expect {
	read = Growth.read([run_at("1000", "1", "900"), run_at("10", "1", "9"), run_at("100", "1", "90")])
	read.map_ok(|{ tables, grows }| (tables.map(|table| (table.rows.last(), table.rows.len())).last(), grows)) == Ok((Ok((Ok(["4:5", "constant", "commands", "9", "90", "900"]), 2)), Bool.True))
}

expect Growth.read([run_at("10", "1", "9"), run_at("10", "1", "9"), run_at("100", "1", "90")]).is_err()

expect Growth.read([]).is_err()

# A step that the smallest run did not reach is not passed over.
expect {
	later = |size| run_at(size, "1", "9").concat([["s", "d", size, "9", "5", "constant", "turns", "1"]])
	read = Growth.read([run_at("10", "1", "9"), later("100"), later("1000")]) ?? crash "three sizes"
	read.grows and read.tables.first()?.rows.first()?.first()?.starts_with("9:5: ")
}
