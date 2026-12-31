//! The pointer of a film. It is drawn on the picture, not in the window.

use crate::film::Picture;
pub use crate::pace::Press;

/// An arrow with its tip at the start, in points.
const ARROW: [(f32, f32); 7] = [
    (0., 0.),
    (0., 19.),
    (4.4, 15.),
    (7.2, 21.4),
    (10.4, 20.),
    (7.6, 13.8),
    (13.4, 13.8),
];
const RIM: f32 = 1.6;
const INK: [u8; 3] = [0x16, 0x16, 0x1a];
const PAPER: [u8; 3] = [0xff, 0xff, 0xff];
const PRESSED: [u8; 3] = [0xf5, 0x9e, 0x0b];

/// Draw the pointer with its tip at a place in the window. A film shows a
/// window smaller than it is, so `scale` is not the size of the arrow alone.
pub fn draw(picture: &mut Picture, tip: (f32, f32), scale: f32, press: Press) {
    let tip = (tip.0 * scale, tip.1 * scale);
    // As large on every film, since films are all as wide.
    const SIZE: f32 = 1.5;
    let radius = match press {
        Press::Up => 0.,
        Press::Down => 17. * SIZE,
        Press::Released => 23. * SIZE,
    };
    let strength = if press == Press::Down { 0.5 } else { 0.22 };
    let reach = 30. * SIZE;
    let span = |middle: f32, end: usize| {
        let from = (middle - reach).floor().max(0.) as usize;
        let to = (middle + reach).ceil().max(0.) as usize;
        from.min(end)..to.min(end)
    };
    for y in span(tip.1, picture.height) {
        for x in span(tip.0, picture.width) {
            // Points between pixels make edges smooth.
            const GRID: usize = 4;
            let (mut disc, mut rim, mut ink) = (0, 0, 0);
            for sub in 0..GRID * GRID {
                let part = |at: usize| (at as f32 + 0.5) / GRID as f32;
                let at = (
                    (x as f32 + part(sub % GRID) - tip.0) / SIZE,
                    (y as f32 + part(sub / GRID) - tip.1) / SIZE,
                );
                if at.0.hypot(at.1) * SIZE < radius {
                    disc += 1;
                }
                if inside(at) {
                    ink += 1;
                } else if near(at) {
                    rim += 1;
                }
            }
            let pixel = &mut picture.pixels[y * picture.width + x];
            let share = |count: usize| count as f32 / (GRID * GRID) as f32;
            mix(pixel, PRESSED, share(disc) * strength);
            mix(pixel, PAPER, share(rim + ink));
            if rim + ink > 0 {
                mix(pixel, INK, ink as f32 / (rim + ink) as f32);
            }
        }
    }
}

fn mix(under: &mut [u8; 3], over: [u8; 3], share: f32) {
    for (under, over) in under.iter_mut().zip(over) {
        *under = (f32::from(*under) * (1. - share) + f32::from(over) * share).round() as u8;
    }
}

fn edges() -> impl Iterator<Item = ((f32, f32), (f32, f32))> {
    (0..ARROW.len()).map(|at| (ARROW[at], ARROW[(at + 1) % ARROW.len()]))
}

fn inside((x, y): (f32, f32)) -> bool {
    let crossed = edges().filter(|&((ax, ay), (bx, by))| {
        (ay > y) != (by > y) && x < (bx - ax) * (y - ay) / (by - ay) + ax
    });
    crossed.count() % 2 == 1
}

fn near((x, y): (f32, f32)) -> bool {
    edges().any(|((ax, ay), (bx, by))| {
        let (dx, dy) = (bx - ax, by - ay);
        let along = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy)).clamp(0., 1.);
        (ax + along * dx - x).hypot(ay + along * dy - y) < RIM
    })
}
