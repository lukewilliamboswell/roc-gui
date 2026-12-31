//! Starts the application, in a window or without one, and runs its steps.
//! Both ways open the same view on the same session and send it the same
//! input events.

use crate::abi::{self, Engine};
use crate::desk::{self, Desktop};
use crate::world::Outer;
use crate::{EXIT_FAILED, EXIT_FAULT, EXIT_USAGE, access_panel, drive, jobs, observing, servers};
use gpui::{
    App, AppContext, Bounds, Context, Task, TitlebarOptions, Window, WindowAppearance,
    WindowBounds, WindowHandle, WindowOptions, px, size,
};
use roc_gui_services::access::Access;
use roc_gui_services::desk::{self as services_desk, Desk};
use roc_gui_services::environment::Surroundings;
use roc_gui_services::given;
use roc_gui_services::http::dial::{Dial, Network};
use roc_gui_services::media::Look;
use roc_gui_services::outside::{Edges, ForJobs, Outside};
use roc_gui_services::page_files::Filter;
use roc_gui_services::place::Place;
use roc_gui_services::timers::Time;
use roc_gui_view::steps::{self, Script};
use roc_gui_view::{AppView, Files, Given, Host, WindowRequest, copied_files, prompt};
use roc_gui_wire::batch::Effect;
use roc_gui_wire::boot::{self, Declarations};
use roc_gui_wire::session::Session;
use roc_gui_workers::blocking;
use roc_gui_workers::counters::COUNTERS;
use roc_gui_workers::handles;
use roc_gui_workers::pool::Pool;
use roc_gui_workers::requests::{self, Workers};
use roc_gui_workers::service::{Answer, Outbox, Services};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

const USAGE: &str = "options:
  --headless    run without a display
  --steps       read steps from standard input, run them and quit
  --record FILE record what the run costs to a new SQLite file
  --film FILE   show the steps as an animated PNG
  --assets DIR  read the files that the application ships from here
  --data DIR    keep what the application stores here";

struct Options {
    headless: bool,
    script: Option<Script>,
    record: Option<PathBuf>,
    film: Option<PathBuf>,
    assets: Option<PathBuf>,
    data: Option<PathBuf>,
}

fn options() -> Result<Options, String> {
    let mut out = Options {
        headless: false,
        script: None,
        record: None,
        film: None,
        assets: None,
        data: None,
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
            "--film" => {
                let path = args.next().ok_or("--film needs the name of a file")?;
                out.film = Some(path.into());
            }
            "--assets" => {
                let path = args
                    .next()
                    .ok_or("--assets needs the name of a directory")?;
                out.assets = Some(path.into());
            }
            "--data" => {
                let path = args.next().ok_or("--data needs the name of a directory")?;
                out.data = Some(path.into());
            }
            other => return Err(format!("unknown option {other:?}\n{USAGE}")),
        }
    }
    if out.film.is_some() && out.script.is_none() {
        return Err("--film shows what --steps do, so it needs them".into());
    }
    if out.film.is_some() && !cfg!(feature = "film") {
        return Err("this host was built without the film feature; `blueprint run build -- --host-only --film` builds one with it".into());
    }
    Ok(out)
}

/// What the page asks for beside its own window.
pub struct Native {
    services: RefCell<Services>,
    pub outside: Outside,
    /// The world of a run with steps.
    pub outer: Option<Rc<Outer>>,
    desk: Arc<dyn Desk>,
    /// Something is not saved, so a person decides about leaving.
    guards: Cell<bool>,
    /// The person is being asked.
    asking: Cell<bool>,
    /// Gets their answer.
    decided: async_channel::Sender<bool>,
    /// What the application asked for in this turn: to end, and whether past a
    /// guard.
    quits: Rc<Cell<Option<bool>>>,
    /// The application has ended. A run with steps still says so.
    ended: Cell<bool>,
}

impl Native {
    /// How many requests the page made, and how many are open.
    pub fn requests(&self) -> (u64, u64) {
        let services = self.services.borrow();
        (services.asked(), services.open() as u64)
    }

