//! A program made of canned answers, shown in an offscreen window.
#![allow(dead_code)]

use gpui::{
    App, AppContext, KeyDownEvent, KeyUpEvent, Keystroke, PlatformInput, TestAppContext,
    WindowHandle, px, size,
};
use roc_gui_view::{AppView, Host};
use roc_gui_wire::batch::Effect;
use roc_gui_wire::build::Commands;
use roc_gui_wire::session::{Program, Session};
use std::cell::RefCell;
use std::rc::Rc;

/// What the program heard: node, handler and payload.
pub type Heard = Rc<RefCell<Vec<(u32, u32, Vec<u8>)>>>;

pub struct Script {
    pub mount: Vec<u8>,
    pub heard: Heard,
    pub answer: Box<dyn FnMut(u32, u32, &[u8]) -> Vec<u8>>,
}

impl Program for Script {
    fn mount(&mut self, _: &[u8]) -> Vec<u8> {
        self.mount.clone()
    }

    fn event(&mut self, node: u32, handler: u32, payload: &[u8]) -> Vec<u8> {
        self.heard
            .borrow_mut()
            .push((node, handler, payload.to_vec()));
        (self.answer)(node, handler, payload)
    }

    fn handles(&mut self, _: u32, _: u32, _: &[u8], _: &[u64]) -> Vec<u8> {
        unreachable!()
    }

    fn collect(&mut self, _: u64, _: &[u8], _: &[u64]) {
        unreachable!()
    }

    fn settle(&mut self) -> Vec<u8> {
        unreachable!()
    }
}

/// A batch is a byte of flags and then commands.
fn batch(commands: &Commands) -> Vec<u8> {
    [&[0], commands.bytes()].concat()
}

struct Strict {
    command: bool,
}

impl Host for Strict {
    fn perform(&self, effect: Effect, _: &mut App) {
        panic!("the view passed on {effect:?}");
    }

    fn fault(&self, reason: &str, _: &mut App) {
        panic!("{reason}");
    }

    fn primary_is_command(&self) -> bool {
        self.command
    }
}

pub struct Bench {
    pub cx: TestAppContext,
    pub window: WindowHandle<AppView>,
    pub heard: Heard,
}

impl Bench {
    pub fn new(
        mount: &Commands,
        answer: impl FnMut(u32, u32, &[u8]) -> Commands + 'static,
    ) -> Self {
        Self::with(false, mount, answer)
    }

    /// Say whether the person's primary shortcut key is Command.
    pub fn with(
        command: bool,
        mount: &Commands,
        mut answer: impl FnMut(u32, u32, &[u8]) -> Commands + 'static,
    ) -> Self {
        let heard = Heard::default();
        let script = Script {
            mount: batch(mount),
            heard: heard.clone(),
            answer: Box::new(move |node, handler, payload| batch(&answer(node, handler, payload))),
        };
        let session = Session::mount(Box::new(script), &[]).unwrap();
        let cx = TestAppContext::builder()
            .with_text_system(gpui_platform::current_text_system())
            .with_renderer_factory(gpui_platform::current_headless_renderer)
            .build();
        let window = cx
            .open_headless_window(size(px(800.), px(600.)), |window, cx| {
                cx.new(|cx| {
                    AppView::new(
                        Rc::new(RefCell::new(session)),
                        Rc::new(Strict { command }),
                        window,
                        cx,
                    )
                })
            })
            .unwrap();
        let mut bench = Self { cx, window, heard };
        bench.draw();
        bench
    }

    pub fn draw(&mut self) {
        self.cx.run_until_parked();
        self.cx
            .update_window(self.window.into(), |_, window, cx| window.draw(cx))
            .unwrap();
        self.cx.run_until_parked();
    }

    /// Send an event to the node with this wire id, then draw.
    pub fn tell(&mut self, node: u32, handler: u32, payload: &[u8]) {
        self.window
            .update(&mut self.cx, |view, window, cx| {
                let result = view.session().borrow_mut().event(node, handler, payload);
                view.settle(result, window, cx);
            })
            .unwrap();
        self.draw();
    }

    /// Press and release a key, then draw.
    pub fn press(&mut self, keys: &'static str) {
        let keystroke = Keystroke::parse(keys).expect("a keystroke");
        self.cx
            .update_window(self.window.into(), |_, window, cx| {
                let down = PlatformInput::KeyDown(KeyDownEvent {
                    keystroke: keystroke.clone(),
                    is_held: false,
                    prefer_character_input: false,
                });
                window.dispatch_event(down, cx);
                window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
            })
            .unwrap();
        self.draw();
    }

    /// The wire id of the node that has focus.
    pub fn focused(&mut self) -> Option<u32> {
        self.window
            .update(&mut self.cx, |view, window, _| {
                let key = view.focused(window)?;
                view.session().borrow().tree().id(key)
            })
            .unwrap()
    }

    /// The views and elements of the largest frame since the last call.
    pub fn drawn(&mut self) -> (usize, usize) {
        self.window
            .update(&mut self.cx, |view, _, _| {
                let most = (view.made().most_views(), view.made().most());
                view.made().forget();
                most
            })
            .unwrap()
    }
}
