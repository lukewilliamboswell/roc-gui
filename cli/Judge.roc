import Sexp
import Spec

## What a run showed, against what its specification expects. Pure: it reads
## the host's standard output, which `crates/host/src/drive.rs` writes.
##
## The host prints `@LINE verb` for each step that has something to say and
## then its answer, each line after a `|`. It ends with `@done`. A step that
## can't be carried out prints `@LINE failed`, one that can't be used
## `@LINE unusable`, and one in which the application broke `@LINE stopped`,
## each with the reason. `@0 lacking` says that the application lists a grant that
## this system does not offer, so nothing ran.
Judge := [].{

	Run : { seen : List({ line : U64, verb : Str, lines : List(Str) }), done : Bool }

	## `Failed` is an expectation or an action that did not hold. `Unusable`
	## is a specification that this host can't run.
	Verdict : [Passed, Skipped(Str), Failed(List(Sexp.Problem)), Unusable(List(Sexp.Problem)), Unfinished(List(Sexp.Problem))]

	read : Str -> Run
	read = |printed| {
		var $seen = []
		var $done = Bool.False
		for line in printed.split_on("\n") {
			if line == "@done" {
				$done = Bool.True
			} else if line.starts_with("@") {
				match line.drop_prefix("@").split_first(" ") {
					Ok({ before, after }) => {
						$seen = $seen.append({ line: U64.from_str(before) ?? 0, verb: after, lines: [] })
					}
					Err(_) => {}
				}
			} else if line.starts_with("|") {
				match $seen {
					[.. as before, last] => {
						$seen = before.append({ ..last, lines: last.lines.append(line.drop_prefix("|")) })
					}
					[] => {}
				}
			}
		}
		{ seen: $seen, done: $done }
	}

	judge : Spec.Lowered, Run -> Verdict
	judge = |{ lines, .. }, run| {
		# Where the application stopped, if the host could still say it.
		halted = run.seen.any(|entry| entry.verb == "stopped")
		stops = |verb| run.seen.keep_if(|entry| entry.verb == verb).map(
			|entry| {
				pos = match lines.find_first(|given| given.line == entry.line) {
					Ok({ step, .. }) => step.pos
					Err(_) => { line: 1, column: 1 }
				}
				{ pos, message: with_nearest(reason(entry.lines), entry.lines) }
			},
		)
		match run.seen.find_first(|entry| entry.verb == "lacking") {
			Ok(entry) => return Skipped(reason(entry.lines))
			Err(_) => {}
		}
		unusable = stops("unusable")
		if !unusable.is_empty() {
			return Unusable(unusable)
		}
		unmet = lines.keep_oks(
			|{ line, step }| match run.seen.find_first(|entry| entry.line == line and !["failed", "stopped"].contains(entry.verb)) {
				Ok(entry) => match met(step.op, entry.lines) {
					Ok({}) => Err(Met)
					Err(message) => Ok({ pos: step.pos, message })
				}
				# The run stopped before this step, and says where.
				Err(_) if !run.done or !is_answered(step.op) => Err(NotReached)
				Err(_) => Ok({ pos: step.pos, message: "the host says nothing of this step, so it was not checked" })
			},
		)
		stopped = stops("failed")
		problems = unmet.concat(stopped).concat(stops("stopped"))
		if halted or (!run.done and stopped.is_empty()) {
			Unfinished(problems)
		} else if problems.is_empty() {
			Passed
		} else {
			Failed(problems)
		}
	}

	## The specification with each tree that differs replaced by the one the
	## run showed, an element to a line.
	update : Str, Spec.Lowered, Run -> Str
	update = |source, { lines, .. }, run| {
		edits = lines.keep_oks(
			|{ line, step }| match step.op {
				ExpectTree(_, want) => {
					entry = run.seen.find_first(|given| given.line == line and given.verb == "tree") ? |_| Same
					if met(step.op, entry.lines).is_ok() and !is_blank(step.op) {
						return Err(Same)
					}
					if reason(entry.lines).starts_with("count ") {
						return Err(Same)
					}
					{ start, end } = Sexp.extent(source, Sexp.pos_of(want)) ? |_| Same
					pad = Str.repeat(" ", Sexp.pos_of(want).column - 1)
					Ok({ start, end, text: Str.join_with(entry.lines, "\n${pad}") })
				}
				_ => Err(Same)
			},
		)
		bytes = source.to_utf8()
		var $out = []
		var $at = 0.U64
		for { start, end, text } in edits {
			$out = $out.concat(bytes.sublist({ start: $at, len: start - $at })).concat(text.to_utf8())
			$at = end
		}
		Str.from_utf8_lossy($out.concat(bytes.drop_first($at)))
	}

	## The counters that a `work` step printed.
	counts : List(Str) -> List((Str, U64))
	counts = |lines| lines.keep_oks(
		|line| match line.split_on(" ") {
			[name, count] => U64.from_str(count).map_ok(|n| (name, n)).map_err(|_| Other)
			_ => Err(Other)
		},
	)

	located : Str, Sexp.Problem -> Str
	located = |file, { pos, message }| "${file}:${pos.line.to_str()}:${pos.column.to_str()}: ${message}"
}