    /// Whether a job has not ended, or the page does not have its answer yet.
    pub fn works(&self) -> bool {
        // A job answers before it ends, so its end is looked at first.
        let busy = WORKERS.with_borrow(|workers| workers.as_ref().is_some_and(|all| all.busy()));
        busy || self.services.borrow().waits_for(requests::KINDS[0])
    }

    pub fn has_ended(&self) -> bool {
        self.ended.get()
    }

    /// Whether the window may close now. When it may not, the person is asked.
    pub fn may_close(&self) -> bool {
        if !self.guards.get() {
            return true;
        }
        if !self.asking.replace(true) {
            let decided = self.decided.clone();
            let done = Box::new(move |leaves| {
                let _ = decided.try_send(leaves);
            });
            self.desk.perform(services_desk::Task::AskToLeave { done });
        }
        false
    }

    pub fn end(&self, cx: &mut App) {
        self.ended.set(true);
        // The steps end the run themselves.
        if self.outer.is_none() {
            cx.quit();
        }
    }

    /// The window or the desktop has another look.
    fn looks(&self, window: &Window) {
        let size = window.viewport_size();
        let environment = &self.outside.environment;
        let dark = if self.outer.is_some() {
            environment.look().dark
        } else {
            is_dark(window.appearance())
        };
        environment.set_look(Look {
            dark,
            width: size.width.into(),
            height: size.height.into(),
        });
    }

    /// Be dark or light in a run with steps, as a desktop changes for all that
    /// is on it.
    pub fn set_dark(&self, dark: bool) {
        let environment = &self.outside.environment;
        let look = environment.look();
        environment.set_look(Look { dark, ..look });
    }
}

fn is_dark(appearance: WindowAppearance) -> bool {
    matches!(
        appearance,
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    )
}

