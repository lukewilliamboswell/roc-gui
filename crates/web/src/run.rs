//! Starts the application on the page's canvas.

use crate::app::{App as Application, Module, sentence};
use crate::drops::Drops;
use crate::edges::{Edges, Jobs};
use crate::later;
use crate::mirror::Mirror;
use crate::services::{self, Leaving, Surroundings};
use gpui::{
    App, AppContext, ApplicationHandle, Task, TitlebarOptions, WindowHandle, WindowOptions,
};
use gpui_platform_web::{CanvasFontFallback, WebBackendPreference, WebPlatform};
use roc_gui_services::access::{Access, Feature};
use roc_gui_view::{AppView, Files, Given, Host, WindowRequest, steps};
use roc_gui_wire::batch::Effect;
use roc_gui_wire::boot::{self, Declarations};
use roc_gui_wire::session::Session;
use roc_gui_wire::tree::{Key, ROOT};
use roc_gui_workers::handles::{self, token::Token};
use roc_gui_workers::service::{Answer, Outbox, Services};
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use wasm_bindgen::prelude::*;

fn browser() -> Result<web_sys::Window, String> {
    web_sys::window().ok_or_else(|| "this module runs only in a page".into())
}

/// Say on the page that the application stopped, and why in the console.
fn show_fault(reason: &str) {
    crate::log(reason);
    let shown = || -> Option<()> {
        let document = web_sys::window()?.document()?;
        // Its controls would answer nothing.
        if let Some(mirror) = document.get_element_by_id(crate::mirror::MIRROR) {
            mirror.remove();
        }
        let notice = document.create_element("div").ok()?;
        notice.set_attribute("role", "alert").ok()?;
        notice.set_text_content(Some(&format!("The application stopped. {reason}")));
        document.body()?.append_child(&notice).ok()?;
        Some(())
    };
    shown();
}

/// What the page asks for beside its own canvas.
struct Page {
    services: Rc<RefCell<Services>>,
    app: Application,
    jobs: Jobs,
    leaving: Rc<Leaving>,
    access: Rc<Access>,
    drops: Rc<Drops>,
    /// A stopped application still gets the page's input, and says so once.
    stopped: Cell<bool>,
}

impl Page {
    /// Close the handles that the program let go of.
    fn settle(&self) -> Result<(), String> {
        let freed = self.app.freed().map_err(sentence)?;
        let (tokens, _) = freed.as_chunks::<8>();
        for &token in tokens {
            handles::drop_token(Token(u64::from_le_bytes(token)))?;
        }
        handles::publish_page();
        Ok(())
    }
}

impl Host for Page {
    fn perform(&self, effect: Effect, cx: &mut App) {
        let left = self.services.borrow_mut().perform(effect);
        match left {
            Ok(None) => {}
            Ok(Some(Effect::Notice(text))) => {
                web_sys::console::log_1(&format!("roc-gui: {text}").into());
            }
            Ok(Some(Effect::Guard(guards))) => self.leaving.guard(guards),
            Ok(Some(other)) => {
                self.fault(&format!("this host has no service for {other:?}"), cx);
            }
            Err(reason) => self.fault(&reason, cx),
        }
    }

    fn settled(&self) {
        if !self.stopped.get()
            && let Err(reason) = self.settle()
        {
            crate::log(&reason);
        }
    }

    fn fault(&self, reason: &str, _: &mut App) {
        if !self.stopped.replace(true) {
            self.services.borrow_mut().close();
            self.jobs.close();
            self.leaving.guard(false);
            show_fault(reason);
        }
    }

    fn may_take_files(&self) -> bool {
        self.access.declares_files()
    }

    fn receive(&self, files: Files, _: &mut App) -> Task<Result<Given, String>> {
        Task::ready(self.drops.receive(&files, self.access.files()))
    }

    /// Browsers name the platform in several ways, and only `userAgent` is in
    /// all of them.
    fn primary_is_command(&self) -> bool {
        browser()
            .and_then(|window| window.navigator().user_agent().map_err(|_| String::new()))
            .is_ok_and(|agent| {
                ["Mac", "iPhone", "iPad"]
                    .iter()
                    .any(|name| agent.contains(name))
            })
    }
}

/// The application with what it reaches.
struct Mounted {
    access: Rc<Access>,
    session: Session,
    services: Services,
    surroundings: Rc<Surroundings>,
}

