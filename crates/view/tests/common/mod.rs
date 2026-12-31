//! A program made of canned answers, shown in an offscreen window.
#![allow(dead_code)]

use gpui::{
    App, AppContext, Bounds, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, Point, ScrollDelta,
    ScrollEvent, Task, TestAppContext, WindowHandle, point, px, size,
};
use roc_gui_view::{AppView, Files, Given, Host};
use roc_gui_wire::batch::Effect;
use roc_gui_wire::build::Commands;
use roc_gui_wire::session::{Program, Session};
use std::cell::RefCell;
use std::rc::Rc;

/// What the program heard: node, handler and payload.
pub type Heard = Rc<RefCell<Vec<(u32, u32, Vec<u8>)>>>;

type Answer = Box<dyn FnMut(u32, u32, &[u8]) -> Vec<u8>>;

pub struct Script {
    pub mount: Vec<u8>,
    pub heard: Heard,
    pub answer: Answer,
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

    fn handles(&mut self, node: u32, handler: u32, record: &[u8], _: &[u64]) -> Vec<u8> {
        self.event(node, handler, record)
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
    files: bool,
    faults: Faults,
}

/// What stopped the application, once a test says that it expects a fault.
type Faults = Rc<RefCell<Option<Vec<String>>>>;

impl Host for Strict {
    fn perform(&self, effect: Effect, _: &mut App) {
        panic!("the view passed on {effect:?}");
    }

    fn fault(&self, reason: &str, _: &mut App) {
        match &mut *self.faults.borrow_mut() {
            Some(faults) => faults.push(reason.into()),
            None => panic!("{reason}"),
        }
    }

    fn may_take_files(&self) -> bool {
        self.files
    }

    /// The record names what a real host would open.
    fn receive(&self, files: Files, cx: &mut App) -> Task<Result<Given, String>> {
        let record = format!("{:?} {:?} {}", files.paths, files.filters, files.folders);
        let given = Given {
            record: record.into_bytes(),
            handles: Box::new(Vec::new),
        };
        cx.spawn(async move |_| Ok(given))
    }

    fn primary_is_command(&self) -> bool {
        self.command
    }
}

pub struct Bench {
    pub cx: TestAppContext,
    pub window: WindowHandle<AppView>,
    pub heard: Heard,
    faults: Faults,
}

impl Bench {
    pub fn new(
        mount: &Commands,
        answer: impl FnMut(u32, u32, &[u8]) -> Commands + 'static,
    ) -> Self {
        Self::with(false, mount, answer)
    }

    /// An application that may have files.
    pub fn with_files(
        mount: &Commands,
        answer: impl FnMut(u32, u32, &[u8]) -> Commands + 'static,
    ) -> Self {
        Self::make(false, true, mount, answer)
    }

    /// Say whether the person's primary shortcut key is Command.
    pub fn with(
        command: bool,
        mount: &Commands,
        answer: impl FnMut(u32, u32, &[u8]) -> Commands + 'static,
    ) -> Self {
        Self::make(command, false, mount, answer)
    }