impl Host for Native {
    fn perform(&self, effect: Effect, cx: &mut App) {
        let left = self.services.borrow_mut().perform(effect);
        match left {
            Ok(None) => {}
            Ok(Some(Effect::Notice(text))) => {
                roc_gui_observe::notice(&text);
            }
            Ok(Some(Effect::Guard(guards))) => self.guards.set(guards),
            Ok(Some(other)) => {
                self.fault(&format!("this host has no service for {other:?}"), cx);
            }
            Err(reason) => self.fault(&reason, cx),
        }
        if let Some(asks) = self.quits.take()
            && (!asks || self.may_close())
        {
            self.end(cx);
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

    fn may_take_files(&self) -> bool {
        self.outside.access.declares_files()
    }

    fn receive(&self, files: Files, cx: &mut App) -> Task<Result<Given, String>> {
        let filter = match Filter::parse(&files.filters) {
            Ok(filter) => filter,
            Err(reason) => return Task::ready(Err(reason)),
        };
        let access = self.outside.access.clone();
        let (opened, waits) = async_channel::bounded(1);
        // A disk can be slow to answer.
        blocking::submit(move || {
            let received = given::receive(&files.paths, &filter, files.folders, &access);
            let _ = opened.try_send(received);
        });
        cx.spawn(async move |_| {
            let received = waits.recv().await;
            let received = received.map_err(|_| "the files of a drop were not opened")?;
            Ok(Given {
                record: received.record,
                handles: Box::new(move || received.handles.give()),
            })
        })
    }

    fn copied_files(&self, cx: &mut App) -> Vec<PathBuf> {
        match &self.outer {
            Some(outer) => outer.copied.borrow().clone(),
            None => copied_files(cx),
        }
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
    servers::stop_all();
    remove_run_folders();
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

/// The application and the services that its grants allow.
struct Mounted {
    id: Option<String>,
    session: Session,
    native: Native,
    /// Gets a message when answers wait.
    answered: async_channel::Receiver<()>,
    decisions: async_channel::Receiver<bool>,
    /// What the services ask of a real desktop.
    tasks: Option<async_channel::Receiver<services_desk::Task>>,
}

/// Threads for jobs in a run with steps, so that its counts are the same on
/// every machine.
const STEPPED_THREADS: usize = 2;

/// A turn for answers that takes longer is followed by as long a rest.
const SHORT_TURN: Duration = Duration::from_millis(2);

/// When a run with steps takes place.
const STEPPED_TIME: i64 = 0;

/// What jobs reach outside of the application.
static FOR_JOBS: OnceLock<Arc<ForJobs>> = OnceLock::new();

/// The folders of a run with steps, which go when it ends in any way.
static RUN_FOLDERS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn keep_until_the_end(folder: &Path) {
    let mut folders = RUN_FOLDERS.lock().unwrap_or_else(PoisonError::into_inner);
    folders.push(folder.to_owned());
}

fn remove_run_folders() {
    // A crash can come while another thread has the list, which is short.
    let mut folders = RUN_FOLDERS.lock().unwrap_or_else(PoisonError::into_inner);
    for folder in folders.drain(..) {
        if let Err(error) = std::fs::remove_dir_all(&folder)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!("roc-gui: can't remove the folder of this run: {error}");
        }
    }
}

pub fn for_jobs() -> Option<&'static Arc<ForJobs>> {
    FOR_JOBS.get()
}

/// The outermost edges: the system's, or those that the steps move.
struct Around {
    desk: Arc<dyn Desk>,
    dial: Arc<dyn Dial>,
    place: Option<Place>,
    time: Time,
    surroundings: Surroundings,
    outer: Option<Rc<Outer>>,
    tasks: Option<async_channel::Receiver<services_desk::Task>>,
}

impl Around {
    fn of(options: &Options, id: Option<&str>) -> Result<Self, String> {
        let Some(script) = &options.script else {
            let (desk, tasks) = Desktop::new();
            return Ok(Self {
                desk: Arc::new(desk),
                dial: Arc::new(Network::default()),
                place: match (&options.data, id) {
                    (_, None) => None,
                    (Some(data), Some(_)) => Some(Place::at(data.clone())),
                    (None, Some(id)) => Some(Place::of(id)?),
                },
                time: Time::System,
                surroundings: Surroundings::System,
                outer: None,
                tasks: Some(tasks),
            });
        };
        let no_folder = |error| format!("can't make a folder for this run: {error}");
        let outer = Rc::new(Outer::new().map_err(no_folder)?);
        keep_until_the_end(outer.folder());
        let place = Place::for_this_run().map_err(no_folder)?;
        keep_until_the_end(&place.path(""));
        let is_live = script.live.iter().any(|live| live == "http");
        Ok(Self {
            desk: outer.hands.clone(),
            dial: if is_live {
                Arc::new(Network::default())
            } else {
                outer.servers.clone()
            },
            // As in a window, so that a mistake shows here too.
            place: id.map(|_| place),
            time: Time::Fixed(STEPPED_TIME),
            surroundings: Surroundings::Fixed {
                seed: [0; 16],
                env: script.env.clone(),
            },
            outer: Some(outer),
            tasks: None,
        })
    }
}

/// The files that the application ships are in a folder beside its program,
/// unless an option says where.
fn assets(options: &Options) -> Option<PathBuf> {
    options.assets.clone().or_else(|| {
        let beside = std::env::current_exe().ok()?.with_file_name("assets");
        beside.is_dir().then_some(beside)
    })
}

/// The steps give only what the application declares.
fn check(script: &Script, declared: &Declarations) -> Result<(), Refused> {
    let unknown = |given: &[(String, String)], known: &[String]| {
        let mut names = given.iter().map(|(name, _)| name);
        names.find(|name| !known.contains(name)).cloned()
    };
    let reason = if let Some(key) = unknown(&script.storage, &declared.local_keys) {
        format!("the setup stores {key:?}, which is not a storage key of the application")
    } else if let Some(name) = unknown(&script.env, &declared.env_vars) {
        format!("the setup gives {name:?}, which is not an environment variable of the application")
    } else {
        return Ok(());
    };
    drive::say(0, "unusable", &[steps::escape(&reason)]);
    Err(Refused::Unusable(reason))
}

fn mount(options: &Options, dark: bool) -> Result<Mounted, Refused> {
    let version = abi::version();
    if version != roc_gui_wire::VERSION {
        return Err(format!(
            "the application speaks protocol {version} and this host {}",
            roc_gui_wire::VERSION
        )
        .into());
    }
    let access = Access::decode(&abi::grants()?)?;
    let grants = access.jobs().clone();
    let declared = Declarations::decode(&abi::declarations())?;
    abi::register_grants();
    let script = options.script.as_ref();
    if let Some(script) = script {
        check(script, &declared)?;
    }
    let (wake, answered) = async_channel::bounded(1);
    let outbox = Outbox::new(move || {
        // A full channel wakes the page already.
        let _ = wake.try_send(());
    });
    let mut services = Services::new(outbox.clone());
    let around = Around::of(options, declared.id.as_deref())?;
    let quits = Rc::new(Cell::new(None));
    let asked = quits.clone();
    let usual = WindowRequest::of(&roc_gui_wire::tree::Tree::new());
    let edges = Edges {
        desk: around.desk.clone(),
        dial: around.dial,
        place: around.place,
        assets: assets(options),
        time: around.time,
        surroundings: around.surroundings,
        // The window is not there yet. It says when its size is another.
        look: Look {
            dark: dark && script.is_none(),
            width: usual.width,
            height: usual.height,
        },
        quit: Box::new(move |asks| asked.set(Some(asks))),
    };
    let stored = script.map_or_else(Vec::new, |script| script.storage.clone());
    // Decoded twice, because the services keep one and the start writes one.
    let known = Declarations::decode(&abi::declarations())?;
    let outside = Outside::open(known, access, edges, stored, &mut services, &outbox)?;
    let _ = FOR_JOBS.set(outside.jobs.clone());
    let facts = outside.facts()?;
    if grants.workers {
        let no_threads = |error| format!("can't start the threads for jobs: {error}");
        let (threads, facts) = if let Some(script) = script {
            blocking::start_all().map_err(no_threads)?;
            let is_live = |effect: &str| script.live.iter().any(|live| live == effect);
            let facts = requests::Facts::Fixed {
                now_ms: STEPPED_TIME as u64,
                seed: facts.seed,
                tcp: is_live("tcp"),
                servers: script
                    .servers
                    .iter()
                    .map(servers::start)
                    .collect::<Result<_, _>>()
                    .map_err(Refused::Unusable)?,
                programs: is_live("cmd"),
            };
            (STEPPED_THREADS, facts)
        } else {
            // One core is left for the page.
            let cores = std::thread::available_parallelism().map_or(2, |cores| cores.get());
            (cores.saturating_sub(1), requests::Facts::System)
        };
        let pool = Pool::start(threads).map_err(no_threads)?;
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
    let (decided, decisions) = async_channel::unbounded();
    Ok(Mounted {
        id: declared.id,
        session,
        native: Native {
            services: RefCell::new(services),
            outside,
            outer: around.outer,
            desk: around.desk,
            guards: Cell::new(false),
            asking: Cell::new(false),
            decided,
            quits,
            ended: Cell::new(false),
        },
        answered,
        decisions,
        tasks: around.tasks,
    })
}

/// Give the page every answer that waits, in one turn.
pub fn deliver(
    native: &Native,
    view: &mut AppView,
    window: &mut Window,
    cx: &mut Context<AppView>,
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

/// How long the end of the application waits for the disk.
const PATIENCE: Duration = Duration::from_secs(30);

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
    let status = Rc::new(Cell::new(0));
    // How a recording ends that no step and no fault decided.
    let state = Rc::new(Cell::new("complete"));
    let kept: Rc<RefCell<Option<Rc<Native>>>> = Rc::default();
    let application = if options.headless {
        gpui_platform::headless()
    } else {
        gpui_platform::application()
    };
    {
        let (status, state, kept) = (status.clone(), state.clone(), kept.clone());
        application.run(move |cx| start(options, &status, &state, &kept, cx));
    }
    if let Some(native) = kept.take()
        && !native.outside.settle(PATIENCE)
    {
        roc_gui_observe::notice("the disk took too long, so something may not be saved");
    }
    if let Err(left) = close() {
        roc_gui_observe::notice(&left);
        if status.get() == 0 {
            status.set(EXIT_FAULT);
        }
    }
    let ended = match status.get() {
        0 => "complete",
        EXIT_FAILED => "failed",
        EXIT_USAGE => state.get(),
        _ => "faulted",
    };
    if observing::finish(ended) {
        status.get()
    } else {
        EXIT_FAULT
    }
}

/// Mount the application and open its window.
fn start(
    options: Options,
    status: &Rc<Cell<i32>>,
    state: &Rc<Cell<&'static str>>,
    kept: &Rc<RefCell<Option<Rc<Native>>>>,
    cx: &mut App,
) {
    let mounted = match mount(&options, is_dark(cx.window_appearance())) {
        Ok(mounted) => mounted,
        Err(refused) => {
            let (message, code) = match refused {
                Refused::Unusable(message) => (message, EXIT_USAGE),
                Refused::Defect(message) => (message, EXIT_FAULT),
            };
            eprintln!("roc-gui: {message}");
            state.set("unusable");
            status.set(code);
            return cx.quit();
        }
    };
    let Mounted {
        id,
        session,
        native,
        answered,
        decisions,
        tasks,
    } = mounted;
    let session = Rc::new(RefCell::new(session));
    let native = Rc::new(native);
    *kept.borrow_mut() = Some(native.clone());
    let size = options.script.as_ref().and_then(|script| script.window);
    let opening = open(id, session, native.clone(), size, cx);
    access_panel::install(native.clone(), cx);
    if cfg!(target_os = "linux") {
        // The other desktops have a dialog of their own.
        prompt::install(cx);
    }
    let result = status.clone();
    cx.spawn(async move |cx| {
        let window = match opening.await {
            Ok(window) => window,
            Err(error) => {
                eprintln!("roc-gui: can't open a window: {error:#}");
                result.set(EXIT_FAULT);
                return cx.update(|cx| cx.quit());
            }
        };
        cx.update(|cx| {
            cx.on_window_closed(move |cx, closed| {
                // Another window, such as that of the access, does not keep the
                // application running.
                if closed == window.window_id() {
                    cx.quit();
                }
            })
            .detach();
        });
        if let Some(tasks) = tasks {
            cx.spawn(async move |cx| desk::serve(tasks, window.into(), cx).await)
                .detach();
        }
        let guarded = native.clone();
        cx.spawn(async move |cx| {
            while let Ok(leaves) = decisions.recv().await {
                guarded.asking.set(false);
                if leaves {
                    cx.update(|cx| guarded.end(cx));
                }
            }
        })
        .detach();
        let answering = native.clone();
        cx.spawn(async move |cx| {
            while answered.recv().await.is_ok() {
                let started = Instant::now();
                let delivered = window.update(cx, |view, window, cx| {
                    deliver(&answering, view, window, cx);
                });
                if delivered.is_err() {
                    break;
                }
                // Answers that come faster than the page can take them leave
                // it time to draw and to hear the person.
                let spent = started.elapsed();
                if spent > SHORT_TURN {
                    cx.background_executor().timer(spent).await;
                }
            }
        })
        .detach();
        let Some(script) = options.script else {
            return;
        };
        result.set(drive::run(&script.steps, window, &native, options.film, cx).await);
        cx.update(|cx| cx.quit());
    })
    .detach();
}

fn open(
    id: Option<String>,
    session: Rc<RefCell<Session>>,
    native: Rc<Native>,
    given: Option<(f32, f32)>,
    cx: &mut App,
) -> Task<anyhow::Result<WindowHandle<AppView>>> {
    let request = WindowRequest::of(session.borrow().tree());
    let (width, height) = given.unwrap_or((request.width, request.height));
    let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some(request.title.into()),
            ..Default::default()
        }),
        // A desktop finds the application's icon and its windows by it.
        app_id: id,
        ..Default::default()
    };
    cx.open_window(options, |window, cx| {
        let closing = native.clone();
        window.on_window_should_close(cx, move |_, _| closing.may_close());
        native.looks(window);
        cx.new(|cx| {
            for looks in [
                {
                    let native = native.clone();
                    cx.observe_window_appearance(window, move |_, window, _| native.looks(window))
                },
                {
                    let native = native.clone();
                    cx.observe_window_bounds(window, move |_, window, _| native.looks(window))
                },
            ] {
                looks.detach();
            }
            let is_stepped = native.outer.is_some();
            let mut view = AppView::new(session, native, window, cx);
            if is_stepped {
                // The desktop of whoever runs the steps does not count.
                view.set_dark(Some(false), window);
            }
            view
        })
    })
}