/// Grants of what a browser lends to no page.
const LACKS: &[Feature] = &[
    Feature::Sqlite,
    Feature::Tcp,
    Feature::Programs,
    Feature::OpenFiles,
];

fn mount(
    app: &Application,
    leaving: &Rc<Leaving>,
    edges: Edges,
    jobs: &Jobs,
    outbox: &Arc<Outbox>,
) -> Result<Mounted, String> {
    let version = app.version().map_err(sentence)?;
    if version != roc_gui_wire::VERSION {
        return Err(format!(
            "the application speaks protocol {version} and this host {}",
            roc_gui_wire::VERSION
        ));
    }
    let problem = app.grants().map_err(sentence)?;
    if !problem.is_empty() {
        return Err(problem);
    }
    let access = Rc::new(Access::decode(&app.grant_table().map_err(sentence)?)?);
    access.check_offered(LACKS, "a browser")?;
    let declared = Rc::new(Declarations::decode(
        &app.declarations().map_err(sentence)?,
    )?);
    let mut services = Services::new(outbox.clone());
    let surroundings = services::open(
        &declared,
        access.clone(),
        leaving.clone(),
        edges,
        jobs.clone(),
        &mut services,
        outbox,
    )?;
    let boot = boot::encode(&declared, &surroundings.facts()?)?;
    let session = Session::mount(Box::new(Module::new(app.clone())), &boot)?;
    Ok(Mounted {
        access,
        session,
        services,
        surroundings,
    })
}

thread_local! {
    /// Gives the page the answers that wait. An outbox can be woken from any
    /// thread on other hosts, so what it holds may not be of this one.
    static DELIVER: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
}

/// Deliver soon. Now the page may be in the middle of a turn.
fn wake() {
    later::soon(|| {
        if let Some(deliver) = DELIVER.with_borrow(Clone::clone) {
            deliver();
        }
    });
}

/// Give the page every answer that waits, in one turn.
fn deliver(
    services: &RefCell<Services>,
    view: &mut AppView,
    window: &mut gpui::Window,
    cx: &mut gpui::Context<AppView>,
) {
    let answers = services.borrow_mut().take();
    if answers.is_empty() {
        return;
    }
    let answers: Vec<_> = answers.into_iter().map(Answer::into_record).collect();
    let result = view.session().borrow_mut().answers(
        answers
            .iter()
            .map(|(id, record, handles)| (*id, &record[..], &handles[..])),
    );
    view.settle(result, window, cx);
}

/// Hear of it when the browser's window or its colors change.
fn watch(surroundings: Rc<Surroundings>) -> Result<(), JsValue> {
    let window = browser()?;
    let looks = Closure::<dyn Fn()>::new(move || surroundings.looks()).into_js_value();
    window.add_event_listener_with_callback("resize", looks.unchecked_ref())?;
    if let Some(dark) = window.match_media("(prefers-color-scheme: dark)")? {
        dark.add_event_listener_with_callback("change", looks.unchecked_ref())?;
    }
    Ok(())
}

/// A running application, for the page and for the check that drives it.
/// It reads what the view shows. Input reaches the application only through
/// the canvas.
#[wasm_bindgen]
pub struct Running {
    session: Rc<RefCell<Session>>,
    window: Rc<Cell<Option<WindowHandle<AppView>>>>,
    application: ApplicationHandle,
    mirror: Rc<Mirror>,
    services: Rc<RefCell<Services>>,
}

#[wasm_bindgen]
impl Running {
    /// How many requests the page made, and how many are open.
    pub fn requests(&self) -> Vec<f64> {
        let services = self.services.borrow();
        vec![services.asked() as f64, services.open() as f64]
    }

    /// How many handles are open.
    pub fn handles(&self) -> u32 {
        handles::open().iter().map(|&(_, count)| count).sum()
    }

    /// Whether the window is open. Graphics start after `start` returns.
    #[wasm_bindgen(getter)]
    pub fn open(&self) -> bool {
        self.window.get().is_some()
    }

    /// The tree, as the `tree` step prints it.
    pub fn tree(&self) -> String {
        let session = self.session.borrow();
        steps::outline(session.tree(), &steps::top(session.tree()))
    }

