//! The offscreen renderer draws real text without a display server.
use gpui::{
    AppContext, Context, IntoElement, ParentElement, Render, Styled, TestAppContext, Window, div,
    px, rgb, size,
};

struct Label;
impl Render for Label {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(rgb(0xffffff))
            .text_color(rgb(0x000000))
            .child("Offscreen")
    }
}

#[test]
fn text_reaches_the_pixels() {
    let mut cx = TestAppContext::builder()
        .with_text_system(gpui_platform::current_text_system())
        .with_renderer_factory(gpui_platform::current_headless_renderer)
        .build();
    let window = cx
        .open_headless_window(size(px(200.), px(40.)), |_, app| app.new(|_| Label))
        .unwrap();
    let image = cx.capture_screenshot(window.into()).unwrap();
    let dark = image
        .pixels()
        .iter()
        .filter(|p| p[0] < 96 && p[1] < 96 && p[2] < 96)
        .count();
    let light = image.pixels().iter().filter(|p| p[0] > 240).count();
    assert!(
        dark > 50 && light > 1000,
        "dark {dark}, light {light}, size {:?}",
        image.size()
    );
    cx.quit();
}
