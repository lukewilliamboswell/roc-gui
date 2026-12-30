//! Starts the application, in a window or without one, and runs its steps.
//! Both ways open the same view on the same session and send it the same
//! input events.

use crate::abi::{self, Engine};
use crate::{EXIT_FAILED, EXIT_FAULT, EXIT_USAGE};
use gpui::{
    App, AppContext, AsyncApp, Bounds, KeyDownEvent, KeyUpEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PlatformInput, Task, TitlebarOptions, Window, WindowBounds,
    WindowHandle, WindowOptions, px, size,
};
use roc_gui_view::steps::{self, Step};
use roc_gui_view::{AppView, Host, WindowRequest, semantics};
use roc_gui_wire::batch::Effect;
use roc_gui_wire::boot::{self, Declarations, Facts};
use roc_gui_wire::session::Session;
use roc_gui_wire::tree::Key;
use roc_gui_workers::counters::COUNTERS;
use roc_gui_workers::grants::Grants;
use roc_gui_workers::handles;
use roc_gui_workers::pool::Pool;
use roc_gui_workers::requests::{self, Workers};
use roc_gui_workers::service::{Answer, Outbox, Services};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const USAGE: &str = "options:
  --headless    run without a display
  --steps       read steps from standard input, run them and quit";

struct Options {
    headless: bool,
    steps: Option<Vec<Step>>,
}

fn options() -> Result<Options, String> {
    let mut out = Options {
        headless: false,
        steps: None,
    };
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--headless" => out.headless = true,
            "--steps" => {
                let text =
                    std::io::read_to_string(std::io::stdin()).map_err(|error| error.to_string())?;
                out.steps = Some(steps::parse(&text)?);
            }
            other => return Err(format!("unknown option {other:?}\n{USAGE}")),
        }
    }
    Ok(out)
}

/// What the page asks for beside its own window.
struct Native {
    services: RefCell<Services>,
}

impl Host for Native {
    fn perform(&self, effect: Effect, cx: &mut App) {
        let left = self.services.borrow_mut().perform(effect);
        match left {
            Ok(None) => {}
            Ok(Some(Effect::Notice(text))) => eprintln!("roc-gui: {text}"),
            // There is no close button to guard before services land.
            Ok(Some(Effect::Guard(_))) => {}
            Ok(Some(other)) => {
                self.fault(&format!("this host has no service for {other:?}"), cx);
            }
            Err(reason) => self.fault(&reason, cx),
        }
    }

    fn settled(&self) {
        handles::publish_page();
    }

    fn fault(&self, reason: &str, _: &mut App) {
        eprintln!("roc-gui: {reason}");
        std::process::exit(EXIT_FAULT);
    }
}

/// What the program learns of its surroundings. A run with steps gets fixed
/// facts, so that it repeats exactly.
fn facts(declared: &Declarations, fixed: bool) -> Result<Facts, String> {
    let mut facts = Facts {
        media: vec![false; declared.media_queries.len()],
        ..Facts::default()
    };
    if !fixed {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "the clock is set before 1970")?;
        facts.now_ms = now.as_millis() as i64;
        getrandom::fill(&mut facts.seed)
            .map_err(|error| format!("the system has no entropy: {error}"))?;
    }
    Ok(facts)
}

/// The application and the services that its grants allow.
struct Mounted {
    session: Session,
    services: Services,
    workers: Option<Rc<Workers>>,
    /// Gets a message when answers wait.
    answered: async_channel::Receiver<()>,
}

fn mount(fixed: bool) -> Result<Mounted, String> {
    let version = abi::version();
    if version != roc_gui_wire::VERSION {
        return Err(format!(
            "the application speaks protocol {version} and this host {}",
            roc_gui_wire::VERSION
        ));
    }
    let grants = Grants::decode(&abi::grants()?)?;
    let declared = Declarations::decode(&abi::declarations())?;
    abi::register_grants();
    let facts = facts(&declared, fixed)?;
    let (wake, answered) = async_channel::bounded(1);
    let outbox = Outbox::new(move || {
        // A full channel wakes the page already.
        let _ = wake.try_send(());
    });
    let mut services = Services::new(outbox.clone());
    let workers = if grants.workers {
        let facts = if fixed {
            job_facts(&facts)
        } else {
            requests::Facts::System
        };
        // One core is left for the page.
        let cores = std::thread::available_parallelism().map_or(2, |cores| cores.get());
        let pool = Pool::start(cores.saturating_sub(1))
            .map_err(|error| format!("can't start the threads for jobs: {error}"))?;
        let jobs = Box::new(abi::Jobs);
        let workers = Rc::new(Workers::new(Arc::new(pool), jobs, grants, facts, outbox));
        services.add(&requests::KINDS, workers.clone());
        Some(workers)
    } else {
        None
    };
    let session = Session::mount(Box::<Engine>::default(), &boot::encode(&declared, &facts)?)?;
    Ok(Mounted {
        session,
        services,
        workers,
        answered,
    })
}

