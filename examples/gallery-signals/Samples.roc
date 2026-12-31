import pf.Color
import pf.Files
import pf.Image
import pf.Input
import pf.Layout
import pf.Shape
import pf.Style
import "hills.svg" as hills : List(U8)

## What the gallery shows, apart from how its state is kept. `gallery-tea` and
## `gallery-signals` have the same copy.
Samples := [].{

	pages : List(Input.Tab)
	pages = [
		{ value: "controls", label: "Controls" },
		{ value: "text", label: "Text" },
		{ value: "containers", label: "Containers" },
		{ value: "drawing", label: "Drawing" },
	]

	fruits : List(Input.Choice)
	fruits = [
		{ value: "apple", label: "Apple" },
		{ value: "banana", label: "Banana" },
		{ value: "cherry", label: "Cherry" },
	]

	## The style of a quieter text.
	quiet : Style.Style
	quiet = { fg: Color.adaptive(0x6c6c72, 0x98989f) }

	## The style of a box that stands out from the page.
	card : Style.Style
	card = { padding: 12, radius: 8, bg: Color.adaptive(0xf3f3f7, 0x2c2c2e), border_width: 1, border_color: Color.adaptive(0xd9d9df, 0x48484a) }

	## A badge in the corner of what it is over.
	badge : Style.Style
	badge = { bg: 0xc62828, fg: 0xffffff, radius: 9, padding_left: Px(6), padding_right: Px(6), font_size: 11 }

	## The style of a button that takes something away.
	danger : Style.Style
	danger = { bg: 0xc62828, hover_bg: 0xb71c1c, active_bg: 0x8e1414, fg: 0xffffff, border_color: 0xc62828 }

	## The style of a button that looks like a link.
	link : Style.Style
	link = { plain: Bool.True, fg: Color.adaptive(0x0a66d6, 0x3d9bff) }

	nothing_given : Str
	nothing_given = "Drop pictures or folders here, or paste them."

	## What a person dropped or pasted, in words.
	given_words : Files.Received -> Str
	given_words = |{ files, folders, refused }| {
		names = files.map(|file| file.name()).concat(folders.map(|folder| "${folder.name()}/"))
		all = if (names.is_empty()) "nothing" else Str.join_with(names, ", ")
		if (refused == 0) "Given: ${all}" else "Given: ${all}, and ${refused.to_str()} refused"
	}

	line : Color.Color
	line = Color.adaptive(0xd9d9df, 0x48484a)

	documents : List(Input.Tab)
	documents = [
		{ value: "one", label: "First", closable: Bool.True },
		{ value: "two", label: "Second", closable: Bool.True },
		{ value: "three", label: "Pinned" },
	]

	words : List(Str)
	words = ["These", "small", "boxes", "wrap", "onto", "a", "further", "line", "when", "one", "is", "full"]

	## Lines that are wider and more than their pane.
	lines : List(Str)
	lines = indices({ start: 0, count: 24 }).map(|n| "${(n + 1).to_str()}: this pane scrolls both ways, because its lines are wide and there are many of them")

	spans : List(Style.Span)
	spans = [
		{ text: "Rich text wraps as one text does, and has " },
		{ text: "bold", weight: 700 },
		{ text: ", " },
		{ text: "italic", italic: Bool.True },
		{ text: ", " },
		{ text: "underlined", underline: Bool.True },
		{ text: ", " },
		{ text: "struck", strike: Bool.True },
		{ text: ", " },
		{ text: "monospaced", monospace: Bool.True, bg: Color.adaptive(0xe8e8ee, 0x3a3a3c) },
		{ text: " and " },
		{ text: "colored", fg: Color.adaptive(0xb3261e, 0xff8a80) },
		{ text: " pieces." },
	]

	picture : Image.Image
	picture = Image.from_bytes(hills)

	## Shapes of each kind. The card is where a person dragged it.
	shapes : { x : I32, y : I32 } -> List(Shape.Shape)
	shapes = |{ x, y }| {
		ink = Color.adaptive(0x3a3a3c, 0xe5e5ea)
		[
			Shape.line({ key: "axis-x", x1: 20, y1: 140, x2: 300, y2: 140, stroke: ink }),
			Shape.line({ key: "axis-y", x1: 20, y1: 10, x2: 20, y2: 140, stroke: ink }),
			Shape.path({
				key: "curve",
				label: "Curve",
				steps: [Move(20, 140), Bend({ ax: 80, ay: 20, bx: 140, by: 160, x: 200, y: 60 }), Curve({ cx: 250, cy: 10, x: 300, y: 40 })],
				stroke: 0x1e88e5,
				stroke_width: 3,
			}),
			Shape.path({ key: "arrow", steps: [Move(300, 140), To(290, 135), To(290, 145), Close], fill: ink }),
			Shape.ellipse({ key: "point", label: "Point", x: 194, y: 54, width: 12, height: 12, fill: 0xe53935 }),
			Shape.ellipse({ key: "oval", x: 220, y: 90, width: 70, height: 36, stroke: 0x8e24aa, stroke_width: 2 }),
			Shape.rect({ key: "card", label: "Card", x, y, width: 64, height: 36, radius: 6, fill: 0xffb300 }),
			Shape.text({ key: "caption", x, y: y + 10, width: 64, text: "Drag me", size: 12, align: Center, fill: 0x1c1c1e }),
		]
	}

	## The rows of the long list. Every third is taller.
	count : U64
	count = 1000

	row_style : U64 -> Style.Style
	row_style = |index| { height: Px(if (index % 3 == 0) 44 else 28), padding_left: Px(12), align: Center }

	row_name : U64 -> Str
	row_name = |index| "Row ${(index + 1).to_str()}"

	first_page : Input.Window
	first_page = { start: 0, count: 40 }

	indices : Input.Window -> List(U64)
	indices = |{ start, count: rows }| {
		var $out = List.with_capacity(rows)
		var $at = start
		while $at < start + rows {
			$out = $out.append($at)
			$at = $at + 1
		}
		$out
	}

	hover_words : Input.Hover -> Str
	hover_words = |hover| match hover {
		Left => "The pointer is elsewhere."
		Over({ x, y, target: Nothing }) => "The pointer is at ${x.to_str()}, ${y.to_str()}."
		Over({ x, y, target: Shape(key) }) => "The pointer is at ${x.to_str()}, ${y.to_str()}, on ${key}."
	}

	pad_words : Bool, Layout.Size -> Str
	pad_words = |inside, { width, height }|
		"${if (inside) "The pointer is inside." else "The pointer is outside."} ${width.to_str()} by ${height.to_str()}."

	## Where the card is, and how it is held, after a step of a press.
	moved : { x : I32, y : I32 }, [Free, Held({ dx : I32, dy : I32 })], Input.Press -> ({ x : I32, y : I32 }, [Free, Held({ dx : I32, dy : I32 })])
	moved = |place, grip, { phase, x, y, target }| match (phase, grip) {
		(Down, _) => if (target == Shape("card") or target == Shape("caption")) (place, Held({ dx: x - place.x, dy: y - place.y })) else (place, Free)
		(Move, Held({ dx, dy })) => ({ x: x - dx, y: y - dy }, grip)
		(Move, Free) => (place, Free)
		(Up, _) | (Cancel, _) => (place, Free)
	}

	greeting : Str -> Str
	greeting = |name| if (name.is_empty()) "Hello, whoever you are." else "Hello, ${name}."

	notes : Str
	notes = "A text area keeps its lines.\nLong lines wrap at its edge, and a text that is taller than the area scrolls."
}
