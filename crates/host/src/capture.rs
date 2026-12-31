//! Pixels without a display. GPUI's headless windows have no glyph atlas, so
//! a capture opens an offscreen window that has a renderer and draws the live
//! tree there with the same view, scrolled, opened and focused as the first one
//! is. A picture does not show where the pointer is, and a film does.

use gpui::{
    AnyWindowHandle, App, AppContext, BgraImage, Empty, MouseMoveEvent, Pixels, PlatformInput,
    Point, Size, TestAppContext, VisualTestContext,
};
use roc_gui_view::{AppView, Held, Host};
use roc_gui_wire::batch::Effect;
use roc_gui_wire::session::Session;
use std::cell::RefCell;
use std::io::BufWriter;
use std::rc::Rc;

struct Still;

impl Host for Still {
    fn perform(&self, _: Effect, _: &mut App) {}
    fn fault(&self, reason: &str, _: &mut App) {
        eprintln!("roc-gui: {reason}");
    }

    fn primary_is_command(&self) -> bool {
        cfg!(target_os = "macos")
    }
}

/// An offscreen window that shows the live tree each time that it is asked.
pub struct Camera {
    cx: TestAppContext,
    window: AnyWindowHandle,
}

impl Camera {
    pub fn new(size: Size<Pixels>, scale: f32) -> Result<Self, String> {
        let cx = TestAppContext::builder()
            .with_text_system(gpui_platform::current_text_system())
            .with_renderer_factory(gpui_platform::current_headless_renderer)
            .build();
        let window: AnyWindowHandle = cx
            .open_headless_window(size, |_, cx| cx.new(|_| Empty))
            .map_err(|error| format!("{error:#}"))?
            .into();
        VisualTestContext::from_window(window, &cx).simulate_scale_factor_change(scale);
        Ok(Self { cx, window })
    }

    /// The pointer is somewhere only when a place for it is given.
    pub fn take(
        &mut self,
        session: Rc<RefCell<Session>>,
        held: Held,
        pointer: Option<Point<Pixels>>,
    ) -> Result<BgraImage, String> {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.replace_root(cx, |window, cx| {
                    AppView::still(session, Rc::new(Still), held, window, cx)
                });
                let image = window.capture_screenshot(cx)?;
                let Some(position) = pointer else {
                    return Ok(image);
                };
                // What is under the pointer is known once it has been drawn.
                let moved = MouseMoveEvent {
                    position,
                    ..Default::default()
                };
                window.dispatch_event(PlatformInput::MouseMove(moved), cx);
                window.capture_screenshot(cx)
            })
            .and_then(|taken| taken)
            .map_err(|error| format!("{error:#}"))
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        self.cx.quit();
    }
}

pub fn write(
    session: Rc<RefCell<Session>>,
    held: Held,
    size: Size<Pixels>,
    path: &str,
) -> Result<(), String> {
    let image = Camera::new(size, 2.)?.take(session, held, None)?;
    let rgba: Vec<u8> = image
        .pixels()
        .iter()
        .flat_map(|&[b, g, r, a]| [r, g, b, a])
        .collect();
    let file = std::fs::File::create(path).map_err(|error| error.to_string())?;
    let mut encoder = png::Encoder::new(
        BufWriter::new(file),
        image.size().width.0 as u32,
        image.size().height.0 as u32,
    );
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(&rgba))
        .map_err(|error| error.to_string())
}
