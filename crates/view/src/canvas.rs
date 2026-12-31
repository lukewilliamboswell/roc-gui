//! The shapes that a program draws on a canvas.

use crate::look::{self, Fonts, Theme};
use gpui::{
    App, Bounds, Hsla, PathBuilder, Pixels, Point, TextAlign, TextRun, Window, fill, font, point,
    px, size, transparent_black,
};
use roc_gui_wire::tree::Node;

/// One step of a pen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pen {
    Move([f32; 2]),
    Line([f32; 2]),
    /// A control point and an end.
    Curve([f32; 4]),
    /// Two control points and an end.
    Bend([f32; 6]),
    Close,
}

/// What `draw` says, as `Shape.roc` writes it, in pixels from the canvas's top
/// left.
#[derive(Clone, Debug, PartialEq)]
pub enum Figure {
    Rect {
        at: [f32; 2],
        size: [f32; 2],
        radius: f32,
    },
    Ellipse {
        at: [f32; 2],
        size: [f32; 2],
    },
    Line {
        from: [f32; 2],
        to: [f32; 2],
    },
    Path(Vec<Pen>),
    Text {
        at: [f32; 2],
        width: f32,
        size: f32,
        align: TextAlign,
    },
}

fn numbers<const N: usize>(words: &mut std::str::SplitWhitespace<'_>) -> Option<[f32; N]> {
    let mut out = [0.; N];
    for slot in &mut out {
        *slot = words.next()?.parse::<i32>().ok()? as f32;
    }
    Some(out)
}

impl Figure {
    pub fn parse(word: &str) -> Option<Self> {
        let mut words = word.split_whitespace();
        let figure = match words.next()? {
            "rect" => {
                let [x, y, width, height, radius] = numbers(&mut words)?;
                Self::Rect {
                    at: [x, y],
                    size: [width, height],
                    radius,
                }
            }
            "ellipse" => {
                let [x, y, width, height] = numbers(&mut words)?;
                Self::Ellipse {
                    at: [x, y],
                    size: [width, height],
                }
            }
            "line" => {
                let [a, b, c, d] = numbers(&mut words)?;
                Self::Line {
                    from: [a, b],
                    to: [c, d],
                }
            }
            "path" => {
                let mut pens = Vec::new();
                while let Some(step) = words.next() {
                    pens.push(match step {
                        "M" => Pen::Move(numbers(&mut words)?),
                        "L" => Pen::Line(numbers(&mut words)?),
                        "Q" => Pen::Curve(numbers(&mut words)?),
                        "C" => Pen::Bend(numbers(&mut words)?),
                        "Z" => Pen::Close,
                        _ => return None,
                    });
                    // A pen has to be put down somewhere first.
                    if !matches!(pens[0], Pen::Move(_)) {
                        return None;
                    }
                }
                Self::Path(pens)
            }
            "text" => {
                let [x, y, width, size] = numbers(&mut words)?;
                Self::Text {
                    at: [x, y],
                    width,
                    size,
                    align: match words.next()? {
                        "start" => TextAlign::Left,
                        "center" => TextAlign::Center,
                        "end" => TextAlign::Right,
                        _ => return None,
                    },
                }
            }
            _ => return None,
        };
        words.next().is_none().then_some(figure)
    }

    /// The corners of the box around the figure.
    pub fn corners(&self) -> ([f32; 2], [f32; 2]) {
        let sized = |at: [f32; 2], size: [f32; 2]| (at, [at[0] + size[0], at[1] + size[1]]);
        match self {
            Self::Rect { at, size, .. } | Self::Ellipse { at, size } => sized(*at, *size),
            Self::Text {
                at, width, size, ..
            } => sized(*at, [*width, size * LEADING]),
            Self::Line { from, to } => around([*from, *to]),
            Self::Path(pens) => around(outline(pens).into_iter().flatten()),
        }
    }

