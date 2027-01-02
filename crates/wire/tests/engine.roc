## Writes the batches that `engine.rs` replays, from the engine itself.
##
##     roc run crates/wire/tests/engine.roc > crates/wire/tests/engine.txt
##
## Each program draws a page that depends on one number. A line is
## `step <number> <batch> <page>`: the batch of the turn that reached the
## number, and the batch that mounts the same page from nothing. Both must
## end in the same tree.
app [main!] {
	cli: platform "https://github.com/roc-lang/basic-cli/releases/download/0.29.0/9WyaGWRAjfxQYBS6Q1BkXR3F1mauDvLUzQDaQmLVAWWC.tar.zst",
	engine: "https://github.com/lukewilliamboswell/roc-signals/releases/download/0.12.0-rc1/engine-owLCHocYdfCxmR9gPQ1CovP1yASHdcndf9YXpCXxHzC.tar.zst",
}

import cli.Stdout
import engine.Engine
import engine.EngineHost

main! = |args| {
	steps = args.get(0).map_ok(|word| U64.from_str(word.display()) ?? 0) ?? 10
	replay!("rows", rows, steps)?
	replay!("branches", branches, steps)?
	replay!("listeners", listeners, steps)?
	Ok({})
}

## Mount the page at 0 and step it, writing each turn beside a fresh mount.
replay! = |name, view, steps| {
	from = |number| EngineHost.driver(EngineHost.program_raw({}, |_| page(number, view)))
	driver = from(0)
	(mounted, first, _) = (driver.init)([])
	Stdout.line!("page ${name}")?
	Stdout.line!("step 0 ${hex(first)} ${hex(first)}")?
	var $app = mounted
	for number in (1.U64).to(steps) {
		(next, turn, _) = (driver.event)($app, [], [], 1, 0, [])
		$app = next
		(_, fresh, _) = (from(number).init)([])
		Stdout.line!("step ${number.to_str()} ${hex(turn)} ${hex(fresh)}")?
	}
	Ok({})
}

