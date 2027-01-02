//! A list draws the rows in sight and asks the program for the rest.

mod common;

use common::{Bench, TEXT};
use gpui::{point, px};
use roc_gui_wire::build::Commands;

/// A row's node. Its height depends on its index, so that no guess is right.
fn row(out: &mut Commands, index: u32, before: u32) {
    let id = 100 + 4 * index;
    let height = (20 + index % 5 * 6).to_string();
    out.element(id, 2, before, "gui-row")
        .attr(id, "height", Some(&height))
        .element(id + 1, id, 0, "gui-button")
        .listen(id + 1, 9, "click")
        .text(id + 2, id + 1, 0, &format!("Row {index}"));
}

const COUNT: u32 = 10_000;

fn page(start: u32, end: u32) -> Commands {
    let mut out = Commands::new();
    out.element(1, 0, 0, "gui-window")
        .attr(1, "title", Some("Rows"))
        .element(2, 1, 0, "gui-list")
        .attr(2, "gap", Some("0"))
        .attr(2, "grow", Some("true"))
        .attr(2, "start", Some(&start.to_string()))
        .attr(2, "count", Some(&COUNT.to_string()))
        .listen_with(2, 7, "window", TEXT, 0);
    for index in start..end {
        row(&mut out, index, 0);
    }
    out
}

/// Gives the page that it is asked for.
fn rows() -> impl FnMut(u32, u32, &[u8]) -> Commands {
    let mut given = 0..40;
    move |_, handler, payload| {
        let mut out = Commands::new();
        if handler != 7 {
            return out;
        }
        let word = std::str::from_utf8(payload).unwrap();
        let (start, count) = word.split_once(' ').unwrap();
        let start: u32 = start.parse().unwrap();
        let next = start..start + count.parse::<u32>().unwrap();
        for index in given.clone().filter(|index| !next.contains(index)) {
            out.remove(100 + 4 * index);
        }
        let kept = given.start.max(next.start)..given.end.min(next.end);
        for index in next.clone().filter(|index| !kept.contains(index)) {
            let before = if index < kept.start && !kept.is_empty() {
                100 + 4 * kept.start
            } else {
                0
            };
            row(&mut out, index, before);
        }
        out.attr(2, "start", Some(&next.start.to_string()));
        given = next;
        out
    }
}

/// The rows in the window, as indices with their tops, once the program has
/// answered what the first frame asked for.
fn seen(bench: &mut Bench) -> Vec<(u32, f32)> {
    for _ in 0..4 {
        bench.draw();
    }
    (0..COUNT)
        .filter_map(|index| {
            let place = bench.place(100 + 4 * index)?;
            let inside = place.bottom() > px(0.) && place.top() < px(600.);
            inside.then(|| (index, f32::from(place.top())))
        })
        .collect()
}

/// The rows in sight cover the window with no gap, each as tall as it is.
fn covers(rows: &[(u32, f32)]) {
    assert!(rows[0].1 <= 0. && rows.len() > 10, "{rows:?}");
    for pair in rows.windows(2) {
        assert_eq!(pair[1].0, pair[0].0 + 1);
        assert_eq!(pair[1].1 - pair[0].1, (20 + pair[0].0 % 5 * 6) as f32);
    }
    let last = rows.last().unwrap();
    assert!(last.1 + (20 + last.0 % 5 * 6) as f32 >= 600.);
}

#[test]
fn a_long_list_draws_only_what_is_in_sight() {
    let mut bench = Bench::new(&page(0, 40), rows());
    covers(&seen(&mut bench));
    bench.drawn();
    let at = point(px(300.), px(300.));
    for _ in 0..30 {
        bench.wheel(at, 500.);
        covers(&seen(&mut bench));
    }
    assert!(bench.drawn().1 < 100, "rows out of sight are not drawn");
    let asked = bench.said().len();
    assert!((5..=30).contains(&asked), "asked for {asked} pages");
    // Sitting still asks for nothing.
    bench.draw();
    bench.draw();
    assert_eq!(bench.said(), []);
}

#[test]
fn rows_that_come_and_go_above_move_nothing() {
    let mut bench = Bench::new(&page(0, 60), |_, handler, _| {
        let mut out = Commands::new();
        match handler {
            11 => {
                out.remove(100).remove(104);
                out.attr(2, "count", Some(&(COUNT - 2).to_string()));
            }
            // A row above grows.
            12 => {
                out.attr(108, "height", Some("300"));
            }
            _ => {}
        }
        out
    });
    bench.wheel(point(px(300.), px(300.)), 333.);
    let before = seen(&mut bench);
    assert!(before[0].0 > 3);
    bench.tell(2, 11, &[]);
    assert_eq!(seen(&mut bench), before);
    bench.tell(2, 12, &[]);
    assert_eq!(seen(&mut bench), before);
}