fn job_facts(facts: &Facts) -> requests::Facts {
    requests::Facts::Fixed {
        now_ms: u64::try_from(facts.now_ms).unwrap_or(0),
        seed: facts.seed,
    }
}

/// Give the page every answer that waits, in one turn.
fn deliver(
    native: &Native,
    view: &mut AppView,
    window: &mut Window,
    cx: &mut gpui::Context<AppView>,
) {
    let answers: Vec<_> = native
        .services
        .borrow_mut()
        .take()
        .into_iter()
        .map(Answer::into_record)
        .collect();
    if answers.is_empty() {
        return;
    }
    let result = view.session().borrow_mut().answers(
        answers
            .iter()
            .map(|(id, record, handles)| (*id, &record[..], &handles[..])),
    );
    view.settle(result, window, cx);
}

/// End the jobs, once the page is gone. The error says what they left behind.
fn close(workers: Option<Rc<Workers>>) -> Result<(), String> {
    let Some(workers) = workers else {
        return Ok(());
    };
    workers.close();
    let open = handles::settle(Duration::from_secs(1));
    if let Some((kind, count)) = open.first() {
        return Err(format!("{count} handles of kind {kind} are still open"));
    }
    let (allocated, freed) = (COUNTERS.allocations.get(), COUNTERS.frees.get());
    if allocated != freed {
        return Err(format!(
            "worker jobs made {allocated} allocations and freed {freed}"
        ));
    }
    Ok(())
}