    /// Whether a pointer at `at` is on what is painted. A thin line is easier
    /// to hit than its width.
    fn hit(&self, at: [f32; 2], filled: bool, stroke: Option<f32>) -> bool {
        let reach = stroke.unwrap_or(0.) / 2. + 3.;
        let inside_box = |grow: f32| {
            let (low, high) = self.corners();
            (0..2).all(|axis| at[axis] >= low[axis] - grow && at[axis] <= high[axis] + grow)
        };
        match self {
            Self::Rect { .. } => {
                inside_box(0.) && (filled || stroke.is_some() && !self.shrunk(at, reach))
            }
            Self::Text { .. } => inside_box(0.),
            Self::Ellipse { at: corner, size } => {
                let part = |grow: f32| {
                    (0..2)
                        .map(|axis| {
                            let half = size[axis] / 2. + grow;
                            if half <= 0. {
                                return f32::INFINITY;
                            }
                            ((at[axis] - corner[axis] - size[axis] / 2.) / half).powi(2)
                        })
                        .sum::<f32>()
                };
                part(0.) <= 1. && (filled || stroke.is_some() && part(-reach) >= 1.)
            }
            Self::Line { from, to } => distance(at, *from, *to) <= reach,
            Self::Path(pens) => {
                let runs = outline(pens);
                if filled && runs.iter().filter(|run| crosses(run, at)).count() % 2 == 1 {
                    return true;
                }
                stroke.is_some()
                    && runs
                        .iter()
                        .flat_map(|run| run.windows(2))
                        .any(|ends| distance(at, ends[0], ends[1]) <= reach)
            }
        }
    }

    /// Whether `at` is further than `by` inside the figure's box.
    fn shrunk(&self, at: [f32; 2], by: f32) -> bool {
        let (low, high) = self.corners();
        (0..2).all(|axis| at[axis] > low[axis] + by && at[axis] < high[axis] - by)
    }
}

/// The height of a line of text for its size.
const LEADING: f32 = 1.3;

fn around(points: impl IntoIterator<Item = [f32; 2]>) -> ([f32; 2], [f32; 2]) {
    let mut points = points.into_iter();
    let first = points.next().unwrap_or_default();
    points.fold((first, first), |(low, high), at| {
        (
            [low[0].min(at[0]), low[1].min(at[1])],
            [high[0].max(at[0]), high[1].max(at[1])],
        )
    })
}

/// A path as straight runs, fine enough to point at.
fn outline(pens: &[Pen]) -> Vec<Vec<[f32; 2]>> {
    const PIECES: usize = 12;
    let mut runs: Vec<Vec<[f32; 2]>> = Vec::new();
    for pen in pens {
        if let Pen::Move(to) = pen {
            runs.push(vec![*to]);
            continue;
        }
        let Some(run) = runs.last_mut() else {
            continue;
        };
        let from = run[run.len() - 1];
        let mix = |weights: &[(f32, [f32; 2])]| {
            weights.iter().fold([0., 0.], |sum, (weight, at)| {
                [sum[0] + weight * at[0], sum[1] + weight * at[1]]
            })
        };
        match *pen {
            Pen::Move(_) => {}
            Pen::Line(to) => run.push(to),
            Pen::Curve([cx, cy, x, y]) => run.extend((1..=PIECES).map(|piece| {
                let t = piece as f32 / PIECES as f32;
                let s = 1. - t;
                mix(&[(s * s, from), (2. * s * t, [cx, cy]), (t * t, [x, y])])
            })),
            Pen::Bend([ax, ay, bx, by, x, y]) => run.extend((1..=PIECES).map(|piece| {
                let t = piece as f32 / PIECES as f32;
                let s = 1. - t;
                mix(&[
                    (s * s * s, from),
                    (3. * s * s * t, [ax, ay]),
                    (3. * s * t * t, [bx, by]),
                    (t * t * t, [x, y]),
                ])
            })),
            Pen::Close => {
                let start = run[0];
                run.push(start);
            }
        }
    }
    runs
}