is_blank : Spec.Op -> Bool
is_blank = |op|
	match op {
		ExpectTree(_, Sym("_", _)) => Bool.True
		_ => Bool.False
	}

## Whether the host says something when it did this step.
is_answered : Spec.Op -> Bool
is_answered = |op|
	match op {
		ExpectFile(_, _) | ExpectRequest(_, _) | ExpectClipboard(_) | ExpectOpened(_) | ExpectVisible(_) | ExpectAbsent(_) | ExpectCount(_, _) | ExpectText(_, _) | ExpectValue(_, _) | ExpectExpanded(_, _) | ExpectDisabled(_, _) | ExpectFocused(_) | ExpectTree(_, _) | ExpectQuery(_, _) | ExpectWork(_) => Bool.True
		_ => Bool.False
	}

reason : List(Str) -> Str
reason = |lines| unescape(lines.first() ?? "")

unescape : Str -> Str
unescape = |text| {
	# A stand-in keeps an escaped backslash apart from the other escapes.
	mark = "\u(1)"
	text.replace_each("\\\\", mark).replace_each("\\t", "\t").replace_each("\\n", "\n").replace_each(mark, "\\")
}

## The values that follow `key` at the start of a line.
values : List(Str), Str -> List(Str)
values = |lines, key| lines.keep_if(|line| line.starts_with("${key} ")).map(|line| unescape(line.drop_prefix("${key} ")))

value : List(Str), Str -> Str
value = |lines, key| values(lines, key).first() ?? ""

## What an element is set to, or that it has no value at all.
value_of : List(Str) -> Str
value_of = |lines|
	match values(lines, "value") {
		[one, ..] => Sexp.quote(one)
		[] => "none"
	}

with_nearest : Str, List(Str) -> Str
with_nearest = |message, lines| {
	near = Sexp.nearest(value(lines, "wanted"), values(lines, "candidate"))
	if (near.is_empty()) message else "${message}; the nearest are ${Str.join_with(near.map(Sexp.quote), ", ")}"
}