    /// The counters, as the `counters` step prints them.
    pub fn counters(&self) -> String {
        let session = self.session.borrow();
        let totals = session.totals();
        format!(
            "turns {} commands {} bytes {} changed {} nodes {}",
            totals.turns,
            totals.commands,
            totals.command_bytes,
            totals.nodes_changed,
            session.tree().len()
        )
    }

    /// What the view tells assistive technology of what is in sight, an
    /// element to a line. The check compares the browser's accessibility tree
    /// with it.
    pub fn spoken(&self) -> Result<String, String> {
        let window = self.window.get().ok_or("the window is not open")?;
        self.application
            .try_update(|cx| {
                window.update(cx, |view, window, _| {
                    let mut outline = Outline {
                        view,
                        window,
                        out: String::new(),
                    };
                    if view.focus_point(window).is_none() {
                        outline.out.push_str("focus is on no control\n");
                    }
                    outline.all(&view.in_sight(ROOT, window), 0);
                    outline.out
                })
            })
            .map_err(|error| error.to_string())?
            .map_err(|error| error.to_string())
    }

    /// How often the mirror for assistive technology changed the page.
    #[wasm_bindgen(getter)]
    pub fn writes(&self) -> f64 {
        self.mirror.writes() as f64
    }

    /// The left, top, width and height, in CSS pixels, of the one element
    /// with this role and name.
    pub fn place(&self, role: &str, name: &str) -> Result<Vec<f32>, String> {
        let window = self.window.get().ok_or("the window is not open")?;
        let at = steps::Locator::named(role, name);
        let place = self
            .application
            .try_update(|cx| {
                window.update(cx, |view, window, _| {
                    let found = view.find(&at, window).keys;
                    match found[..] {
                        [key] => view
                            .place(key)
                            .ok_or_else(|| format!("{role} {name:?} is not drawn")),
                        _ => Err(format!(
                            "{} elements are a {role} named {name:?}",
                            found.len()
                        )),
                    }
                })
            })
            .map_err(|error| error.to_string())?
            .map_err(|error| error.to_string())??;
        let bounds = place.bounds;
        Ok(vec![
            bounds.origin.x.into(),
            bounds.origin.y.into(),
            bounds.size.width.into(),
            bounds.size.height.into(),
        ])
    }
}

/// What is spoken, in the words that `web/accessible.mjs` has for the
/// browser's accessibility tree.
struct Outline<'a> {
    view: &'a AppView,
    window: &'a gpui::Window,
    out: String,
}

impl Outline<'_> {
    fn line(&mut self, depth: usize, role: &str, name: &str, more: &str) {
        let (indent, name) = ("  ".repeat(depth), steps::escape(name));
        self.out
            .push_str(&format!("{indent}{role} \"{name}\"{more}\n"));
    }

    fn all(&mut self, keys: &[Key], depth: usize) {
        for &key in keys {
            self.node(key, depth);
        }
    }

    fn node(&mut self, key: Key, mut depth: usize) {
        let spoken = self.view.spoken(key).unwrap_or_default();
        let inside = self.view.in_sight(key, self.window);
        let (role, name) = (spoken.role, spoken.name.as_str());
        if spoken.row.is_some() {
            self.line(depth, "row", "", "");
            depth += 1;
        }
        let mut more = String::new();
        let shown = spoken.value.as_deref().filter(|value| !value.is_empty());
        let hint =
            Some(spoken.placeholder.as_str()).filter(|hint| role == "select" && !hint.is_empty());
        if let Some(value) = shown.or(hint) {
            more.push_str(&format!(" value={}", steps::escape(value)));
        }
        let focused = self.view.focus_point(self.window) == Some(key);
        for (word, state) in [
            ("checked", spoken.checked),
            ("pressed", spoken.pressed),
            ("selected", spoken.selected),
            ("expanded", spoken.expanded),
            ("disabled", (!spoken.enabled).then_some(true)),
            ("read-only", spoken.read_only.then_some(true)),
            ("focused", focused.then_some(true)),
        ] {
            if let Some(state) = state {
                more.push_str(&format!(" {word}={state}"));
            }
        }
        match (role, &inside[..]) {
            ("" | "group" | "popover", all) if name.is_empty() => self.all(all, depth),
            ("popover", [beside, panel @ ..]) => {
                self.line(depth, "group", name, &more);
                self.node(*beside, depth + 1);
                if !panel.is_empty() {
                    self.line(depth + 1, "dialog", name, "");
                    self.all(panel, depth + 2);
                }
            }
            // A split stands between its panes and does not hold them.
            ("split", [first, others @ ..]) => {
                self.node(*first, depth);
                self.line(depth, role, name, &more);
                self.all(others, depth);
            }
            // Neither does a button hold the choices that it opens.
            ("select" | "menu", choices) => {
                self.line(depth, role, name, &more);
                if !choices.is_empty() {
                    self.line(depth, "choices", name, "");
                    self.all(choices, depth + 1);
                }
            }
            (_, all) => {
                self.line(depth, role, name, &more);
                self.all(all, depth + 1);
            }
        }
        if spoken.closable {
            self.line(depth, "button", &format!("Close {name}"), "");
        }
    }
}