/// Whether a ray from `at` crosses the closed outline an odd number of times.
fn crosses(run: &[[f32; 2]], at: [f32; 2]) -> bool {
    let mut inside = false;
    let mut before = run[run.len() - 1];
    for &now in run {
        if (now[1] > at[1]) != (before[1] > at[1])
            && at[0] < (before[0] - now[0]) * (at[1] - now[1]) / (before[1] - now[1]) + now[0]
        {
            inside = !inside;
        }
        before = now;
    }
    inside
}

fn distance(at: [f32; 2], from: [f32; 2], to: [f32; 2]) -> f32 {
    let along = [to[0] - from[0], to[1] - from[1]];
    let length = along[0] * along[0] + along[1] * along[1];
    let part = if length == 0. {
        0.
    } else {
        (((at[0] - from[0]) * along[0] + (at[1] - from[1]) * along[1]) / length).clamp(0., 1.)
    };
    let near = [from[0] + part * along[0], from[1] + part * along[1]];
    ((at[0] - near[0]).powi(2) + (at[1] - near[1]).powi(2)).sqrt()
}

/// A figure with its paint.
#[derive(Clone)]
pub struct Shape {
    pub key: String,
    pub figure: Figure,
    text: String,
    fill: Option<Hsla>,
    stroke: Option<(Hsla, f32)>,
}

impl Shape {
    pub fn of(node: &Node, theme: &Theme) -> Option<Self> {
        let paint = |name: &str| {
            node.attr(name)
                .and_then(|word| look::color(word, theme.dark))
                .map(Hsla::from)
        };
        let figure = Figure::parse(node.attr("draw")?)?;
        let width = node
            .attr("stroke-width")
            .and_then(look::number)
            .unwrap_or(1.);
        let ink = Hsla::from(theme.ink);
        Some(Self {
            key: node.attr("key").unwrap_or_default().to_owned(),
            text: node.attr("text").unwrap_or_default().to_owned(),
            // Text and lines have to have some color.
            fill: paint("fill").or(matches!(figure, Figure::Text { .. }).then_some(ink)),
            stroke: paint("stroke")
                .or(matches!(figure, Figure::Line { .. }).then_some(ink))
                .map(|color| (color, width)),
            figure,
        })
    }