met : Spec.Op, List(Str) -> Try({}, Str)
met = |op, lines| {
	count = U64.from_str(value(lines, "count")) ?? 0
	one = |at|
		if count == 1 {
			Ok({})
		} else {
			Err(with_nearest("expected one ${Spec.show_loc(at)}, saw ${if (count == 0) "none" else count.to_str()}", lines))
		}
	property = |at, key, want, message| {
		one(at)?
		if (values(lines, key).first() == Ok(want)) Ok({}) else Err("expected ${Spec.show_loc(at)} ${message}")
	}
	outside = |what, want|
		match values(lines, "text") {
			[saw, ..] => if (saw == want) Ok({}) else Err("expected ${what} to be ${Sexp.quote(want)}, saw ${Sexp.quote(saw)}")
			[] => Err("expected ${what} to be ${Sexp.quote(want)}, but there is none")
		}
	match op {
		ExpectFile(path, want) => outside("the text of ${Sexp.quote(path)}", want)
		ExpectRequest(line, { headers, body }) => {
			head = headers.map(|(name, text)| "\n${name}: ${text}")
			outside("the last request", "${line}${Str.join_with(head, "")}\n\n${body}")
		}
		ExpectClipboard(want) => outside("the clipboard", want)
		ExpectOpened(want) => outside("what was opened last", want)
		ExpectVisible(at) => property(at, "shown", "true", "to be visible, but it is out of sight")
		ExpectAbsent(at) => if (count == 0) Ok({}) else Err("expected no ${Spec.show_loc(at)}, saw ${count.to_str()}")
		ExpectCount(at, want) => if (count == want) Ok({}) else Err(with_nearest("expected ${want.to_str()} of ${Spec.show_loc(at)}, saw ${count.to_str()}", if (count == 0) lines else []))
		ExpectText(at, want) => property(at, "text", want, "to show ${Sexp.quote(want)}, saw ${Sexp.quote(value(lines, "text"))}")
		ExpectValue(at, want) => property(at, "value", want, "to have the value ${Sexp.quote(want)}, but it has ${value_of(lines)}")
		ExpectExpanded(at, want) => property(at, "expanded", if (want) "true" else "false", if (want) "to be open, but it is not" else "to be closed, but it is not")
		ExpectDisabled(at, want) => property(at, "enabled", if (want) "false" else "true", if (want) "to be disabled, but it can be used" else "to be usable, but it is disabled")
		ExpectFocused(at) => property(at, "focused", "true", "to have the keyboard focus, but it does not")
		ExpectTree(at, want) => {
			if reason(lines).starts_with("count ") {
				return one(at)
			}
			got = Sexp.read(Str.join_with(lines, "\n")) ? |_| "the host printed a tree that can't be read"
			Sexp.matches(want, got).map_err(|message| "${message} (to accept what it shows now, run the test with --update)")
		}
		ExpectQuery(at, { texts, least, .. }) => {
			if reason(lines).starts_with("count ") {
				return one(at)
			}
			got = Sexp.read(Str.join_with(lines, "\n")) ? |_| "the host printed a tree that can't be read"
			answers(texts, shown_texts(got), least)
		}
		ExpectWork(rules) => {
			broken = rules.keep_if(
				|{ counter, bound, count: limit }| {
					saw = value(lines, counter)
					match U64.from_str(saw) {
						Ok(n) => !(
							match bound {
								AtMost => n <= limit
								Exactly => n == limit
								AtLeast => n >= limit
							}
						)
						# What was not measured can't meet a bound.
						Err(_) => Bool.True
					}
				},
			)
			if broken.is_empty() {
				return Ok({})
			}
			told = broken.map(
				|given| {
					saw = value(lines, given.counter)
					"expected ${Spec.show_rule(given)}, saw ${if (saw.is_empty()) "no measurement" else saw}"
				},
			)
			Err("${Str.join_with(told, ", ")} (the step before did ${Str.join_with(lines, ", ")})")
		}
		_ => Ok({})
	}
}

## The texts in a tree, without the values of its attributes.
shown_texts : Sexp -> List(Str)
shown_texts = |tree|
	match tree {
		Text(text, _) => [text]
		Form(items, _) => {
			var $texts = []
			var $value = Bool.False
			for item in items.drop_first(1) {
				is_key = match item {
					Sym(word, _) => word.starts_with(":")
					_ => Bool.False
				}
				if !$value and !is_key {
					$texts = $texts.concat(shown_texts(item))
				}
				$value = is_key
			}
			$texts
		}
		_ => []
	}