/// Mount `app` and draw it on a canvas that fills the page. A browser lends
/// GPUI no fonts, so `fonts` are the files that the page brings. `edges` and
/// `jobs` do what the services need of the browser.
#[wasm_bindgen]
pub fn start(
    app: Application,
    edges: Edges,
    jobs: Jobs,
    fonts: Vec<js_sys::Uint8Array>,
) -> Result<Running, String> {
    gpui_platform::web_init();
    // A debug build would otherwise log every shader expression.
    log::set_max_level(log::LevelFilter::Warn);
    let outbox = Outbox::new(wake);
    let leaving = Rc::new(Leaving::new());
    let page_edges = edges.clone();
    let mounted = mount(&app, &leaving, edges, &jobs, &outbox)?;
    let takes_files = mounted.access.declares_files();
    watch(mounted.surroundings).map_err(sentence)?;
    let session = Rc::new(RefCell::new(mounted.session));
    let services = Rc::new(RefCell::new(mounted.services));
    let drops = Rc::new(Drops::default());
    let page = Rc::new(Page {
        services: services.clone(),
        app,
        jobs,
        leaving,
        access: mounted.access,
        drops: drops.clone(),
        stopped: Cell::new(false),
    });
    let opened = Rc::new(Cell::new(None));
    let window = opened.clone();
    let drawn = session.clone();
    let mirror = Mirror::new(opened.clone()).map_err(sentence)?;
    let follower = mirror.clone();
    // The browser draws the emoji and the Chinese, Japanese and Korean text
    // that the page's fonts lack.
    let platform = WebPlatform::new_with_backend_and_font_fallback(
        false,
        WebBackendPreference::Auto,
        CanvasFontFallback::EmojiAndCjk,
    );
    let application = gpui::Application::with_platform(Rc::new(platform)).run_embedded(move |cx| {
        let fonts = fonts.iter().map(|font| Cow::Owned(font.to_vec())).collect();
        if let Err(error) = cx.text_system().add_fonts(fonts) {
            return show_fault(&format!("The page's fonts can't be used: {error:#}"));
        }
        let title = WindowRequest::of(drawn.borrow().tree()).title;
        let options = WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some(title.into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        let opening = cx.open_window(options, |window, cx| {
            cx.new(|cx| {
                let mut view = AppView::new(drawn, page, window, cx);
                view.follow(
                    move |view, window, cx| follower.follow(view, window, cx),
                    cx,
                );
                view
            })
        });
        cx.spawn(async move |_| match opening.await {
            Ok(handle) => {
                opened.set(Some(handle));
                wake();
            }
            Err(error) => show_fault(&format!("The window can't open: {error:#}")),
        })
        .detach();
    });
    mirror.listen(application.clone()).map_err(sentence)?;
    if takes_files {
        drops.listen(&page_edges, application.clone(), window.clone())?;
    }
    let (asked, shown, running) = (services.clone(), window.clone(), application.clone());
    DELIVER.set(Some(Rc::new(move || {
        let Some(window) = shown.get() else { return };
        let delivered = running.try_update(|cx| {
            window.update(cx, |view, window, cx| deliver(&asked, view, window, cx))
        });
        if !matches!(delivered, Ok(Ok(()))) {
            crate::log("answers wait, and the window does not take them");
        }
    })));
    Ok(Running {
        session,
        window,
        application,
        mirror,
        services,
    })
}

/// The media type that a file's name says, or nothing.
#[wasm_bindgen(js_name = mediaType)]
pub fn media_type(name: &str) -> String {
    roc_gui_services::page_files::mime(name)
}