hex : List(U8) -> Str
hex = |bytes| {
	digits = "0123456789abcdef".to_utf8()
	digit = |at| digits.get(at.to_u64()) ?? 48
	if bytes.is_empty() {
		"-"
	} else {
		Str.from_utf8_lossy(bytes.fold([], |out, byte| out.append(digit(byte // 16)).append(digit(byte % 16))))
	}
}

## Element 1 with a handler 0 that takes the page to the next number.
page = |number, view| Engine.state(
	number,
	|st| Engine.element("gui-window", [Engine.on("step", st.update(|n| n + 1))], view(st.signal())),
)

## A number that looks random and depends only on its two operands.
mix : U64, U64 -> U64
mix = |a, b| {
	x = (a * 7919 + b * 104729 + 12345) % 1000003
	(x * 48271 + a) % 1000003 // 7
}

Row : { key : Str, word : Str, on : Bool, tags : List(Str) }

## Up to eight rows in an order of their own.
rows_at : U64 -> List(Row)
rows_at = |n| {
	start = mix(n, 1) % 8
	stride = (mix(n, 2) % 4) * 2 + 1
	var $rows = []
	for at in (0.U64).until(8) {
		key = (start + at * stride) % 8
		luck = mix(n, key + 10)
		if luck % 3 != 0 {
			tags = ["x", "y", "z"].keep_if(|tag| luck % (tag.count_utf8_bytes() + key + 2) != 0)
			$rows = $rows.append({ key: key.to_str(), word: (luck % 5).to_str(), on: luck % 2 == 0, tags })
		}
	}
	$rows
}

## Rows with every kind of hole, with rows inside them.
rows : Engine.Signal(Engine.In(Engine.Root, U64), U64) -> List(Engine.Elem(Engine.In(Engine.Root, U64)))
rows = |n| [
	Engine.element(
		"gui-column",
		[Engine.attr_s("label", n.map(|at| "page ${(mix(at, 3) % 4).to_str()}"))],
		[
			Engine.text("before"),
			Engine.each(
				n.map(|at| Engine.Rows.distinct(rows_at(at), |row| row.key)),
				|row| Engine.element(
					"gui-row",
					[
						Engine.attr("gap", "8"),
						Engine.attr_s("grow", row.field(|r| if (r.on) "true" else "false")),
						Engine.ref_s(row.key().map(|key| "row-${key}")),
					],
					[
						Engine.element("input", [Engine.prop_s(Engine.Prop.value, row.field(|r| r.word))], []),
						Engine.text_s(row.field(|r| r.word)),
						Engine.when(row.field(|r| r.on), || Engine.element("gui-text", [], [Engine.text("on")]), || Engine.text("off")),
						Engine.each(
							row.field(|r| Engine.Rows.distinct(r.tags, |tag| tag)),
							|tag| Engine.element("gui-text", [], [Engine.text_s(tag.key())]),
						),
					],
				),
			),
			Engine.text("after"),
		],
	),
	# The only child of its parent, which is therefore cleared at once.
	Engine.element(
		"gui-row",
		[],
		[
			Engine.each(
				n.map(|at| Engine.Rows.distinct(if (mix(at, 4) % 3 == 0) [] else rows_at(at + 100), |row| row.key)),
				|row| Engine.element("gui-text", [], [Engine.text_s(row.field(|r| r.word))]),
			),
		],
	),
]

## Parts that come and go, which gives their ids to later parts.
branches : Engine.Signal(Engine.In(Engine.Root, U64), U64) -> List(Engine.Elem(Engine.In(Engine.Root, U64)))
branches = |n| [
	Engine.guard_leave(n.map(|at| mix(at, 5) % 2 == 0)),
	Engine.switch(
		n.map(|at| mix(at, 6) % 3),
		[0.U64, 1, 2],
		|which| if which == 0 {
			Engine.element("gui-row", [], [Engine.text_s(n.map(|at| at.to_str())), Engine.element("gui-text", [Engine.ref("name")], [])])
		} else if which == 1 {
			Engine.element(
				"gui-column",
				[],
				[
					Engine.when(
						n.map(|at| mix(at, 7) % 2 == 0),
						|| Engine.element("gui-row", [Engine.ref("name")], [Engine.text("inner"), Engine.text_s(n.map(|at| "at ${at.to_str()}"))]),
						|| Engine.element("gui-text", [], []),
					),
					Engine.text("last"),
				],
			)
		} else {
			Engine.each(
				n.map(|at| Engine.Rows.distinct(rows_at(at), |row| row.key)),
				|row| Engine.element("gui-text", [Engine.attr_s("label", row.key())], []),
			)
		},
	),
	Engine.element("gui-text", [Engine.attr_s("label", n.map(|at| (mix(at, 8) % 2).to_str()))], [Engine.text_s(n.map(|at| "at ${at.to_str()}"))]),
]

## One listener of each kind and policy that the engine has.
listeners : Engine.Signal(Engine.In(Engine.Root, U64), U64) -> List(Engine.Elem(Engine.In(Engine.Root, U64)))
listeners = |n| [
	Engine.state(
		0.U64,
		|st| Engine.element(
			"gui-column",
			[
				Engine.on_click(st.update(|m| m + 1)),
				Engine.on_pointer(Down, st.update(|m| m + 1)),
				Engine.on_pointer_paced(st.update(|m| m + 1)),
				Engine.on_scroll(st.update(|m| m + 1)),
				Engine.on_size(st.update(|m| m + 1)),
				Engine.on_seen({}, st.update(|m| m + 1)),
			],
			[
				Engine.when(
					n.lift().map(|at| mix(at, 9) % 3 != 0),
					|| Engine.element(
						"gui-shortcut",
						[
							Engine.on_document_key({ keymap: n.lift().map(keymap) }, st.update(|m| m + 1)),
							Engine.on_key({ keymap: Engine.const(Engine.Keymap.prevent([Engine.Chord.plain("Escape")])), on: Up, stop: Bool.True }, st.update(|m| m + 1)),
						],
						[],
					),
					|| Engine.text("deaf"),
				),
				Engine.each(
					n.lift().map(|at| Engine.Rows.distinct(rows_at(at), |row| row.key)),
					|row| Engine.element(
						"gui-button",
						[
							Engine.on_click(st.update(|m| m + 1).lift_row()),
							Engine.on_pointer_capture(st.update(|m| m + 1).lift_row()),
							Engine.on_size(st.update(|m| m + 1).lift_row()),
						],
						[Engine.text_s(row.field(|r| r.word))],
					),
				),
			],
		),
	),
]

keymap : U64 -> Engine.Keymap
keymap = |at| {
	save = Engine.Keymap.keep([Engine.Chord.plain("k").primary()])
	if (at % 2 == 0) save.concat(Engine.Keymap.every) else save
}