    fn make(
        command: bool,
        files: bool,
        mount: &Commands,
        mut answer: impl FnMut(u32, u32, &[u8]) -> Commands + 'static,
    ) -> Self {
        let heard = Heard::default();
        let faults = Faults::default();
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
                        Rc::new(Strict {
                            command,
                            files,
                            faults: faults.clone(),
                        }),
                        window,
                        cx,
                    )
                })
            })
            .unwrap();
        let mut bench = Self {
            cx,
            window,
            heard,
            faults,
        };
        bench.draw();
        bench
    }

    /// Do something that stops the application, and answer what it says.
    pub fn stopped(&mut self, act: impl FnOnce(&mut Self)) -> Vec<String> {
        *self.faults.borrow_mut() = Some(Vec::new());
        act(self);
        self.faults.borrow().clone().unwrap()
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

    /// Press before a frame shows what the program made of an event.
    pub fn press_after(&mut self, node: u32, handler: u32, position: Point<Pixels>, clicks: usize) {
        self.cx
            .update_window(self.window.into(), |view, window, cx| {
                let view = view.downcast::<AppView>().expect("the application's view");
                view.update(cx, |view, cx| {
                    let result = view.session().borrow_mut().event(node, handler, &[]);
                    view.settle(result, window, cx);
                });
                let press = MouseDownEvent {
                    button: MouseButton::Left,
                    position,
                    modifiers: Modifiers::default(),
                    click_count: clicks,
                    first_mouse: false,
                };
                window.dispatch_event(PlatformInput::MouseDown(press), cx);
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

    /// Send window events, drawing after each as a person would see it.
    pub fn send(&mut self, events: impl IntoIterator<Item = PlatformInput>) {
        for event in events {
            self.cx
                .update_window(self.window.into(), |_, window, cx| {
                    window.dispatch_event(event, cx);
                })
                .unwrap();
            self.draw();
        }
    }

    /// Where the node with this wire id is, if it is drawn.
    pub fn place(&mut self, node: u32) -> Option<Bounds<Pixels>> {
        self.window
            .update(&mut self.cx, |view, _, _| {
                let key = view.session().borrow().tree().key(node)?;
                Some(view.place(key)?.bounds)
            })
            .unwrap()
    }

    /// The part of a node that a person can see and reach.
    pub fn reachable(&mut self, node: u32) -> Option<Bounds<Pixels>> {
        self.window
            .update(&mut self.cx, |view, window, _| {
                let key = view.session().borrow().tree().key(node)?;
                view.reachable(key, window)
            })
            .unwrap()
    }

    pub fn middle(&mut self, node: u32) -> Point<Pixels> {
        self.place(node).expect("the node is drawn").center()
    }

    pub fn down(&mut self, position: Point<Pixels>, clicks: usize) {
        self.send([
            moved(position, false),
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position,
                modifiers: Modifiers::default(),
                click_count: clicks,
                first_mouse: false,
            }),
        ]);
    }

    pub fn up(&mut self, position: Point<Pixels>) {
        self.send([PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position,
            modifiers: Modifiers::default(),
            click_count: 1,
        })]);
    }

    pub fn click_at(&mut self, position: Point<Pixels>) {
        self.down(position, 1);
        self.up(position);
    }

    pub fn click(&mut self, node: u32) {
        let at = self.middle(node);
        self.click_at(at);
    }

    /// Press at one place and let go at another.
    pub fn drag(&mut self, from: Point<Pixels>, to: Point<Pixels>) {
        self.down(from, 1);
        self.send([moved(from + (to - from) / 2., true), moved(to, true)]);
        self.up(to);
    }

    pub fn wheel(&mut self, position: Point<Pixels>, down: f32) {
        self.send([
            moved(position, false),
            PlatformInput::Scroll(ScrollEvent {
                position,
                delta: ScrollDelta::Pixels(point(px(0.), px(-down))),
                ..Default::default()
            }),
        ]);
    }

    /// Type text the way a keyboard does, a letter at a time.
    pub fn type_text(&mut self, text: &str) {
        for letter in text.chars() {
            let keystroke = Keystroke {
                key: letter.to_lowercase().to_string(),
                key_char: Some(letter.to_string()),
                ..Default::default()
            };
            self.cx
                .update_window(self.window.into(), |_, window, cx| {
                    window.dispatch_keystroke(keystroke, cx);
                })
                .unwrap();
            self.draw();
        }
    }

    /// What the program heard since the last call: handlers and texts.
    pub fn said(&mut self) -> Vec<(u32, String)> {
        self.heard
            .borrow_mut()
            .drain(..)
            .map(|(_, handler, bytes)| (handler, String::from_utf8_lossy(&bytes).into_owned()))
            .collect()
    }

    /// An attribute of a node as the tree has it.
    pub fn attr(&mut self, node: u32, name: &str) -> Option<String> {
        self.window
            .update(&mut self.cx, |view, _, _| {
                let session = view.session().borrow();
                let tree = session.tree();
                Some(tree.node(tree.key(node)?).attr(name)?.to_owned())
            })
            .unwrap()
    }
}

fn moved(position: Point<Pixels>, pressed: bool) -> PlatformInput {
    PlatformInput::MouseMove(MouseMoveEvent {
        position,
        pressed_button: pressed.then_some(MouseButton::Left),
        modifiers: Modifiers::default(),
    })
}

/// The payload kind of text.
pub const TEXT: u8 = 1;

/// A program whose answer to handler `h` is to set `attr` of `node` to what
/// it is told, for each `(h, node, attr)`.
pub fn echo(
    rules: &'static [(u32, u32, &'static str)],
) -> impl FnMut(u32, u32, &[u8]) -> Commands + 'static {
    move |_, handler, payload| {
        let mut out = Commands::new();
        for (_, node, attr) in rules.iter().filter(|rule| rule.0 == handler) {
            out.attr(*node, attr, Some(std::str::from_utf8(payload).unwrap()));
        }
        out
    }
}
