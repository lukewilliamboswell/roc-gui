//! Pixels without a display. GPUI's headless windows have no glyph atlas, so
//! a capture opens an offscreen window that has a renderer and draws the live
//! tree there with the same view, scrolled, opened and focused as the first one
//! is. Where the pointer is does not show.

use gpui::{App, AppContext, Pixels, Size, TestAppContext};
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

pub fn write(
    session: Rc<RefCell<Session>>,
    held: Held,
    view_size: Size<Pixels>,
    path: &str,
) -> Result<(), String> {
    let mut cx = TestAppContext::builder()
        .with_text_system(gpui_platform::current_text_system())
        .with_renderer_factory(gpui_platform::current_headless_renderer)
        .build();
    let window = cx
        .open_headless_window(view_size, |window, cx| {
            cx.new(|cx| AppView::still(session, Rc::new(Still), held, window, cx))
        })
        .map_err(|error| format!("{error:#}"))?;
    let image = cx
        .capture_screenshot(window.into())
        .map_err(|error| format!("{error:#}"))?;
    cx.quit();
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
