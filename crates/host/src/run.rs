//! Starts the application, in a window or without one, and runs its steps.
//! Both ways open the same view on the same session and send it the same
//! input events.

use crate::abi::{self, Engine};
use crate::{EXIT_FAILED, EXIT_FAULT, EXIT_USAGE, drive, jobs, observing};
use gpui::{
    App, AppContext, Bounds, Task, TitlebarOptions, Window, WindowBounds, WindowHandle,
    WindowOptions, px, size,
};
use roc_gui_view::steps::{self, Script};
use roc_gui_view::{AppView, Host, WindowRequest};
use roc_gui_wire::batch::Effect;
use roc_gui_wire::boot::{self, Declarations, Facts};
use roc_gui_wire::session::Session;
use roc_gui_workers::counters::COUNTERS;
use roc_gui_workers::grants::Grants;
use roc_gui_workers::handles;
use roc_gui_workers::pool::Pool;
use roc_gui_workers::requests::{self, Workers};
use roc_gui_workers::service::{Answer, Outbox, Services};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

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

/// What the page asks for beside its own window.
struct Native {
    services: RefCell<Services>,
}

impl Host for Native {
    fn perform(&self, effect: Effect, cx: &mut App) {
        let left = self.services.borrow_mut().perform(effect);
        match left {
            Ok(None) => {}
            Ok(Some(Effect::Notice(text))) => {
                observing::log("notice", &text);
                eprintln!("roc-gui: {text}");
            }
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
        observing::log("fault", reason);
        eprintln!("roc-gui: {reason}");
        self.services.borrow_mut().close();
        end_jobs();
        observing::stop("faulted");
    }

    fn primary_is_command(&self) -> bool {
        cfg!(target_os = "macos")
    }
}

thread_local! {
    /// The jobs, for whatever ends the application on the page's thread.
    static WORKERS: RefCell<Option<Rc<Workers>>> = const { RefCell::new(None) };
}

/// Stop the jobs and wait for their end, so that no program of theirs goes on
/// without the application. Answers whether there were any workers.
pub fn end_jobs() -> bool {
    let workers = WORKERS.take();
    if let Some(workers) = &workers {
        workers.close();
    }
    workers.is_some()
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

/// The application and the services that its grants allow.
struct Mounted {
    session: Session,
    services: Services,
    /// Gets a message when answers wait.
    answered: async_channel::Receiver<()>,
}

/// Threads for jobs in a run with steps, so that its counts are the same on
/// every machine.
const STEPPED_THREADS: usize = 2;

fn mount(script: Option<&Script>) -> Result<Mounted, Refused> {
    let version = abi::version();
    if version != roc_gui_wire::VERSION {
        return Err(format!(
            "the application speaks protocol {version} and this host {}",
            roc_gui_wire::VERSION
        )
        .into());
    }
    let grants = Grants::decode(&abi::grants()?)?;
    let declared = Declarations::decode(&abi::declarations())?;
    abi::register_grants();
    let facts = facts(&declared, script)?;
    let (wake, answered) = async_channel::bounded(1);
    let outbox = Outbox::new(move || {
        // A full channel wakes the page already.
        let _ = wake.try_send(());
    });
    let mut services = Services::new(outbox.clone());
    if grants.workers {
        let (threads, facts) = if let Some(script) = script {
            (STEPPED_THREADS, job_facts(&facts, script))
        } else {
            // One core is left for the page.
            let cores = std::thread::available_parallelism().map_or(2, |cores| cores.get());
            (cores.saturating_sub(1), requests::Facts::System)
        };
        let pool = Pool::start(threads)
            .map_err(|error| format!("can't start the threads for jobs: {error}"))?;
        let entries = Box::new(jobs::Entry);
        let workers = Rc::new(Workers::new(
            Arc::new(pool),
            entries,
            grants,
            facts,
            outbox,
            observing::recorder(),
        ));
        services.add(&requests::KINDS, workers.clone());
        WORKERS.set(Some(workers));
    }
    let boot = boot::encode(&declared, &facts)?;
    let session = Session::mount_recorded(Box::<Engine>::default(), &boot, observing::recorder())?;
    Ok(Mounted {
        session,
        services,
        answered,
    })
}

fn job_facts(facts: &Facts, script: &Script) -> requests::Facts {
    let is_live = |effect: &str| script.live.iter().any(|live| live == effect);
    requests::Facts::Fixed {
        now_ms: u64::try_from(facts.now_ms).unwrap_or(0),
        seed: facts.seed,
        tcp: is_live("tcp"),
        programs: is_live("cmd"),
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
fn close() -> Result<(), String> {
    if !end_jobs() {
        return Ok(());
    }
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
    let mounted = match mount(options.script.as_ref()) {
        Ok(mounted) => mounted,
        Err(refused) => {
            let (message, state, status) = match refused {
                Refused::Unusable(message) => (message, "unusable", EXIT_USAGE),
                Refused::Defect(message) => (message, "faulted", EXIT_FAULT),
            };
            eprintln!("roc-gui: {message}");
            end_jobs();
            observing::finish(state);
            return status;
        }
    };
    let Mounted {
        session,
        services,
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
            cx.spawn(async move |cx| {
                while answered.recv().await.is_ok() {
                    let delivered =
                        window.update(cx, |view, window, cx| deliver(&native, view, window, cx));
                    if delivered.is_err() {
                        break;
                    }
                }
            })
            .detach();
            let Some(script) = options.script else {
                return;
            };
            result.set(drive::run(&script.steps, window, cx).await);
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    if let Err(left) = close() {
        eprintln!("roc-gui: {left}");
        if status.get() == 0 {
            status.set(EXIT_FAULT);
        }
    }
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