## Whether an element shows what a query answers. With `Part` it shows at least
## so many texts, which follow each other in the answer without a gap.
answers : List(Str), List(Str), [Whole, Part(U64)] -> Try({}, Str)
answers = |want, saw, least| {
	agreed = |start| List.map2(want.drop_first(start), saw, |a, b| a == b).fold({ on: Bool.True, count: 0.U64 }, |state, same| if (state.on and same) { ..state, count: state.count + 1 } else { ..state, on: Bool.False }).count
	starts = match least {
		Whole => [0]
		Part(_) => want.map_with_index(|text, at| (text, at)).keep_if(|(text, _)| Ok(text) == saw.first()).map(|(_, at)| at)
	}
	best = starts.fold(
		{ start: 0, count: 0.U64 },
		|found, start| {
			count = agreed(start)
			if (count > found.count) { start, count } else found
		},
	)
	told = |found| match found {
		Ok(text) => Sexp.quote(text)
		Err(_) => "nothing more"
	}
	few = match least {
		Whole => saw.len() < want.len() and best.count == saw.len()
		Part(least_texts) => saw.len() < least_texts
	}
	if best.count < saw.len() {
		Err("the query answers ${told(want.get(best.start + best.count))} where the element shows ${told(saw.get(best.count))}, after ${best.count.to_str()} texts that agree")
	} else if few {
		Err("the element shows ${saw.len().to_str()} texts of the ${want.len().to_str()} that the query answers; the next is ${told(want.get(best.start + best.count))}")
	} else {
		Ok({})
	}
}

# ------------------------------------------------------------------- tests

expect shown_texts(Sexp.read("(list :label \"T\" :on window (row (text \"a\") (button :label b :on click \"c\")))") ?? crash "read") == ["a", "c"]
expect answers(["a", "b"], ["a", "b"], Whole) == Ok({})
expect answers(["a", "b"], ["a"], Whole).is_err()
expect answers(["a", "b"], ["a", "c"], Whole).is_err()
expect answers(["a", "b"], [], Whole).is_err()
expect answers(["a", "b", "a", "c", "d"], ["a", "c"], Part(2)) == Ok({})
expect answers(["a", "b", "c"], ["a", "c"], Part(1)).is_err()
expect answers(["a", "b", "c"], ["b"], Part(2)).is_err()
expect answers(["a"], [], Part(1)).is_err()

## The problems of one step, when the host answers `lines` to it.
told : Str, List(Str) -> List(Str)
told = |given, lines| {
	parsed = Spec.parse("(test \"t\" (steps ${given}))") ?? crash "the test's own specification"
	spec = Spec.lower(parsed, { file: "t", size: Whole, shots: "", home: "", kept: [] })
	printed = Str.join_with(["@3 answer"].concat(lines.map(|line| "|${line}")).append("@done"), "\n")
	match Judge.judge(spec, Judge.read(printed)) {
		Passed => []
		Failed(problems) => problems.map(|problem| problem.message)
		_ => ["another verdict"]
	}
}

found = ["count 1", "text Save\\tas", "enabled true", "shown true", "focused false"]

