import pf.Shape
import Look
import observatory.Pack

## When there was much work: a lane for frames and one for ticks, with a bar
## for the longest work in each stretch of time.
Timeline := [].{

	Bar : { what : Str, stretch : U64, count : Str, id : Str, longest : F64 }

	## What the queries say of a stretch of the run, in nanoseconds.
	Span : { from : I64, to : I64, frames : U64, ticks : U64, bars : List(Bar) }

	empty : Span
	empty = { from: 0, to: 0, frames: 0, ticks: 0, bars: [] }

	## Read the answers of `timeline`.
	read : List(Pack.Table) -> Span
	read = |tables| match tables {
		[bars, whole] => {
			(from, to, frames, ticks) = match whole.rows {
				[[a, b, c, d]] => (I64.from_str(a) ?? 0, I64.from_str(b) ?? 0, U64.from_str(c) ?? 0, U64.from_str(d) ?? 0)
				_ => (0, 0, 0, 0)
			}
			{
				from,
				to,
				frames,
				ticks,
				bars: bars.rows.keep_oks(
					|row| match row {
						[what, stretch, count, id, longest] => Ok({ what, stretch: U64.from_str(stretch) ? |_| Other, count, id, longest: F64.from_str(longest) ? |_| Other })
						_ => Err(Other)
					},
				),
			}
		}
		_ => Timeline.empty
	}

	## A quarter of a span, around a moment in it.
	closer : Span, I64 -> { from : I64, to : I64 }
	closer = |{ from, to, .. }, moment| {
		length = (to - from) // 4
		start = (moment - length // 2).min(to - length).max(from)
		{ from: start, to: start + length.max(1_000) }
	}

	## The middle of a stretch.
	middle : Span, U64 -> I64
	middle = |{ from, to, .. }, stretch| from + (to - from) * (stretch.to_i64_wrap() * 2 + 1) // (stretches.to_i64_wrap() * 2)

	## The bar at a place in the drawing. A lane without one there gives the
	## other lane's.
	at : Span, { x : I32, y : I32, width : U32 } -> [Nothing, Bar(Bar)]
	at = |{ bars, .. }, { x, y, width }| {
		if x < 0 or width == 0 {
			return Nothing
		}
		stretch = x.to_u64_wrap() * stretches // width.to_u64()
		here = bars.keep_if(|bar| bar.stretch == stretch)
		lane = if (y < lane_height + lane_gap // 2) "frame" else "tick"
		match here.find_first(|bar| bar.what == lane) {
			Ok(bar) => Bar(bar)
			Err(_) => match here {
				[other, ..] => Bar(other)
				[] => Nothing
			}
		}
	}

	words : Bar -> Str
	words = |{ what, id, longest, count, .. }| "${what} ${id} took ${Pack.real(longest)} ms, the longest of ${count} ${what}s here"

	height : U32
	height = 156

	## The bars and what they say, which stay while a person moves about.
	shapes : Span, U32 -> List(Shape.Shape)
	shapes = |span, width| {
		most = span.bars.fold(0.0, |found, { longest, .. }| if (longest > found) longest else found)
		wide = width.to_i32_wrap()
		lanes = [("frame", 0.I32, Look.frame), ("tick", lane_height + lane_gap, Look.tick)]
		drawn = lanes.map(
			|(what, top, fill)| {
				mine = span.bars.keep_if(|bar| bar.what == what)
				longest = mine.fold(0.0, |found, bar| if (bar.longest > found) bar.longest else found)
				said = if (mine.is_empty()) "no ${what}s here" else "${what}s, the longest ${Pack.real(longest)} ms"
				base = top + lane_height
				bars = mine.map(
					|bar| {
						x = left_of(bar.stretch, wide)
						tall = if (most > 0.0) (bar.longest / most * (lane_height - label_height).to_f64()).to_i32_wrap().max(2) else 2
						Shape.rect({ key: "${what} ${bar.stretch.to_str()}", x, y: base - tall, width: (left_of(bar.stretch + 1, wide) - x - 2).max(2).to_u32_wrap(), height: tall.to_u32_wrap(), radius: 1, fill })
					},
				)
				[
					Shape.line({ key: "${what}s base", x1: 0, y1: base, x2: wide, y2: base, stroke: Look.line }),
					Shape.rect({ key: "${what}s mark", x: 0, y: top + 4, width: 8, height: 8, radius: 2, fill }),
					Shape.text({ key: "${what}s", x: 14, y: top, width: 300, text: said, fill: Look.faint }),
				].concat(bars)
			},
		).join()
		times = [("start", 0, span.from, Start), ("middle", wide // 2 - 60, (span.from + span.to) // 2, Center), ("end", wide - 120, span.to, End)].map(
			|(key, x, time, align)| Shape.text({ key, x, y: height_of_times, width: 120, text: "${ms(time)} ms", align, fill: Look.faint }),
		)
		drawn.concat(times)
	}

	## The lines at a chosen moment, which lie over the bars.
	mark : Span, { width : U32, chosen : [Nothing, At(I64)] } -> List(Shape.Shape)
	mark = |span, { width, chosen }| {
		wide = width.to_i32_wrap()
		match chosen {
			At(moment) if moment >= span.from and moment <= span.to and span.to > span.from => {
				x = ((moment - span.from) * wide.to_i64() // (span.to - span.from)).to_i32_wrap()
				[0, lane_height + lane_gap].map(|top| Shape.line({ key: "chosen ${top.to_str()}", x1: x, y1: top + label_height, x2: x, y2: top + lane_height, stroke: Look.faint }))
			}
			_ => []
		}
	}
}

## `timeline.sql` cuts a span into so many.
stretches : U64
stretches = 120

lane_height : I32
lane_height = 64

lane_gap : I32
lane_gap = 6

label_height : I32
label_height = 18

height_of_times : I32
height_of_times = 2 * lane_height + lane_gap + 4

left_of : U64, I32 -> I32
left_of = |stretch, wide| (stretch.to_i64_wrap() * wide.to_i64() // stretches.to_i64_wrap()).to_i32_wrap()

## Nanoseconds as milliseconds with one decimal.
ms : I64 -> Str
ms = |ns| {
	tenths = ns // 100_000
	"${(tenths // 10).to_str()}.${(tenths % 10).to_str()}"
}

bar = |what, stretch, longest| { what, stretch, count: "1", id: "7", longest }

expect ms(12_345_678) == "12.3"
expect Timeline.closer({ ..Timeline.empty, to: 400_000 }, 0) == { from: 0, to: 100_000 }
expect Timeline.closer({ ..Timeline.empty, to: 400_000 }, 400_000) == { from: 300_000, to: 400_000 }
expect Timeline.middle({ ..Timeline.empty, to: 1_200 }, 1) == 15

expect {
	span = { ..Timeline.empty, bars: [bar("frame", 2, 5.0), bar("tick", 2, 1.0), bar("tick", 3, 1.0)] }
	at = |x, y| match Timeline.at(span, { x, y, width: 240 }) {
		Bar({ what, stretch, .. }) => "${what} ${stretch.to_str()}"
		Nothing => "nothing"
	}
	[at(4, 10), at(5, 100), at(6, 10), at(0, 0), at(-1, 0)] == ["frame 2", "tick 2", "tick 3", "nothing", "nothing"]
}