#[test]
fn the_keyboard_reaches_every_row() {
    let mut bench = Bench::new(&page(0, 40), rows());
    bench.press("tab");
    assert_eq!(bench.focused(), Some(2));
    bench.press("end");
    let rows = seen(&mut bench);
    covers(&rows);
    assert_eq!(rows.last().unwrap().0, COUNT - 1);
    bench.press("home");
    assert_eq!(seen(&mut bench)[0], (0, 0.));
    bench.press("pagedown");
    assert!(seen(&mut bench)[0].0 > 5);
    bench.press("home");
    for _ in 0..50 {
        bench.press("tab");
    }
    assert_eq!(bench.focused(), Some(100 + 4 * 49 + 1));
    let button = bench.place(100 + 4 * 49 + 1).unwrap();
    assert!(button.top() >= px(0.) && button.bottom() <= px(600.));
}

#[test]
fn a_program_brings_a_row_into_view() {
    let mut answer = rows();
    let mut bench = Bench::new(&page(0, 40), move |node, handler, payload| match handler {
        11 => {
            let mut out = Commands::new();
            out.attr(2, "reveal", Some("5000"));
            out
        }
        _ => answer(node, handler, payload),
    });
    bench.tell(2, 11, &[]);
    bench.draw();
    let rows = seen(&mut bench);
    covers(&rows);
    assert!(rows.iter().any(|&(index, _)| index == 5000));
}

/// The program holds files and folders, which close when it goes.
#[test]
fn the_program_goes_with_its_window() {
    let mut bench = Bench::new(&page(0, 40), rows());
    seen(&mut bench);
    let Bench {
        cx, window, heard, ..
    } = bench;
    assert_eq!(std::rc::Rc::strong_count(&heard), 2);
    cx.update(|cx| window.update(cx, |_, window, _| window.remove_window()))
        .unwrap();
    cx.run_until_parked();
    assert_eq!(std::rc::Rc::strong_count(&heard), 1);
}

#[test]
fn a_shortcut_has_a_key_before_the_list_scrolls() {
    let mut mount = page(0, 40);
    mount
        .element(90, 1, 0, "gui-shortcut")
        .prop(90, 4, "pa-----9:ArrowDown")
        .listen_with(90, 40, "keydown", roc_gui_wire::event::kind::KEY, 16);
    let mut bench = Bench::new(&mount, rows());
    let heard = |bench: &Bench| {
        let heard = bench.heard.borrow();
        heard.iter().filter(|(_, id, _)| *id == 40).count()
    };
    for row_or_list in [2, 101] {
        bench.press("tab");
        assert_eq!(bench.focused(), Some(row_or_list));
        let before = heard(&bench);
        bench.press("down");
        assert_eq!(heard(&bench), before + 1);
        assert_eq!(seen(&mut bench)[0], (0, 0.));
    }
    bench.press("up");
    bench.press("pagedown");
    assert!(seen(&mut bench)[0].0 > 5);
}

/// Tall rows are few in sight, and the program is asked for few.
#[test]
fn a_list_of_tall_rows_asks_for_a_few() {
    let mut mount = Commands::new();
    mount
        .element(1, 0, 0, "gui-window")
        .element(2, 1, 0, "gui-list")
        .attr(2, "grow", Some("true"))
        .attr(2, "row-height", Some("200"))
        .attr(2, "start", Some("0"))
        .attr(2, "count", Some("1000"))
        .listen_with(2, 7, "window", TEXT, 0);
    let mut bench = Bench::new(&mount, |_, _, _| Commands::new());
    bench.draw();
    let asked = bench.heard.borrow().last().unwrap().2.clone();
    let asked = String::from_utf8(asked).unwrap();
    let (start, count) = asked.split_once(' ').unwrap();
    let count: u32 = count.parse().unwrap();
    assert_eq!(start, "0");
    assert!((8..=20).contains(&count), "asked for {count}");
}

/// A search and its end: the rows that are left and those that return say
/// nothing about where the list was.
#[test]
fn a_list_at_its_start_stays_there_when_it_gets_longer() {
    let mut bench = Bench::new(&page(0, 40), |_, handler, _| {
        let mut out = Commands::new();
        match handler {
            11 => {
                for index in (0..40).filter(|index| *index != 5) {
                    out.remove(100 + 4 * index);
                }
                out.attr(2, "count", Some("1"));
            }
            12 => {
                for index in 0..5 {
                    row(&mut out, index, 120);
                }
                for index in 6..40 {
                    row(&mut out, index, 0);
                }
                out.attr(2, "count", Some(&COUNT.to_string()));
            }
            _ => {}
        }
        out
    });
    let before = seen(&mut bench);
    assert_eq!(before[0], (0, 0.));
    bench.tell(2, 11, &[]);
    assert_eq!(seen(&mut bench), [(5, 0.)]);
    bench.tell(2, 12, &[]);
    assert_eq!(seen(&mut bench), before);
}

