//! An animated picture of a run with steps, for a person to watch.
//!
//! The window's own frames have no display to be shown on, so each picture is
//! drawn as `capture` draws one. The pointer goes on top of it here, and the
//! application never sees it. Time in a film is counted in the film: a thing
//! takes as long as `pace` says, however long the machine took.

use crate::capture::Camera;
use crate::pace::{self, FRAME};
use crate::pointer::{self, Press};
use gpui::{BgraImage, Pixels, Point, Size, point};
use roc_gui_view::Held;
use roc_gui_wire::session::Session;
use std::cell::RefCell;
use std::io::BufWriter;
use std::path::PathBuf;
use std::rc::Rc;

/// How long a film shows the window before the first step, in milliseconds.
const START: u64 = 500;
/// To read what is new, where the specification says what to expect.
const READ: u64 = 1200;
/// After the last step.
const END: u64 = 2000;

/// Pixels across, whatever the size of the window. Two of these side by side
/// fill a page of 840 points on a screen with two pixels to a point.
const ACROSS: f32 = 840.;

/// APNG has 16 bits for how long a frame stays.
const LONGEST: u64 = 60_000;

/// RGB pixels in rows.
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<[u8; 3]>,
}

impl Picture {
    fn of(image: &BgraImage) -> Self {
        Self {
            width: image.size().width.0 as usize,
            height: image.size().height.0 as usize,
            pixels: image
                .pixels()
                .iter()
                .map(|&[b, g, r, _]| [r, g, b])
                .collect(),
        }
    }
}

/// The part of the picture that a frame changes. Pixels in it that stay are
/// clear, which makes the file much smaller.
struct Frame {
    left: usize,
    top: usize,
    width: usize,
    height: usize,
    pixels: Vec<[u8; 4]>,
    ms: u64,
}

pub struct Film {
    path: PathBuf,
    camera: Camera,
    scale: f32,
    /// The application, without the pointer.
    scene: Picture,
    /// The last frame.
    shown: Picture,
    frames: Vec<Frame>,
    /// Where the pointer is, once the steps have moved it.
    pointer: Point<Pixels>,
    /// Nobody sees the pointer while they type.
    hidden: bool,
    press: Press,
    /// There is something that nobody had the time to read.
    news: bool,
}

impl Film {
    pub fn begin(
        path: PathBuf,
        session: Rc<RefCell<Session>>,
        held: Held,
        size: Size<Pixels>,
    ) -> Result<Self, String> {
        let scale = ACROSS / f32::from(size.width);
        let mut camera = Camera::new(size, scale)?;
        let scene = Picture::of(&camera.take(session, held, None)?);
        let mut film = Self {
            path,
            camera,
            scale,
            shown: Picture {
                width: scene.width,
                height: scene.height,
                pixels: Vec::new(),
            },
            frames: Vec::new(),
            scene,
            pointer: point(size.width * 0.8, size.height * 0.85),
            hidden: false,
            press: Press::Up,
            news: true,
        };
        film.show(START);
        Ok(film)
    }

    /// Look at what the window shows now. Answers whether that is new.
    pub fn see(&mut self, session: Rc<RefCell<Session>>, held: Held) -> Result<bool, String> {
        let pointer = (!self.hidden).then_some(self.pointer);
        let scene = Picture::of(&self.camera.take(session, held, pointer)?);
        let is_new = scene != self.scene;
        self.scene = scene;
        self.news |= is_new;
        Ok(is_new)
    }

    /// Move the pointer over what was seen last, as a hand does.
    pub fn glide(&mut self, to: Point<Pixels>) {
        self.hidden = false;
        let from = self.pointer;
        for part in glide(to - from) {
            self.pointer = from + (to - from) * part;
            self.show(FRAME);
        }
        self.pointer = to;
    }

    /// Have the pointer there from the next picture on.
    pub fn follow(&mut self, to: Point<Pixels>) {
        self.pointer = to;
    }

    pub fn press(&mut self, press: Press) {
        self.press = press;
    }

    pub fn hide(&mut self) {
        self.hidden = true;
    }

    /// Leave a person the time to read what is new.
    pub fn read(&mut self) {
        if std::mem::take(&mut self.news) {
            self.show(READ);
        }
    }

    /// Show what was seen for this long: a new frame, or the last one for
    /// longer when nothing moved.
    pub fn show(&mut self, ms: u64) {
        let mut next = self.scene.clone();
        if !self.hidden {
            let tip = (self.pointer.x.into(), self.pointer.y.into());
            pointer::draw(&mut next, tip, self.scale, self.press);
        }
        if let Some(frame) = change(&self.shown, &next, ms) {
            self.shown = next;
            self.frames.push(frame);
        } else {
            let last = self.frames.last_mut().expect("the first one is new");
            last.ms += ms;
        }
    }

    pub fn end(mut self) -> Result<(), String> {
        self.show(END);
        self.write().map_err(|error| {
            let path = self.path.display();
            format!("can't write the film to {path}: {error}")
        })
    }

    fn write(&self) -> Result<(), Box<dyn std::error::Error>> {
        let file = BufWriter::new(std::fs::File::create(&self.path)?);
        let (width, height) = (self.shown.width as u32, self.shown.height as u32);
        let mut encoder = png::Encoder::new(file, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::High);
        // Most of a window is flat, where a filter only makes work.
        encoder.set_filter(png::Filter::NoFilter);
        encoder.set_animated(self.frames.len() as u32, 0)?;
        let mut writer = encoder.write_header()?;
        for (at, frame) in self.frames.iter().enumerate() {
            writer.set_frame_delay(frame.ms.min(LONGEST) as u16, 1000)?;
            if at > 0 {
                writer.reset_frame_position()?;
                writer.set_frame_dimension(frame.width as u32, frame.height as u32)?;
                writer.set_frame_position(frame.left as u32, frame.top as u32)?;
                writer.set_blend_op(png::BlendOp::Over)?;
            }
            writer.write_image_data(frame.pixels.as_flattened())?;
        }
        writer.finish()?;
        Ok(())
    }
}

/// Where a hand is on its way to the next thing.
fn glide(way: Point<Pixels>) -> Vec<f32> {
    let far = pace::length(way);
    if far < 1. {
        return Vec::new();
    }
    pace::parts((200. + far * 0.7).min(640.) as u64)
}

/// What makes one picture into the next, or `None` when they are equal.
/// Everything is new when there is nothing before.
fn change(before: &Picture, now: &Picture, ms: u64) -> Option<Frame> {
    let is_new = |at: usize| before.pixels.get(at) != Some(&now.pixels[at]);
    let columns = 0..now.width;
    let (mut left, mut right) = (now.width, 0);
    let (mut top, mut bottom) = (now.height, 0);
    for row in 0..now.height {
        let differs = |&column: &usize| is_new(row * now.width + column);
        if let Some(first) = columns.clone().find(differs) {
            let last = columns.clone().rfind(differs).expect("there is one");
            (left, right) = (left.min(first), right.max(last + 1));
            (top, bottom) = (top.min(row), row + 1);
        }
    }
    if left == now.width {
        return None;
    }
    let pixels = (top..bottom)
        .flat_map(|row| (left..right).map(move |column| row * now.width + column))
        .map(|at| match now.pixels[at] {
            [r, g, b] if is_new(at) => [r, g, b, 0xff],
            _ => [0; 4],
        })
        .collect();
    Some(Frame {
        left,
        top,
        width: right - left,
        height: bottom - top,
        pixels,
        ms,
    })
}
