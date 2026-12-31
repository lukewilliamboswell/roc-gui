//! Starts the application on the page's canvas.

use crate::app::{App as Application, Module, sentence};
use gpui::{App, AppContext, ApplicationHandle, TitlebarOptions, WindowHandle, WindowOptions};
use gpui_platform_web::{CanvasFontFallback, WebBackendPreference, WebPlatform};
use roc_gui_view::{AppView, Host, WindowRequest, steps};
use roc_gui_wire::batch::Effect;
use roc_gui_wire::boot::{self, Declarations, Facts};
use roc_gui_wire::session::Session;
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use wasm_bindgen::prelude::*;

fn browser() -> Result<web_sys::Window, String> {
    web_sys::window().ok_or_else(|| "this module runs only in a page".into())
}

/// Say on the page that the application stopped, and why in the console.
fn show_fault(reason: &str) {
    web_sys::console::error_1(&format!("roc-gui: {reason}").into());
    let shown = || -> Option<()> {
        let document = web_sys::window()?.document()?;
        let notice = document.create_element("div").ok()?;
        notice.set_attribute("role", "alert").ok()?;
        notice.set_text_content(Some(&format!("The application stopped. {reason}")));
        document.body()?.append_child(&notice).ok()?;
        Some(())
    };
    shown();
}

#[derive(Default)]
struct Page {
    /// A stopped application still gets the page's input, and says so once.
    stopped: Cell<bool>,
}

impl Host for Page {
    fn perform(&self, effect: Effect, cx: &mut App) {
        match effect {
            Effect::Notice(text) => web_sys::console::log_1(&format!("roc-gui: {text}").into()),
            // There is no close button to guard before services land.
            Effect::Guard(_) => {}
            other => self.fault(&format!("this host has no service for {other:?}"), cx),
        }
    }

    fn fault(&self, reason: &str, _: &mut App) {
        if !self.stopped.replace(true) {
            show_fault(reason);
        }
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

/// What the program learns of its surroundings.
fn facts(declared: &Declarations) -> Result<Facts, String> {
    let window = browser()?;
    let navigator = window.navigator();
    let media = declared.media_queries.iter().map(|query| {
        let answer = window.match_media(query).ok().flatten();
        answer.is_some_and(|answer| answer.matches())
    });
    // The address within the site, as the browser's own router has it.
    let place = window.location();
    let url = [place.pathname(), place.search(), place.hash()]
        .into_iter()
        .collect::<Result<String, _>>()
        .map_err(sentence)?;
    let mut languages: Vec<String> = navigator
        .languages()
        .iter()
        .filter_map(|word| word.as_string())
        .filter(|word| (1..=boot::MAX_LANGUAGE_BYTES).contains(&word.len()))
        .take(boot::MAX_LANGUAGES)
        .collect();
    if languages.is_empty() {
        languages = Facts::default().languages;
    }
    let mut facts = Facts {
        url,
        online: navigator.on_line(),
        visible: window
            .document()
            .is_some_and(|page| page.visibility_state() == web_sys::VisibilityState::Visible),
        media: media.collect(),
        now_ms: js_sys::Date::now() as i64,
        languages,
        ..Facts::default()
    };
    window
        .crypto()
        .and_then(|crypto| crypto.get_random_values_with_u8_array(&mut facts.seed))
        .map_err(|error| format!("the browser has no entropy: {}", sentence(error)))?;
    Ok(facts)
}

fn session(app: Application) -> Result<Session, String> {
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
    let declared = Declarations::decode(&app.declarations().map_err(sentence)?)?;
    let boot = boot::encode(&declared, &facts(&declared)?)?;
    Session::mount(Box::new(Module::new(app)), &boot)
}

/// A running application, for the page and for the check that drives it.
/// It reads what the view shows. Input reaches the application only through
/// the canvas.
#[wasm_bindgen]
pub struct Running {
    session: Rc<RefCell<Session>>,
    window: Rc<Cell<Option<WindowHandle<AppView>>>>,
    application: ApplicationHandle,
}

#[wasm_bindgen]
impl Running {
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

/// Mount `app` and draw it on a canvas that fills the page. A browser lends
/// GPUI no fonts, so `fonts` are the files that the page brings.
#[wasm_bindgen]
pub fn start(app: Application, fonts: Vec<js_sys::Uint8Array>) -> Result<Running, String> {
    gpui_platform::web_init();
    // A debug build would otherwise log every shader expression.
    log::set_max_level(log::LevelFilter::Warn);
    let session = Rc::new(RefCell::new(session(app)?));
    let opened = Rc::new(Cell::new(None));
    let window = opened.clone();
    let drawn = session.clone();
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
            cx.new(|cx| AppView::new(drawn, Rc::new(Page::default()), window, cx))
        });
        cx.spawn(async move |_| match opening.await {
            Ok(handle) => opened.set(Some(handle)),
            Err(error) => show_fault(&format!("The window can't open: {error:#}")),
        })
        .detach();
    });
    Ok(Running {
        session,
        window,
        application,
    })
}
