//! Starts the application, in a window or without one, and runs its steps.
//! Both ways open the same view on the same session and send it the same
//! input events.

use crate::abi::{self, Engine};
use crate::{EXIT_FAILED, EXIT_FAULT, EXIT_USAGE, drive, observing};
use gpui::{
    App, AppContext, Bounds, Task, TitlebarOptions, WindowBounds, WindowHandle, WindowOptions, px,
    size,
};
use roc_gui_view::steps::{self, Script};
use roc_gui_view::{AppView, Host, WindowRequest};
use roc_gui_wire::batch::Effect;
use roc_gui_wire::boot::{self, Declarations, Facts};
use roc_gui_wire::session::Session;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

const USAGE: &str = "options:
  --headless    run without a display
  --steps       read steps from standard input, run them and quit
  --record FILE record what the run costs to a new SQLite file";

struct Options {
    headless: bool,
    script: Option<Script>,
    record: Option<PathBuf>,
}

fn options() -> Result<Options, String> {
    let mut out = Options {
        headless: false,
        script: None,
        record: None,
    };
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        let Some(arg) = arg.to_str() else {
            return Err(format!("unknown option {arg:?}\n{USAGE}"));
        };
        match arg {
            "--headless" => out.headless = true,
            "--steps" => {
                let text =
                    std::io::read_to_string(std::io::stdin()).map_err(|error| error.to_string())?;
                out.script = Some(steps::parse(&text).map_err(|error| {
                    // The tool looks for the answer, and a person reads the message.
                    drive::say(error.line, "unusable", &[steps::escape(&error.reason)]);
                    format!("line {} of the steps: {}", error.line, error.reason)
                })?);
            }
            "--record" => {
                let path = args.next().ok_or("--record needs the name of a new file")?;
                out.record = Some(path.into());
            }
            other => return Err(format!("unknown option {other:?}\n{USAGE}")),
        }
    }
    Ok(out)
}

struct Native;

impl Host for Native {
    fn perform(&self, effect: Effect, cx: &mut App) {
        match effect {
            Effect::Notice(text) => {
                observing::log("notice", &text);
                eprintln!("roc-gui: {text}");
            }
            // There is no close button to guard before services land.
            Effect::Guard(_) => {}
            other => self.fault(&format!("this host has no service for {other:?}"), cx),
        }
    }

    fn fault(&self, reason: &str, _: &mut App) {
        observing::log("fault", reason);
        eprintln!("roc-gui: {reason}");
        observing::stop("faulted");
    }

    fn primary_is_command(&self) -> bool {
        cfg!(target_os = "macos")
    }
}

/// Why the application did not start.
enum Refused {
    /// The steps ask for what the application does not have.
    Unusable(String),
    Defect(String),
}

impl From<String> for Refused {
    fn from(reason: String) -> Self {
        Self::Defect(reason)
    }
}

/// What the program learns of its surroundings. A run with steps gets fixed
/// facts, so that it repeats exactly, and the storage that they give.
fn facts(declared: &Declarations, script: Option<&Script>) -> Result<Facts, Refused> {
    let mut facts = Facts {
        media: vec![false; declared.media_queries.len()],
        ..Facts::default()
    };
    if let Some(script) = script {
        if let Some((key, _)) = script
            .storage
            .iter()
            .find(|(key, _)| !declared.local_keys.contains(key))
        {
            let reason =
                format!("the setup stores {key:?}, which is not a storage key of the application");
            drive::say(0, "unusable", &[steps::escape(&reason)]);
            return Err(Refused::Unusable(reason));
        }
        facts.local.clone_from(&script.storage);
    } else {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "the clock is set before 1970".to_owned())?;
        facts.now_ms = now.as_millis() as i64;
        getrandom::fill(&mut facts.seed)
            .map_err(|error| format!("the system has no entropy: {error}"))?;
    }
    Ok(facts)
}

fn session(script: Option<&Script>) -> Result<Session, Refused> {
    let version = abi::version();
    if version != roc_gui_wire::VERSION {
        return Err(format!(
            "the application speaks protocol {version} and this host {}",
            roc_gui_wire::VERSION
        )
        .into());
    }
    abi::grants()?;
    let declared = Declarations::decode(&abi::declarations())?;
    abi::register_grants();
    let boot = boot::encode(&declared, &facts(&declared, script)?)?;
    Ok(Session::mount_recorded(
        Box::<Engine>::default(),
        &boot,
        observing::recorder(),
    )?)
}

pub fn main() -> i32 {
    let options = match options() {
        Ok(options) => options,
        Err(message) => {
            eprintln!("roc-gui: {message}");
            return EXIT_USAGE;
        }
    };
    if let Some(path) = &options.record {
        let run = observing::Run {
            headless: options.headless,
            stepped: options.script.is_some(),
            spec: options
                .script
                .as_ref()
                .and_then(|script| script.spec.as_ref()),
        };
        if let Err(message) = observing::start(path, &run) {
            eprintln!("roc-gui: {message}");
            return EXIT_USAGE;
        }
    }
    let session = match session(options.script.as_ref()) {
        Ok(session) => Rc::new(RefCell::new(session)),
        Err(refused) => {
            let (message, state, status) = match refused {
                Refused::Unusable(message) => (message, "unusable", EXIT_USAGE),
                Refused::Defect(message) => (message, "faulted", EXIT_FAULT),
            };
            eprintln!("roc-gui: {message}");
            observing::finish(state);
            return status;
        }
    };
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
        let opening = open(session, cx);
        cx.spawn(async move |cx| {
            let window = match opening.await {
                Ok(window) => window,
                Err(error) => {
                    eprintln!("roc-gui: can't open a window: {error:#}");
                    result.set(EXIT_FAULT);
                    return cx.update(|cx| cx.quit());
                }
            };
            let Some(script) = options.script else {
                return;
            };
            result.set(drive::run(&script.steps, window, cx).await);
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    let ended = match status.get() {
        0 => "complete",
        EXIT_FAILED => "failed",
        _ => "faulted",
    };
    if observing::finish(ended) {
        status.get()
    } else {
        EXIT_FAULT
    }
}

fn open(
    session: Rc<RefCell<Session>>,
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
        cx.new(|cx| AppView::new(session, Rc::new(Native), window, cx))
    })
}
