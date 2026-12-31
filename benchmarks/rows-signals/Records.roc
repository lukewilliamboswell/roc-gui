import pf.Color
import pf.Style

## The records that the benchmark shows and how they look, apart from how its
## state is kept. `rows` and `rows-signals` have the same copy.
Records := [].{

	Record : { id : U64, count : U64 }

	## The storage key that says how many records there are at the start.
	size_key : Str
	size_key = "rows"

	size : Try(Str, _) -> U64
	size = |stored| U64.from_str(stored ?? "") ?? 100

	## `count` new records whose ids begin at `first`.
	fresh : U64, U64 -> List(Record)
	fresh = |first, count| {
		var $records = List.with_capacity(count)
		var $id = first
		while $id < first + count {
			$records = $records.append({ id: $id, count: 0 })
			$id = $id + 1
		}
		$records
	}

	bump : Record -> Record
	bump = |record| { ..record, count: record.count + 1 }

	name : Record -> Str
	name = |{ id, .. }| "Record ${id.to_str()}"

	selection : U64 -> Str
	selection = |id| if (id == 0) "Nothing selected" else "Record ${id.to_str()} selected"

	total : U64 -> Str
	total = |count| "${count.to_str()} records"

	window : { width : U32, height : U32 }
	window = { width: 720, height: 560 }

	page : Style.Style
	page = { padding: 16, gap: 12 }

	table : Style.Style
	table = { grow: Bool.True, gap: 0, border_width: 1, border_color: line, radius: 6 }

	row : Bool -> Style.Style
	row = |selected| {
		height: Px(36),
		align: Center,
		gap: 8,
		padding_left: Px(12),
		padding_right: Px(16),
		border_color: line,
		border_bottom: Px(1),
		bg: if (selected) Color.adaptive(0xdcebff, 0x1f3a5c) else Default,
	}

	cell : Style.Style
	cell = { grow: Bool.True, text_overflow: Ellipsis }

	number : Style.Style
	number = { width: Px(48), font_face: Monospace, text_align: End }

	## A button of a row, which is as low as the row wants it.
	small : Style.Style
	small = { height: Px(24), padding_top: Px(0), padding_bottom: Px(0), font_size: 12 }

	quiet : Style.Style
	quiet = { fg: Color.adaptive(0x6c6c72, 0x98989f) }
}

line : Color.Color
line = Color.adaptive(0xd9d9df, 0x48484a)

expect Records.fresh(4, 2) == [{ id: 4, count: 0 }, { id: 5, count: 0 }]
expect Records.fresh(1, 0) == []
expect Records.size(Ok("12")) == 12
expect Records.size(Err(Missing)) == 100
