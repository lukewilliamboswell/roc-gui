## S-expressions: the notation of a specification and of the element tree that
## it compares. Pure, so everything here is tested without an application.
##
## The reader and the comparison come from `cli/Spec.roc` of roc-native-macos
## (e8f4e65, Copyright © 2026 Luke Boswell, UPL 1.0).
Sexp := [Sym(Str, Pos), Text(Str, Pos), Int(I64, Pos), Form(List(Sexp), Pos)].{

	## A source position, from 1.
	Pos : { line : U64, column : U64 }

	## What is wrong, and where.
	Problem : { pos : Pos, message : Str }

	## Read text that holds exactly one expression.
	read : Str -> Try(Sexp, Problem)
	read = |text| {
		r0 = skip_trivia({ bytes: text.to_utf8(), at: 0, line: 1, column: 1 })
		if r0.at >= r0.bytes.len() {
			return Err({ pos: here(r0), message: "there is nothing here to read" })
		}
		(sexp, r1) = read_expr(r0, 0)?
		r2 = skip_trivia(r1)
		if r2.at < r2.bytes.len() {
			return Err({ pos: here(r2), message: "only one form belongs here" })
		}
		Ok(sexp)
	}

	## The first byte of the expression at a position, and the one after its last.
	extent : Str, Pos -> Try({ start : U64, end : U64 }, Problem)
	extent = |text, pos| {
		var $r = { bytes: text.to_utf8(), at: 0, line: 1, column: 1 }
		while here($r) != pos {
			if $r.at >= $r.bytes.len() {
				return Err({ pos, message: "there is nothing here to read" })
			}
			$r = advance($r)
		}
		(_, after) = read_expr($r, 0)?
		Ok({ start: $r.at, end: after.at })
	}

	pos_of : Sexp -> Pos
	pos_of = |sexp|
		match sexp {
			Sym(_, pos) => pos
			Text(_, pos) => pos
			Int(_, pos) => pos
			Form(_, pos) => pos
		}

	## As canonical text on one line.
	render : Sexp -> Str
	render = |sexp|
		match sexp {
			Sym(word, _) => word
			Text(text, _) => quote(text)
			Int(n, _) => n.to_str()
			Form(items, _) => "(${Str.join_with(items.map(Sexp.render), " ")})"
		}

	quote : Str -> Str
	quote = |text| "\"${text.replace_each("\\", "\\\\").replace_each("\"", "\\\"").replace_each("\n", "\\n").replace_each("\t", "\\t").replace_each("\r", "\\r")}\""

	## Whether `got` matches `want`, item by item. `_` matches anything. The
	## message names the first difference by its path, such as
	## `window/row#3/button#2`, which counts among its parent's elements from 1.
	matches : Sexp, Sexp -> Try({}, Str)
	matches = |want, got| compare(want, got, [head_of(got)])

	## The up to three candidates that are most like `want`.
	nearest : Str, List(Str) -> List(Str)
	nearest = |want, candidates| {
		w = want.to_utf8()
		candidates
			.map(|text| { text, far: distance(w, text.to_utf8()) })
			.sort_with(|a, b| if (a.far < b.far) Before else if (a.far > b.far) After else Same)
			.take_first(3)
			.map(|entry| entry.text)
	}
}

# ------------------------------------------------------------------ reader

R : { bytes : List(U8), at : U64, line : U64, column : U64 }

## A limit on nesting keeps stack use bounded.
max_depth : U64
max_depth = 128

here : R -> Sexp.Pos
here = |r| { line: r.line, column: r.column }

peek : R -> Try(U8, [End])
peek = |r| r.bytes.get(r.at).map_err(|_| End)

advance : R -> R
advance = |r|
	match r.bytes.get(r.at) {
		Ok('\n') => { ..r, at: r.at + 1, line: r.line + 1, column: 1 }
		# A column counts characters, so later bytes of one do not count.
		Ok(b) if b >= 0x80 and b < 0xC0 => { ..r, at: r.at + 1 }
		_ => { ..r, at: r.at + 1, column: r.column + 1 }
	}