    pub fn paint(&self, origin: Point<Pixels>, fonts: &Fonts, window: &mut Window, cx: &mut App) {
        let to = |[x, y]: [f32; 2]| origin + point(px(x), px(y));
        match &self.figure {
            Figure::Rect {
                at,
                size: [width, height],
                radius,
            } => self.quad(to(*at), *width, *height, *radius, window),
            Figure::Ellipse {
                at,
                size: [width, height],
            } if width == height => self.quad(to(*at), *width, *height, width / 2., window),
            Figure::Ellipse {
                at,
                size: [width, height],
            } => {
                // The usual four curves that look like an ellipse.
                let (rx, ry) = (width / 2., height / 2.);
                let (cx, cy) = (at[0] + rx, at[1] + ry);
                let (kx, ky) = (rx * 0.552_285, ry * 0.552_285);
                self.path(
                    &[
                        Pen::Move([cx + rx, cy]),
                        Pen::Bend([cx + rx, cy + ky, cx + kx, cy + ry, cx, cy + ry]),
                        Pen::Bend([cx - kx, cy + ry, cx - rx, cy + ky, cx - rx, cy]),
                        Pen::Bend([cx - rx, cy - ky, cx - kx, cy - ry, cx, cy - ry]),
                        Pen::Bend([cx + kx, cy - ry, cx + rx, cy - ky, cx + rx, cy]),
                        Pen::Close,
                    ],
                    to,
                    window,
                );
            }
            Figure::Line { from, to: end } => {
                self.path(&[Pen::Move(*from), Pen::Line(*end)], to, window)
            }
            Figure::Path(pens) => self.path(pens, to, window),
            Figure::Text {
                at,
                width,
                size,
                align,
            } => {
                let run = TextRun {
                    len: self.text.len(),
                    font: font(fonts.text.clone()),
                    color: self.fill.unwrap_or_default(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let text = self.text.replace(['\n', '\r'], " ").into();
                let line = window
                    .text_system()
                    .shape_line(text, px(*size), &[run], None);
                let room = px(*width) - line.width();
                let shift = match align {
                    TextAlign::Left => px(0.),
                    TextAlign::Center => room / 2.,
                    TextAlign::Right => room,
                };
                let place = to(*at) + point(shift, px(0.));
                let height = px(size * LEADING);
                // It fails only for a glyph that can't be drawn, which leaves a gap.
                let _ = line.paint(place, height, TextAlign::Left, None, window, cx);
            }
        }
    }

    fn quad(&self, at: Point<Pixels>, width: f32, height: f32, radius: f32, window: &mut Window) {
        let bounds = Bounds::new(at, size(px(width), px(height)));
        let mut quad = fill(bounds, self.fill.unwrap_or(transparent_black()))
            .corner_radii(px(radius.min(width / 2.).min(height / 2.)));
        if let Some((color, width)) = self.stroke {
            quad = quad.border_widths(px(width)).border_color(color);
        }
        window.paint_quad(quad);
    }

    fn path(&self, pens: &[Pen], to: impl Fn([f32; 2]) -> Point<Pixels>, window: &mut Window) {
        let mut draw = |mut path: PathBuilder, color: Hsla| {
            for pen in pens {
                match *pen {
                    Pen::Move(at) => path.move_to(to(at)),
                    Pen::Line(at) => path.line_to(to(at)),
                    Pen::Curve([cx, cy, x, y]) => path.curve_to(to([x, y]), to([cx, cy])),
                    Pen::Bend([ax, ay, bx, by, x, y]) => {
                        path.cubic_bezier_to(to([x, y]), to([ax, ay]), to([bx, by]))
                    }
                    Pen::Close => path.close(),
                }
            }
            // A path with no area has nothing to paint.
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        };
        if let Some(color) = self.fill {
            draw(PathBuilder::fill(), color);
        }
        if let Some((color, width)) = self.stroke {
            draw(PathBuilder::stroke(px(width)), color);
        }
    }
}

/// The key of the topmost shape at a point.
pub fn target(shapes: &[Shape], at: Point<Pixels>) -> Option<String> {
    let at = [f32::from(at.x), f32::from(at.y)];
    shapes
        .iter()
        .rev()
        .find(|shape| {
            let stroke = shape.stroke.map(|(_, width)| width);
            shape.figure.hit(at, shape.fill.is_some(), stroke)
        })
        .map(|shape| shape.key.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn figures_parse_or_are_refused() {
        assert_eq!(
            Figure::parse("rect -1 2 3 4 0"),
            Some(Figure::Rect {
                at: [-1., 2.],
                size: [3., 4.],
                radius: 0.
            })
        );
        assert!(Figure::parse("path M 0 0 L 4 0 Q 1 1 2 2 Z").is_some());
        for wrong in [
            "",
            "rect 1 2",
            "line 1 2 3 x",
            "path L 1 1",
            "path M 0 0 X",
            "ellipse 1 2 3 4 5",
            "text 0 0 1 1 middle",
        ] {
            assert_eq!(Figure::parse(wrong), None, "{wrong:?}");
        }
    }

    #[test]
    fn a_pointer_finds_what_is_painted_there() {
        let hit = |draw: &str, at: [f32; 2], filled, stroke| {
            Figure::parse(draw).unwrap().hit(at, filled, stroke)
        };
        assert!(hit("ellipse 0 0 20 10", [10., 5.], true, None));
        assert!(!hit("ellipse 0 0 20 10", [1., 1.], true, None));
        assert!(!hit("rect 0 0 50 50 0", [25., 25.], false, Some(1.)));
        assert!(hit("rect 0 0 50 50 0", [1., 25.], false, Some(1.)));
        assert!(hit("line 0 0 100 100", [50., 52.], false, Some(1.)));
        assert!(!hit("line 0 0 100 100", [50., 60.], false, Some(1.)));
        let triangle = "path M 0 0 L 40 0 L 0 40 Z";
        assert!(hit(triangle, [10., 10.], true, None));
        assert!(!hit(triangle, [35., 35.], true, None));
    }
}
