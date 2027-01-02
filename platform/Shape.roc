import Color

## One figure of a `canvas`, in whole pixels from the canvas's top left.
## Shapes are painted in order, so later ones cover earlier ones.
##
## `key` names a shape among its siblings and is what a press reports. A shape
## that keeps its key keeps its place in the host, so moving one of a thousand
## sends one. `label` is the shape's accessible name; leave it out for
## decoration.
Shape := [Rect(Rect), Ellipse(Ellipse), Line(Line), Path(Path), Label(Label)].{
	is_eq : _

	Rect := { key : Str, label : Str ?? "", x : I32, y : I32, width : U32, height : U32, radius : U32 ?? 0, fill : Color.Color ?? Default, stroke : Color.Color ?? Default, stroke_width : U32 ?? 1 }.{
		is_eq : _
	}

	Ellipse := { key : Str, label : Str ?? "", x : I32, y : I32, width : U32, height : U32, fill : Color.Color ?? Default, stroke : Color.Color ?? Default, stroke_width : U32 ?? 1 }.{
		is_eq : _
	}

	Line := { key : Str, label : Str ?? "", x1 : I32, y1 : I32, x2 : I32, y2 : I32, stroke : Color.Color ?? Default, stroke_width : U32 ?? 1 }.{
		is_eq : _
	}

	## An outline drawn by moving a pen.
	Path := { key : Str, label : Str ?? "", steps : List(Step), fill : Color.Color ?? Default, stroke : Color.Color ?? Default, stroke_width : U32 ?? 1 }.{
		is_eq : _
	}

	## A pen's movement: `Move` lifts the pen, `Curve` and `Bend` pull the line
	## towards one or two control points, and `Close` returns to the last `Move`.
	Step : [Move(I32, I32), To(I32, I32), Curve({ cx : I32, cy : I32, x : I32, y : I32 }), Bend({ ax : I32, ay : I32, bx : I32, by : I32, x : I32, y : I32 }), Close]

	## One line of text in a box `width` wide, whose top is `y`.
	Label := { key : Str, label : Str ?? "", x : I32, y : I32, width : U32, text : Str, size : U32 ?? 12, align : [Start, Center, End] ?? Start, fill : Color.Color ?? Default }.{
		is_eq : _
	}

	rect : Rect -> Shape
	rect = |shape| Rect(shape)

	ellipse : Ellipse -> Shape
	ellipse = |shape| Ellipse(shape)

	line : Line -> Shape
	line = |shape| Line(shape)

	path : Path -> Shape
	path = |shape| Path(shape)

	text : Label -> Shape
	text = |shape| Label(shape)

	key : Shape -> Str
	key = |shape| match shape {
		Rect(s) => s.key
		Ellipse(s) => s.key
		Line(s) => s.key
		Path(s) => s.key
		Label(s) => s.key
	}

	## The attribute names of a shape, in the order of `values`.
	names : List(Str)
	names = ["draw", "key", "label", "text", "fill", "stroke", "stroke-width"]

	## A shape's attributes, in the order of `names`.
	values : Shape -> List([Absent, Present(Str)])
	values = |shape| match shape {
		Rect(s) => figure("rect ${numbers([s.x, s.y])} ${sizes([s.width, s.height, s.radius])}", s.key, s.label, s.fill, s.stroke, s.stroke_width)
		Ellipse(s) => figure("ellipse ${numbers([s.x, s.y])} ${sizes([s.width, s.height])}", s.key, s.label, s.fill, s.stroke, s.stroke_width)
		Line(s) => figure("line ${numbers([s.x1, s.y1, s.x2, s.y2])}", s.key, s.label, Default, s.stroke, s.stroke_width)
		Path(s) => figure("path ${Str.join_with(s.steps.map(step_word), " ")}", s.key, s.label, s.fill, s.stroke, s.stroke_width)
		Label(s) => {
			align = match s.align {
				Start => "start"
				Center => "center"
				End => "end"
			}
			[Present("text ${numbers([s.x, s.y])} ${sizes([s.width, s.size])} ${align}"), Present(s.key), some(s.label), Present(s.text), Color.word(s.fill), Absent, Absent]
		}
	}
}

figure : Str, Str, Str, Color.Color, Color.Color, U32 -> List([Absent, Present(Str)])
figure = |draw, key, label, fill, stroke, stroke_width| [
	Present(draw),
	Present(key),
	some(label),
	Absent,
	Color.word(fill),
	Color.word(stroke),
	if (stroke_width == 1) Absent else Present(stroke_width.to_str()),
]

some : Str -> [Absent, Present(Str)]
some = |text| if (text.is_empty()) Absent else Present(text)

numbers : List(I32) -> Str
numbers = |list| Str.join_with(list.map(|n| n.to_str()), " ")

sizes : List(U32) -> Str
sizes = |list| Str.join_with(list.map(|n| n.to_str()), " ")

step_word : Shape.Step -> Str
step_word = |step| match step {
	Move(x, y) => "M ${numbers([x, y])}"
	To(x, y) => "L ${numbers([x, y])}"
	Curve({ cx, cy, x, y }) => "Q ${numbers([cx, cy, x, y])}"
	Bend({ ax, ay, bx, by, x, y }) => "C ${numbers([ax, ay, bx, by, x, y])}"
	Close => "Z"
}

expect Shape.values(Shape.rect({ key: "a", x: -1, y: 2, width: 3, height: 4, fill: 0x102030 })) == [Present("rect -1 2 3 4 0"), Present("a"), Absent, Absent, Present("#102030"), Absent, Absent]
expect Shape.values(Shape.path({ key: "p", steps: [Move(0, 0), To(4, 0), Close] })).first() == Ok(Present("path M 0 0 L 4 0 Z"))
expect Shape.values(Shape.text({ key: "t", x: 0, y: 0, width: 9, text: "Hi" })).len() == Shape.names.len()