pub fn main() -> i32 {
    let options = match options() {
        Ok(options) => options,
        Err(message) => {
            eprintln!("roc-gui: {message}");
            return EXIT_USAGE;
        }
    };
    let mounted = match mount(options.steps.is_some()) {
        Ok(mounted) => mounted,
        Err(message) => {
            eprintln!("roc-gui: {message}");
            return EXIT_FAULT;
        }
    };
    let Mounted {
        session,
        services,
        workers,
        answered,
    } = mounted;
    let session = Rc::new(RefCell::new(session));
    let native = Rc::new(Native {
        services: RefCell::new(services),
    });
    let status = Rc::new(Cell::new(0));
    let result = status.clone();
    let application = if options.headless {
        gpui_platform::headless()
    } else {
        gpui_platform::application()
    };
    application.run(move |cx| {
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let opening = open(session, native.clone(), cx);
        cx.spawn(async move |cx| {
            let window = match opening.await {
                Ok(window) => window,
                Err(error) => {
                    eprintln!("roc-gui: can't open a window: {error:#}");
                    result.set(EXIT_FAULT);
                    return cx.update(|cx| cx.quit());
                }
            };
            let host = native.clone();
            cx.spawn(async move |cx| {
                while answered.recv().await.is_ok() {
                    let delivered =
                        window.update(cx, |view, window, cx| deliver(&host, view, window, cx));
                    if delivered.is_err() {
                        break;
                    }
                }
            })
            .detach();
            let Some(steps) = options.steps else {
                return;
            };
            for (at, step) in steps.iter().enumerate() {
                if let Err(error) = perform(step, &native, window, cx).await {
                    eprintln!("step {}: {error}", at + 1);
                    result.set(EXIT_FAILED);
                    break;
                }
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    if let Err(left) = close(workers) {
        eprintln!("roc-gui: {left}");
        if status.get() == 0 {
            return EXIT_FAULT;
        }
    }
    status.get()
}

fn open(
    session: Rc<RefCell<Session>>,
    native: Rc<Native>,
    cx: &mut App,
) -> Task<anyhow::Result<WindowHandle<AppView>>> {
    let request = WindowRequest::of(session.borrow().tree());
    let bounds = Bounds::centered(None, size(px(request.width), px(request.height)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some(request.title.into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    cx.open_window(options, |window, cx| {
        cx.new(|cx| AppView::new(session, native, window, cx))
    })
}

/// Wait until the window has drawn everything that changed.
async fn drawn(window: WindowHandle<AppView>, cx: &mut AsyncApp) -> Result<(), String> {
    let (sent, received) = async_channel::bounded(1);
    window
        .update(cx, |_, window, _| {
            window.on_next_frame(move |window, _| {
                // The callbacks run before their frame is drawn.
                window.on_next_frame(move |_, _| {
                    let _ = sent.try_send(());
                });
            });
        })
        .map_err(|error| error.to_string())?;
    received
        .recv()
        .await
        .map_err(|_| "the window closed".to_owned())
}

fn one(session: &Session, role: &str, name: &str) -> Result<Key, String> {
    match semantics::find(session.tree(), role, name)[..] {
        [key] => Ok(key),
        [] => Err(format!("no {role} is named {name:?}")),
        ref many => Err(format!(
            "{} elements are a {role} named {name:?}",
            many.len()
        )),
    }
}

async fn perform(
    step: &Step,
    native: &Native,
    window: WindowHandle<AppView>,
    cx: &mut AsyncApp,
) -> Result<(), String> {
    drawn(window, cx).await?;
    match step {
        Step::Click { role, name } => {
            let position = window
                .update(cx, |view, _, _| {
                    let key = one(&view.session().borrow(), role, name)?;
                    view.place(key)
                        .map(|place| place.bounds.center())
                        .ok_or_else(|| format!("{role} {name:?} is not drawn"))
                })
                .map_err(|error| error.to_string())??;
            let modifiers = Default::default();
            let events = [
                PlatformInput::MouseMove(MouseMoveEvent {
                    position,
                    pressed_button: None,
                    modifiers,
                }),
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Left,
                    position,
                    modifiers,
                    click_count: 1,
                    first_mouse: false,
                }),
                PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Left,
                    position,
                    modifiers,
                    click_count: 1,
                }),
            ];
            send(window, cx, events)
        }
        Step::Press(keystroke) => {
            let events = [
                PlatformInput::KeyDown(KeyDownEvent {
                    keystroke: keystroke.clone(),
                    is_held: false,
                    prefer_character_input: false,
                }),
                PlatformInput::KeyUp(KeyUpEvent {
                    keystroke: keystroke.clone(),
                }),
            ];
            send(window, cx, events)
        }
        Step::Expect { role, name, count } => read(window, cx, |view| {
            let found = semantics::find(view.session().borrow().tree(), role, name).len();
            if found == *count {
                Ok(())
            } else {
                Err(format!(
                    "{found} elements, not {count}, are a {role} named {name:?}"
                ))
            }
        }),
        Step::ExpectEnabled {
            role,
            name,
            enabled,
        } => read(window, cx, |view| {
            let session = view.session().borrow();
            let key = one(&session, role, name)?;
            let is = semantics::enabled(session.tree().node(key));
            if is == *enabled {
                Ok(())
            } else {
                Err(format!("{role} {name:?} has enabled {is}"))
            }
        }),
        Step::Tree => read(window, cx, |view| {
            print!("{}", semantics::dump(view.session().borrow().tree()));
            Ok(())
        }),
        Step::Counters => read(window, cx, |view| {
            let session = view.session().borrow();
            let totals = session.totals();
            println!(
                "turns {} commands {} bytes {} changed {} nodes {}",
                totals.turns,
                totals.commands,
                totals.command_bytes,
                totals.nodes_changed,
                session.tree().len()
            );
            Ok(())
        }),
        Step::Work => {
            for (name, count) in COUNTERS.all() {
                println!("{name} {count}");
            }
            Ok(())
        }
        Step::Answered => {
            let started = Instant::now();
            loop {
                let open = native.services.borrow().open();
                if open == 0 {
                    return Ok(());
                }
                if started.elapsed() > PATIENCE {
                    return Err(format!("{open} requests have no answer yet"));
                }
                pause(LOOK, cx).await;
            }
        }
        Step::Wait(ms) => {
            pause(Duration::from_millis(*ms), cx).await;
            Ok(())
        }
        Step::Capture(path) => {
            let (session, view_size) = window
                .update(cx, |view, window: &mut Window, _| {
                    (view.session().clone(), window.viewport_size())
                })
                .map_err(|error| error.to_string())?;
            capture(session, view_size, path)
        }
    }
}

/// How long a step waits for answers, and how often it looks.
const PATIENCE: Duration = Duration::from_secs(60);
const LOOK: Duration = Duration::from_millis(5);

async fn pause(time: Duration, cx: &mut AsyncApp) {
    cx.background_executor().timer(time).await;
}

#[cfg(feature = "capture")]
fn capture(
    session: Rc<RefCell<Session>>,
    view_size: gpui::Size<gpui::Pixels>,
    path: &str,
) -> Result<(), String> {
    crate::capture::write(session, view_size, path)
}

#[cfg(not(feature = "capture"))]
fn capture(_: Rc<RefCell<Session>>, _: gpui::Size<gpui::Pixels>, _: &str) -> Result<(), String> {
    Err("this host was built without the capture feature".into())
}

fn read(
    window: WindowHandle<AppView>,
    cx: &mut AsyncApp,
    check: impl FnOnce(&AppView) -> Result<(), String>,
) -> Result<(), String> {
    window
        .update(cx, |view, _, _| check(view))
        .map_err(|error| error.to_string())?
}

/// Send input to the window. The view is not borrowed meanwhile, because the
/// handlers borrow it.
fn send(
    window: WindowHandle<AppView>,
    cx: &mut AsyncApp,
    events: impl IntoIterator<Item = PlatformInput>,
) -> Result<(), String> {
    for event in events {
        cx.update_window(window.into(), |_, window, cx| {
            window.dispatch_event(event, cx);
        })
        .map_err(|error| error.to_string())?;
    }
    Ok(())
}
