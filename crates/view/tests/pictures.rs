//! A picture that a program sends as bytes reaches the pixels.

mod common;

use common::Bench;
use roc_gui_wire::build::Commands;

fn red_pixels(source: &str) -> usize {
    let mut mount = Commands::new();
    mount
        .element(1, 0, 0, "gui-window")
        .element(2, 1, 0, "gui-image")
        .attr(2, "label", Some("Red"))
        .attr(2, "width", Some("100"))
        .attr(2, "height", Some("100"))
        .attr(2, "fit", Some("fill"))
        .attr(2, "source", Some(source));
    let mut bench = Bench::new(&mount, |_, _, _| Commands::new());
    let shot = bench.cx.capture_screenshot(bench.window.into()).unwrap();
    let is_red = |[blue, green, red, _]: &&[u8; 4]| *red > 240 && *green < 16 && *blue < 16;
    shot.pixels().iter().filter(is_red).count()
}

#[test]
fn a_png_and_a_gif_are_drawn() {
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEElEQVR4nGP4z8AARAwQCgAf7gP9i18U1AAAAABJRU5ErkJggg==";
    let gif = "R0lGODlhAQABAIAAAP8AAAAAACwAAAAAAQABAAACAkQBADs=";
    for source in [png, gif] {
        assert!(red_pixels(source) >= 30_000);
    }
}

/// Its label stands in for a picture that nobody can read.
#[test]
fn a_broken_picture_is_not_drawn() {
    assert_eq!(red_pixels("iVBORw0KGgo="), 0);
}
