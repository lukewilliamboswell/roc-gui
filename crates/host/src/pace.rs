//! How long things take in a film, in milliseconds. A run without a film does
//! not wait for any of this.

use gpui::{Pixels, Point};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Press {
    Up,
    Down,
    /// Just let go.
    Released,
}

/// Before the first step.
pub const START: u64 = 500;
/// One frame of a movement.
pub const FRAME: u64 = 40;
/// How long the pointer is held down for a click, and shows that it was.
pub const PRESS: u64 = 120;
pub const RELEASE: u64 = 120;
pub const LETTER: u64 = 50;
/// After an action, before the next one.
pub const AFTER: u64 = 200;
/// To read what is new, where the specification says what to expect.
pub const READ: u64 = 1200;
pub const END: u64 = 2000;
/// A longer wait for the clock is one jump.
const WAIT: u64 = 10_000;

/// Where a movement is at each of its frames, from 0 to 1. It starts and ends
/// slowly.
pub fn parts(ms: u64) -> Vec<f32> {
    let frames = ms.div_ceil(FRAME);
    let part = |at| at as f32 / frames as f32;
    (1..=frames)
        .map(|at| part(at) * part(at) * (3. - 2. * part(at)))
        .collect()
}

pub fn length(way: Point<Pixels>) -> f32 {
    f32::from(way.x).hypot(f32::from(way.y))
}

/// A drag, or a turn of the wheel. A longer way takes longer, up to a limit.
pub fn haul(way: Point<Pixels>) -> Vec<f32> {
    parts((320. + length(way) * 1.6).min(1400.) as u64)
}

/// The clock moves with the film.
pub fn ticks(ms: u64) -> Vec<u64> {
    if ms > WAIT {
        return vec![ms];
    }
    let mut ticks = vec![FRAME; (ms / FRAME) as usize];
    ticks.extend(Some(ms % FRAME).filter(|&rest| rest > 0));
    ticks
}