skip_trivia : R -> R
skip_trivia = |r0| {
	var $r = r0
	var $comment = Bool.False
	while $r.at < $r.bytes.len() {
		b = peek($r) ?? 0
		if $comment {
			if b == '\n' {
				$comment = Bool.False
			}
		} else if b == ';' {
			$comment = Bool.True
		} else if !(b == ' ' or b == '\t' or b == '\r' or b == '\n') {
			return $r
		}
		$r = advance($r)
	}
	$r
}

read_expr : R, U64 -> Try((Sexp, R), Sexp.Problem)
read_expr = |r0, depth| {
	r = skip_trivia(r0)
	match peek(r) {
		Err(End) => Err({ pos: here(r), message: "the file ends too soon" })
		Ok('(') if depth == max_depth => Err({ pos: here(r), message: "lists may nest at most ${max_depth.to_str()} levels" })
		Ok('(') => read_list(r, depth + 1)
		Ok(')') => Err({ pos: here(r), message: "this closing parenthesis closes nothing" })
		Ok('"') => read_text(r)
		Ok(_) => read_atom(r)
	}
}

read_list : R, U64 -> Try((Sexp, R), Sexp.Problem)
read_list = |r0, depth| {
	start = here(r0)
	var $r = skip_trivia(advance(r0))
	var $items = []
	while peek($r) != Ok(')') {
		if $r.at >= $r.bytes.len() {
			return Err({ pos: start, message: "this list is never closed" })
		}
		(item, next) = read_expr($r, depth)?
		$items = $items.append(item)
		$r = skip_trivia(next)
	}
	next = advance($r)
	Ok((Form($items, start), next))
}

read_text : R -> Try((Sexp, R), Sexp.Problem)
read_text = |r0| {
	start = here(r0)
	var $r = advance(r0)
	var $out = []
	while $r.at < $r.bytes.len() {
		b = peek($r) ?? 0
		if b == '"' {
			text = Str.from_utf8($out) ? |_| { pos: start, message: "this string is not UTF-8" }
			return Ok((Text(text, start), advance($r)))
		} else if b == '\n' or b == '\r' {
			return Err({ pos: start, message: "a string can't hold a line break, so write \\n" })
		} else if b == '\\' {
			at = here($r)
			$r = advance($r)
			decoded = match peek($r) {
				Ok('n') => '\n'
				Ok('t') => '\t'
				Ok('r') => '\r'
				Ok('"') => '"'
				Ok('\\') => '\\'
				_ => return Err({ pos: at, message: "a string knows the escapes \\n, \\t, \\r, \\\" and \\\\" })
			}
			$out = $out.append(decoded)
			$r = advance($r)
		} else {
			$out = $out.append(b)
			$r = advance($r)
		}
	}
	Err({ pos: start, message: "this string is never closed" })
}

is_delimiter : U8 -> Bool
is_delimiter = |b| b == ' ' or b == '\t' or b == '\r' or b == '\n' or b == '(' or b == ')' or b == '"' or b == ';'

read_atom : R -> Try((Sexp, R), Sexp.Problem)
read_atom = |r0| {
	start = here(r0)
	var $r = r0
	while $r.at < $r.bytes.len() and !is_delimiter(peek($r) ?? ' ') {
		$r = advance($r)
	}
	text = Str.from_utf8($r.bytes.sublist({ start: r0.at, len: $r.at - r0.at })) ? |_| { pos: start, message: "this word is not UTF-8" }
	atom = match I64.from_str(text) {
		Ok(n) => Int(n, start)
		Err(_) => Sym(text, start)
	}
	Ok((atom, $r))
}

# -------------------------------------------------------------- comparison