/// A wide list in a scroll across: a wheel that turns down moves the list and
/// leaves its columns where they are.
#[test]
fn a_wheel_down_does_not_scroll_across() {
    let mut mount = Commands::new();
    mount
        .element(1, 0, 0, "gui-window")
        .element(2, 1, 0, "gui-scroll")
        .attr(2, "axis", Some("across"))
        .attr(2, "grow", Some("true"))
        .element(3, 2, 0, "gui-list")
        .attr(3, "min-width", Some("4000"))
        .attr(3, "height", Some("fill"));
    for id in 10..60 {
        mount
            .element(id, 3, 0, "gui-row")
            .attr(id, "height", Some("40"));
    }
    let mut bench = Bench::new(&mount, |_, _, _| Commands::new());
    bench.draw();
    let before = bench.place(12).unwrap();
    bench.wheel(point(px(50.), px(50.)), 40.);
    bench.draw();
    let after = bench.place(12).unwrap();
    assert_eq!(after.origin.x, before.origin.x);
    assert!(after.origin.y < before.origin.y);
}

/// The bar along the bottom lies over nothing that a person has to press, and
/// takes no room once everything fits.
#[test]
fn the_last_row_is_above_the_bar_across() {
    let mut mount = Commands::new();
    mount
        .element(1, 0, 0, "gui-window")
        .element(2, 1, 0, "gui-scroll")
        .attr(2, "axis", Some("across"))
        .attr(2, "height", Some("100"))
        .element(3, 2, 0, "gui-list")
        .attr(3, "gap", Some("0"))
        .attr(3, "min-width", Some("4000"))
        .attr(3, "height", Some("fill"));
    for id in 10..20 {
        mount
            .element(id, 3, 0, "gui-row")
            .attr(id, "height", Some("40"));
    }
    let mut bench = Bench::new(&mount, |_, _, _| {
        let mut out = Commands::new();
        out.attr(3, "min-width", None);
        out
    });
    bench.draw();
    assert_eq!(bench.place(3).unwrap().size.height, px(88.));
    bench.wheel(point(px(50.), px(50.)), 4000.);
    bench.draw();
    assert_eq!(bench.place(19).unwrap().bottom(), px(88.));
    assert_eq!(bench.reachable(19).unwrap().size.height, px(40.));
    bench.tell(3, 7, &[]);
    bench.draw();
    assert_eq!(bench.place(3).unwrap().size.height, px(100.));
}

/// What a scroll hides lies over what is below the scroll, where a click would
/// land on something else.
#[test]
fn what_a_scroll_hides_is_out_of_reach() {
    let mut mount = Commands::new();
    mount
        .element(1, 0, 0, "gui-window")
        .element(2, 1, 0, "gui-scroll")
        .attr(2, "height", Some("100"))
        .attr(2, "gap", Some("0"))
        .element(3, 1, 0, "gui-button")
        .text(4, 3, 0, "Below");
    for id in 10..20 {
        mount
            .element(id, 2, 0, "gui-row")
            .attr(id, "height", Some("40"));
    }
    let mut bench = Bench::new(&mount, |_, _, _| Commands::new());
    bench.draw();
    // The scrollbar lies over the end of the row.
    let mut free = bench.place(10).unwrap();
    free.size.width -= px(12.);
    assert_eq!(bench.reachable(10), Some(free));
    // Half of the third row is in sight, and none of the fourth.
    assert_eq!(bench.reachable(12).unwrap().size.height, px(20.));
    assert!(bench.place(13).is_some());
    assert_eq!(bench.reachable(13), None);
    assert_eq!(bench.reachable(3), bench.place(3));
    bench.wheel(point(px(50.), px(50.)), 40.);
    bench.draw();
    assert_eq!(bench.reachable(10), None);
    free.origin.y = bench.place(12).unwrap().origin.y;
    assert_eq!(bench.reachable(12), Some(free));
}

#[test]
fn a_row_that_another_order_puts_out_of_sight_has_no_place() {
    let mut page = Commands::new();
    page.element(1, 0, 0, "gui-window")
        .element(2, 1, 0, "gui-list")
        .attr(2, "gap", Some("0"))
        .attr(2, "grow", Some("true"))
        .attr(2, "start", Some("0"))
        .attr(2, "count", Some("400"));
    for index in 0..400 {
        row(&mut page, index, 0);
    }
    // The first row becomes the last.
    let mut bench = Bench::new(&page, |_, _, _| {
        let mut out = Commands::new();
        out.move_before(100, 0);
        out
    });
    assert!(bench.place(100).is_some());
    bench.tell(105, 9, &[]);
    assert_eq!(bench.place(100), None);
    assert!(bench.place(104).is_some());
}