expect told("(expect-visible (button \"Save\"))", found) == []
expect told("(expect-text (button \"Save\") \"Save\\tas\")", found) == []
expect told("(expect-text (button) \"Go\")", found) == ["expected (button) to show \"Go\", saw \"Save\\tas\""]
expect told("(expect-value (textbox) \"a\")", found.append("value a")) == []
expect told("(expect-value (textbox) \"b\")", found.append("value a")) == ["expected (textbox) to have the value \"b\", but it has \"a\""]
expect told("(expect-value (textbox) \"\")", found) == ["expected (textbox) to have the value \"\", but it has none"]
expect told("(expect-expanded (select) true)", found.append("expanded false")) == ["expected (select) to be open, but it is not"]
expect told("(expect-disabled (button) true)", found) == ["expected (button) to be disabled, but it can be used"]
expect told("(expect-absent (button \"Save\"))", found) == ["expected no (button \"Save\"), saw 1"]
expect told("(expect-visible (button \"Svae\"))", ["count 0", "wanted Svae", "candidate Open", "candidate Save"]) == ["expected one (button \"Svae\"), saw none; the nearest are \"Save\", \"Open\""]
expect told("(expect-work (turns = 1) (commands <= 4) (allocations <= 9))", ["turns 1", "commands 5"]) == ["expected commands <= 4, saw 5, expected allocations <= 9, saw no measurement (the step before did turns 1, commands 5)"]
expect told("(expect-clipboard \"a\")", ["text a"]) == []
expect told("(expect-request \"PUT http://a.test/\" :headers ((\"A\" \"b\")) :body \"c\")", ["text PUT http://a.test/\\nA: b\\n\\nc"]) == []
expect told("(expect-file \"n\" \"a\")", ["text b"]) == ["expected the text of \"n\" to be \"a\", saw \"b\""]
expect told("(expect-opened \"a\")", ["nothing"]) == ["expected what was opened last to be \"a\", but there is none"]
expect told("(expect-dump (window (text \"1\")))", ["(window", "  (text \"2\"))"]).first().map_ok(|message| message.starts_with("at window/text#1: expected \"1\", saw \"2\"")) == Ok(Bool.True)

## An action that could not be done is a failure at its own place, and the
## steps after it are not judged.
expect {
	parsed = Spec.parse("(test \"t\" (steps (click (button \"a\")) (expect-visible (button \"b\"))))") ?? crash "parse"
	spec = Spec.lower(parsed, { file: "t", size: Whole, shots: "", home: "", kept: [] })
	judged = |printed| Judge.judge(spec, Judge.read(printed))
	judged("@3 failed\n|no (button \"a\")\n") == Failed([{ pos: { line: 1, column: 18 }, message: "no (button \"a\")" }])
		and judged("@3 unusable\n|there is no role \"button\"\n") == Unusable([{ pos: { line: 1, column: 18 }, message: "there is no role \"button\"" }])
		and judged("") == Unfinished([])
}

## `--update` writes a tree where one was asked for, and leaves one that
## matches as it was written.
expect {
	source = "(test \"t\"\n  (steps\n    (expect-dump _) ; first\n    (expect-tree (row) (row _))))"
	parsed = Spec.parse(source) ?? crash "parse"
	spec = Spec.lower(parsed, { file: "t", size: Whole, shots: "", home: "", kept: [] })
	run = Judge.read("@3 tree\n|(window\n|  (text \"é\"))\n@4 tree\n|(row 1)\n@done\n")
	Judge.update(source, spec, run) == "(test \"t\"\n  (steps\n    (expect-dump (window\n                   (text \"é\"))) ; first\n    (expect-tree (row) (row _))))"
}

## An atom ends where it ends, not where the list around it does.
expect {
	source = "(test \"t\" (steps (expect-dump _ ; all\n )))"
	parsed = Spec.parse(source) ?? crash "parse"
	spec = Spec.lower(parsed, { file: "t", size: Whole, shots: "", home: "", kept: [] })
	Judge.update(source, spec, Judge.read("@3 tree\n|(window)\n@done\n")) == "(test \"t\" (steps (expect-dump (window) ; all\n )))"
}

## A run that says it is done has answered each expectation. An action needs no
## answer.
expect {
	parsed = Spec.parse("(test \"t\" (steps (click (button \"a\")) (expect-absent (button \"b\"))))") ?? crash "parse"
	spec = Spec.lower(parsed, { file: "t", size: Whole, shots: "", home: "", kept: [] })
	judged = |printed| Judge.judge(spec, Judge.read(printed))
	judged("@4 find\n|count 0\n@done\n") == Passed
		and judged("@done\n") == Failed([{ pos: { line: 1, column: 39 }, message: "the host says nothing of this step, so it was not checked" }])
}

expect
	match Judge.judge({ lines: [], input: "" }, Judge.read("@0 lacking\n|the application lists Grants.cmd, which this system does not offer\n")) {
		Skipped(why) => why == "the application lists Grants.cmd, which this system does not offer"
		_ => Bool.False
	}