compare : Sexp, Sexp, List(Str) -> Try({}, Str)
compare = |want, got, trail| {
	at = Str.join_with(trail, "/")
	match (want, got) {
		(Sym("_", _), _) => Ok({})
		(Form(wants, _), Form(gots, _)) => {
			if wants.len() != gots.len() or head_of(want) != head_of(got) {
				return Err("at ${at}: expected ${render_short(want)}, saw ${render_short(got)}")
			}
			var $child = 0.U64
			var $name = ""
			for (w, g) in List.map2(wants, gots, |a, b| (a, b)) {
				match g {
					Form(_, _) => {
						$child = $child + 1
						compare(w, g, trail.append("${head_of(g)}#${$child.to_str()}"))?
					}
					_ =>
						if !same_atom(w, g) {
							of = if ($name.is_empty()) "" else " in ${$name}"
							return Err("at ${at}${of}: expected ${Sexp.render(w)}, saw ${Sexp.render(g)}")
						}
				}
				$name = match w {
					Sym(word, _) if word.starts_with(":") => word
					_ => ""
				}
			}
			Ok({})
		}
		_ => if (same_atom(want, got)) Ok({}) else Err("at ${at}: expected ${Sexp.render(want)}, saw ${Sexp.render(got)}")
	}
}

## A list's first word, or nothing.
head_of : Sexp -> Str
head_of = |sexp|
	match sexp {
		Form([Sym(head, _), ..], _) => head
		_ => ""
	}

same_atom : Sexp, Sexp -> Bool
same_atom = |a, b|
	match (a, b) {
		(Sym("_", _), _) => Bool.True
		(Sym(x, _), Sym(y, _)) => x == y
		(Text(x, _), Text(y, _)) => x == y
		(Int(x, _), Int(y, _)) => x == y
		_ => Bool.False
	}

## An element without what it holds, for a message.
render_short : Sexp -> Str
render_short = |sexp|
	match sexp {
		Form(items, _) => {
			atoms = items.keep_if(
				|item| match item {
					Form(_, _) => Bool.False
					_ => Bool.True
				},
			)
			held = items.len() - atoms.len()
			"(${Str.join_with(atoms.map(Sexp.render), " ")}${if (held > 0) " …${held.to_str()} inside" else ""})"
		}
		other => Sexp.render(other)
	}

## The edit distance between two byte strings.
distance : List(U8), List(U8) -> U64
distance = |a, b| {
	least = |x, y| if (x < y) x else y
	var $row = List.repeat(0.U64, b.len() + 1).map_with_index(|_, i| i)
	var $i = 0.U64
	for x in a {
		$i = $i + 1
		var $next = [$i]
		var $j = 0.U64
		for y in b {
			$j = $j + 1
			change = ($row.get($j - 1) ?? 0) + (if (x == y) 0 else 1)
			$next = $next.append(least(change, least(($row.get($j) ?? 0) + 1, ($next.get($j - 1) ?? 0) + 1)))
		}
		$row = $next
	}
	$row.last() ?? 0
}

rendered : Str -> Try(Str, Sexp.Problem)
rendered = |text| Sexp.read(text).map_ok(Sexp.render)

expect rendered(" (a \"b\\n\" -3 ; note\n (c)) ") == Ok("(a \"b\\n\" -3 (c))")
expect rendered("(a") == Err({ pos: { line: 1, column: 1 }, message: "this list is never closed" })
expect rendered("\n  )").map_err(|problem| problem.pos) == Err({ line: 2, column: 3 })
expect rendered("(a) (b)").is_err() and rendered("").is_err() and rendered("\"a\\q\"").is_err()
expect rendered(Str.repeat("(", 200)).map_err(|problem| problem.message.contains("nest")) == Err(Bool.True)

matched : Str, Str -> Try({}, Str)
matched = |want, got| Sexp.matches(Sexp.read(want) ?? crash "want", Sexp.read(got) ?? crash "got")

expect matched("(window (row _ (button \"b\")))", "(window (row (text \"a\") (button \"b\")))") == Ok({})
expect matched("(window (row (text \"a\") (button \"b\")))", "(window (row (text \"a\") (button \"c\")))")
	== Err("at window/row#1/button#2: expected \"b\", saw \"c\"")
expect matched("(row :gap 4)", "(row :gap 8)") == Err("at row in :gap: expected 4, saw 8")
expect matched("(row (text \"a\"))", "(row)") == Err("at row: expected (row …1 inside), saw (row)")
expect Sexp.nearest("Incraese", ["Reset", "Decrease", "Increase", "Quit"]).first() == Ok("Increase")
