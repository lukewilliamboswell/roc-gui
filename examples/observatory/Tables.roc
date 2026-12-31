import pf.Style
import pf.Tea
import pf.TeaUi as Ui
import Look
import observatory.Pack

## The answers of queries as one list, which draws only the lines in sight.
Tables := [].{

	## What a cell can open: a `tick` or a `frame`, by its number.
	About : { what : Str, id : Str }

	view : { label : Str, tables : List(Pack.Table), open : About -> msg } -> Tea.View(msg)
	view = |{ label, tables, open }| {
		# The bar that scrolls across lies over the last line, so that is empty.
		lines = tables.map(lines_of).join().append(End)
		widest = tables.fold(0, |most, table| widths(table).fold(gap, |sum, width| sum + width + gap).max(most))
		Ui.scroll(
			{ label: "${label} across", axis: Across, style: { grow: Bool.True } },
			[
				Ui.list(
					{ label, row_height: 22, style: { width: Fill, height: Fill, min_width: Px(widest), gap: 0 } },
					lines.map_with_index(|line, at| line_view(line, at.to_str(), open)),
				),
			],
		)
	}

	## The tables as text for a spreadsheet: a title, and then rows whose cells
	## have a tab between them.
	copy : List(Pack.Table) -> Str
	copy = |tables| Str.join_with(tables.map(|{ title, columns, rows, .. }| Str.join_with([title].concat([columns].concat(rows).map(|row| Str.join_with(row, "\t"))), "\n")), "\n\n").concat("\n")
}

Line : [
	Title(Str),
	Note(Str),
	Head(List({ text : Str, width : U32, end : Bool })),
	Row(List({ text : Str, width : U32, end : Bool, opens : Str })),
	Nothing,
	End,
]

lines_of : Pack.Table -> List(Line)
lines_of = |table| {
	{ title, note, columns, rows } = table
	head = [Title(title)].concat(if (note.is_empty()) [] else [Note(note)])
	if rows.is_empty() {
		return head.append(Nothing)
	}
	shape = List.map2(columns, widths(table).map_with_index(|width, at| (width, Pack.is_number(rows, at))), |name, (width, end)| { name, width, end })
	head
		.append(Head(shape.map(|{ name, width, end }| { text: name, width, end })))
		.concat(rows.map(|row| Row(List.map2(shape, row, |{ name, width, end }, text| { text, width, end, opens: opened(name, text) }))))
}

## The columns whose cells are the number of something to look into.
opened : Str, Str -> Str
opened = |column, text| if ((column == "tick" or column == "frame") and text != Pack.unknown) column else ""

gap : U32
gap = 14

widths : Pack.Table -> List(U32)
widths = |{ columns, rows, .. }| columns.map_with_index(
	|name, at| {
		most = rows.fold(letters(name), |found, row| letters(row.get(at) ?? "").max(found))
		most.min(64) * 15 // 2 + 2
	},
)

letters : Str -> U32
letters = |text| text.to_utf8().count_if(|byte| byte < 128 or byte >= 192).to_u32_wrap()

line_view : Line, Str, (Tables.About -> msg) -> Tea.View(msg)
line_view = |line, key, open| match line {
	Title(text) => Ui.row({ key: Key(key), style: { padding_left: Px(gap), padding_top: Px(14), padding_bottom: Px(2) } }, [Ui.text(text, { style: { font_weight: 600, font_size: 14 } })])
	Note(text) => Ui.row({ key: Key(key), style: { padding_left: Px(gap), padding_bottom: Px(4) } }, [Ui.text(text, { style: { ..Look.quiet, max_width: Px(600) } })])
	Nothing => Ui.row({ key: Key(key), style: { padding_left: Px(gap), height: Px(22) } }, [Ui.text(Pack.nothing, { style: Look.quiet })])
	End => Ui.row({ key: Key(key), style: { height: Px(16) } }, [])
	Head(cells) => Ui.row(
		{ key: Key(key), style: { ..row_style, border_bottom: Px(1), border_color: Look.line } },
		cells.map(|{ text, width, end }| Ui.text(text, { style: { ..Look.cell, fg: Look.faint, width: Px(width), text_align: if (end) End else Start } })),
	)
	Row(cells) => Ui.row(
		{ key: Key(key), style: { ..row_style, hover_bg: Look.hover } },
		cells.map(
			|{ text, width, end, opens }| {
				style = { ..Look.cell, width: Px(width), text_align: if (end) End else Start }
				if opens.is_empty() {
					Ui.text(text, { tooltip: if (letters(text) > 64) text else "", style })
				} else {
					Ui.content_button(
						{ label: "${opens} ${text}", on_press: open({ what: opens, id: text }), style: { width: Px(width), height: Px(20), padding_top: Px(0), padding_right: Px(0), padding_bottom: Px(0), padding_left: Px(0), border_top: Px(0), border_right: Px(0), border_bottom: Px(0), border_left: Px(0), radius: 3, justify: End, bg: Look.page, hover_bg: Look.chosen } },
						[Ui.text(text, { style: { ..style, fg: Look.link } })],
					)
				}
			},
		),
	)
}

row_style : Style.Style
row_style = { height: Px(22), align: Center, gap, padding_left: Px(gap), padding_right: Px(gap) }

expect opened("tick", "3") == "tick"
expect opened("tick", "-") == "" and opened("ticks", "3") == ""
expect Tables.copy([{ title: "T", note: "n", columns: ["a", "b"], rows: [["1", "-"]] }]) == "T\na\tb\n1\t-\n"
expect lines_of({ title: "T", note: "", columns: ["a"], rows: [] }) == [Title("T"), Nothing]
