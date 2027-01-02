//! Runs steps against the open window. Input goes in as platform events, and
//! what a step finds goes to standard output for the `gui` tool to judge.
//!
//! An answer is `@LINE step` and then a line after a `|` for each thing to
//! say. `@done` ends a run whose every step was carried out.

use crate::film::Film;
use crate::pace::{self, Press};
use crate::run::Native;
use crate::{EXIT_FAILED, EXIT_FAULT, EXIT_USAGE, world};
use gpui::{
    AppContext, AsyncApp, ExternalPaths, FileDropEvent, KeyDownEvent, KeyUpEvent, Keystroke,
    Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput,
    Point, ScrollDelta, ScrollEvent, Size, Window, WindowHandle, point, px,
};
use roc_gui_observe::{SpecStep, SpecWork};
use roc_gui_view::steps::{self, Found, Line, Locator, Seen, Step, World, escape, outline};
use roc_gui_view::{AppView, Held, Host, semantics};
use roc_gui_wire::session::Session;
use roc_gui_workers::counters::COUNTERS;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// How long a step waits for what services answer, and how often it looks.
const PATIENCE: Duration = Duration::from_secs(60);
const LOOK: Duration = Duration::from_millis(5);

/// Why a step was not carried out.
enum Trouble {
    /// The application is not in the state that the step needs.
    Failed(String, Found),
    /// The window or the host is broken.
    Defect(String),
}

impl From<String> for Trouble {
    fn from(reason: String) -> Self {
        Self::Failed(reason, Found::default())
    }
}

struct Driver<'a> {
    window: WindowHandle<AppView>,
    native: &'a Native,
    cx: &'a mut AsyncApp,
    /// The counters as they were before the last action.
    mark: Counts,
    /// What the last `work` step answered.
    cost: Counts,
    film: Option<Film>,
    /// The next step waits for what this one asks for. How far that has come
    /// depends on the machine, so a film does not look before.
    waits: bool,
    /// A job goes on for long, so a film does not wait for its end.
    endless: bool,
}

/// The deterministic counters by name. `None` was not measured.
type Counts = Vec<(&'static str, Option<u64>)>;

/// The counters that say how much there is, not what an action did.
const LEVELS: [&str; 4] = [
    "jobs-open",
    "job-threads",
    "job-allocations-open",
    "requests-open",
];

/// The line of the step under way, from 1.
static CURRENT: AtomicUsize = AtomicUsize::new(0);

/// Say which step was under way when the application broke.
pub fn stopped() {
    let line = CURRENT.load(Ordering::Relaxed);
    if line > 0 {
        let reason = "the application stopped on a defect";
        say(line, "stopped", &[reason.into()]);
    }
}

/// Run every step, and answer the status to exit with.
pub async fn run(
    lines: &[Line],
    window: WindowHandle<AppView>,
    native: &Native,
    film: Option<PathBuf>,
    cx: &mut AsyncApp,
) -> i32 {
    let mut driver = Driver {
        window,
        native,
        cx,
        mark: Counts::new(),
        cost: Counts::new(),
        film: None,
        waits: false,
        endless: false,
    };
    if let Err(Trouble::Failed(reason, _) | Trouble::Defect(reason)) = driver.begin(film).await {
        eprintln!("roc-gui: {reason}");
        return EXIT_FAULT;
    }
    for (at, line) in lines.iter().enumerate() {
        let next = lines.get(at + 1).map(|line| &line.step);
        driver.waits = matches!(next, Some(Step::Await(_) | Step::AwaitJobs));
        CURRENT.store(line.number, Ordering::Relaxed);
        let recorder = crate::observing::recorder();
        let start_ns = recorder.now();
        let result = driver.step(&line.step).await;
        let id = recorder.id();
        if let (Some(start_ns), Some(end_ns)) = (start_ns, recorder.now()) {
            recorder.write(|| SpecStep {
                id,
                line: line.place.map(|(line, _)| line),
                column: line.place.map(|(_, column)| column),
                step: line.step.name(),
                declared: match line.step {
                    Step::Work(declared) => declared,
                    _ => None,
                },
                start_ns,
                end_ns,
                outcome: if result.is_ok() { "done" } else { "failed" },
            });
        }
        match result {
            Ok(answer) => {
                if let Step::Work(_) = line.step {
                    for &(counter, count) in &driver.cost {
                        if let Some(count) = count {
                            recorder.write(|| SpecWork {
                                step_id: id,
                                counter,
                                count,
                            });
                        }
                    }
                }
                if !answer.is_empty() {
                    say(line.number, line.step.name(), &answer);
                }
            }
            Err(Trouble::Failed(reason, found)) => {
                let mut answer = vec![escape(&reason)];
                answer.extend(names(&found));
                say(line.number, "failed", &answer);
                return EXIT_FAILED;
            }
            Err(Trouble::Defect(reason)) => {
                eprintln!("roc-gui: {reason}");
                return EXIT_FAULT;
            }
        }
    }
    if let Some(Err(reason)) = driver.film.map(Film::end) {
        eprintln!("roc-gui: {reason}");
        return EXIT_USAGE;
    }
    println!("@done");
    0
}

/// Print one answer.
pub fn say(line: usize, step: &str, answer: &[String]) {
    println!("@{line} {step}");
    for text in answer {
        println!("|{text}");
    }
}

/// What was looked for, and what there was instead.
fn names(found: &Found) -> Vec<String> {
    if found.candidates.is_empty() {
        return Vec::new();
    }
    std::iter::once(format!("wanted {}", escape(&found.wanted)))
        .chain(
            found
                .candidates
                .iter()
                .map(|name| format!("candidate {}", escape(name))),
        )
        .collect()
}

/// Everything that a picture of the window needs.
type Sight = (Rc<RefCell<Session>>, Held, Size<Pixels>);

impl Driver<'_> {
    async fn begin(&mut self, film: Option<PathBuf>) -> Result<(), Trouble> {
        self.drawn().await?;
        if let Some(path) = film {
            self.come_to_rest().await?;
            let (session, held, size) = self.now()?;
            let film = Film::begin(path, session, held, size).map_err(Trouble::Defect)?;
            self.film = Some(film);
        }
        Ok(())
    }

    fn now(&mut self) -> Result<Sight, Trouble> {
        self.window
            .update(self.cx, |view, window, cx| {
                let session = view.session().clone();
                (session, view.held(window, cx), window.viewport_size())
            })
            .map_err(|error| Trouble::Defect(error.to_string()))
    }

    /// Have a film show what the window shows, for this long.
    async fn show(&mut self, ms: u64) -> Result<(), Trouble> {
        self.look_again().await?;
        if let Some(film) = &mut self.film {
            film.show(ms);
        }
        Ok(())
    }

    /// The same after the last part of a step, whose result may still be on
    /// its way.
    async fn show_end(&mut self, ms: u64) -> Result<(), Trouble> {
        if !self.waits {
            self.look_again().await?;
        }
        if let Some(film) = &mut self.film {
            film.show(ms);
        }
        Ok(())
    }

    /// Have a film look at the window. Answers whether it saw something new.
    async fn look_again(&mut self) -> Result<bool, Trouble> {
        if self.film.is_none() {
            return Ok(false);
        }
        self.come_to_rest().await?;
        let (session, held, _) = self.now()?;
        let film = self.film.as_mut().expect("it was there");
        // Drawing a picture is not the application's work.
        let recorder = crate::observing::recorder();
        recorder
            .aside(|| film.see(session, held))
            .map_err(Trouble::Defect)
    }

    /// Wait until no job works, so that a film is the same each time. One that
    /// goes on for long is waited for once.
    async fn come_to_rest(&mut self) -> Result<(), Trouble> {
        const LONG: Duration = Duration::from_secs(2);
        let started = Instant::now();
        loop {
            self.drawn().await?;
            if !self.native.works() {
                self.endless = false;
                return Ok(());
            }
            if self.endless || started.elapsed() > LONG {
                self.endless = true;
                return Ok(());
            }
            self.cx.background_executor().timer(LOOK).await;
        }
    }

    async fn step(&mut self, step: &Step) -> Result<Vec<String>, Trouble> {
        let answer = self.carry_out(step).await?;
        match step {
            Step::Await(_) | Step::AwaitJobs => self.show_end(pace::AFTER).await?,
            _ if step.acts() => {}
            _ => {
                if let Some(film) = &mut self.film {
                    film.read();
                }
            }
        }
        Ok(answer)
    }

    async fn carry_out(&mut self, step: &Step) -> Result<Vec<String>, Trouble> {
        if let Step::Seen(seen) = step {
            return self.seen(seen);
        }
        // The wait for the last jobs can also have been the wait for the end.
        if self.native.has_ended() && !matches!(step, Step::AwaitJobs) {
            return Err("the application has ended".to_owned().into());
        }
        if step.acts() {
            self.mark = self.counts(true)?;
        }
        match step {
            Step::Repeat(times, action) => {
                for _ in 0..*times {
                    self.act(action).await?;
                }
                Ok(Vec::new())
            }
            action if action.acts() => {
                self.act(action).await?;
                Ok(Vec::new())
            }
            Step::Await(at) => self.wait(at).await,
            Step::AwaitJobs => self.wait_for_jobs().await,
            Step::Find(at) => self.look(|view, window| describe(view, window, at)),
            Step::Tree(at) => self.look(|view, window| {
                let session = view.session().borrow();
                let tree = session.tree();
                let shown = if at.is_empty() {
                    outline(tree, &steps::top(tree))
                } else {
                    let found = view.find(at, window);
                    if found.keys.len() != 1 {
                        let mut answer = vec![format!("count {}", found.keys.len())];
                        answer.extend(names(&found));
                        return answer;
                    }
                    outline(tree, &found.keys)
                };
                shown.lines().map(str::to_owned).collect()
            }),
            Step::Work(_) => {
                self.wait_for_stopped_jobs().await?;
                let now = self.counts(false)?;
                // Before any action the cost is that of starting.
                let before = |name| self.mark.iter().find(|(known, _)| *known == name);
                self.cost = now
                    .into_iter()
                    .map(|(name, count)| {
                        let before = before(name).and_then(|(_, count)| *count).unwrap_or(0);
                        let before = if LEVELS.contains(&name) { 0 } else { before };
                        (name, count.map(|count| count - before))
                    })
                    .collect();
                Ok(self
                    .cost
                    .iter()
                    .filter_map(|(name, count)| Some(format!("{name} {}", (*count)?)))
                    .collect())
            }
            Step::Capture(path) => {
                let (session, held, size) = self.now()?;
                // Drawing the image is not the application's work.
                let recorder = crate::observing::recorder();
                recorder.aside(|| capture(session, held, size, path))?;
                Ok(Vec::new())
            }
            _ => unreachable!("every action acts"),
        }
    }

    /// Wait until a locator finds something, and until that is drawn.
    async fn wait(&mut self, at: &Locator) -> Result<Vec<String>, Trouble> {
        let started = Instant::now();
        loop {
            let found = self.look(|view, window| view.find(at, window))?;
            if !found.keys.is_empty() {
                self.drawn().await?;
                return Ok(Vec::new());
            }
            if started.elapsed() > PATIENCE {
                let reason = format!("{at} did not appear in {} s", PATIENCE.as_secs());
                return Err(Trouble::Failed(reason, found));
            }
            self.cx.background_executor().timer(LOOK).await;
        }
    }

    /// Wait until each job that was stopped has ended. How long that takes
    /// depends on the machine, and what is counted must not.
    async fn wait_for_stopped_jobs(&mut self) -> Result<(), Trouble> {
        let started = Instant::now();
        while self.native.stops_jobs() {
            if started.elapsed() > PATIENCE {
                let reason = format!("stopped jobs still run after {} s", PATIENCE.as_secs());
                return Err(reason.into());
            }
            self.cx.background_executor().timer(LOOK).await;
        }
        Ok(())
    }

    /// Wait until no job is left, and none that an answer or the frame which
    /// shows it asks for.
    async fn wait_for_jobs(&mut self) -> Result<Vec<String>, Trouble> {
        let started = Instant::now();
        // An end stops jobs without an answer, and waits for the others.
        let works =
            |native: &Native| !native.has_ended() && (native.works() || native.is_leaving());
        loop {
            if !works(self.native) {
                self.drawn().await?;
                if !works(self.native) {
                    return Ok(Vec::new());
                }
            }
            if started.elapsed() > PATIENCE {
                let reason = format!("worker jobs still run after {} s", PATIENCE.as_secs());
                return Err(reason.into());
            }
            self.cx.background_executor().timer(LOOK).await;
        }
    }

    /// Do one action and wait until its result is drawn.
    async fn act(&mut self, action: &Step) -> Result<(), Trouble> {
        match action {
            Step::Click(at) => {
                let position = self.point_at(at).await?;
                self.send(down(position))?;
                self.pointer(Press::Down);
                self.show(pace::PRESS).await?;
                self.send(up(position))?;
                self.pointer(Press::Released);
                self.show_end(pace::RELEASE).await?;
                self.pointer(Press::Up);
                self.linger(pace::AFTER);
            }
            Step::Hover(at) => {
                self.point_at(at).await?;
                self.show_end(pace::AFTER).await?;
            }
            Step::Type(text) => return self.type_text(text).await,
            Step::Scroll(at, across, down) => {
                return self.scroll(at, *across as f32, *down as f32).await;
            }
            Step::Drag(at, across, down) => {
                return self
                    .drag(at, point(px(*across as f32), px(*down as f32)))
                    .await;
            }
            Step::Appearance(dark) => {
                self.window
                    .update(self.cx, |view, window, cx| {
                        view.set_dark(Some(*dark), window);
                        self.native.set_dark(*dark);
                        crate::run::deliver(self.native, view, window, cx);
                    })
                    .map_err(|error| Trouble::Defect(error.to_string()))?;
                self.show_end(pace::AFTER).await?;
            }
            Step::DropFiles(at, files) => {
                let position = self.middle(at)?;
                if let Some(film) = &mut self.film {
                    film.glide(position);
                }
                let outer = self.native.outer.as_ref();
                let outer = outer.expect("a run with steps has one");
                let paths = files.iter().map(|path| outer.there(path));
                let paths = ExternalPaths(paths.collect::<Result<_, _>>()?);
                for event in [
                    FileDropEvent::Entered { position, paths },
                    FileDropEvent::Pending { position },
                    FileDropEvent::Submit { position },
                ] {
                    // The zone shows that files are over it.
                    self.show(pace::PRESS).await?;
                    self.send(PlatformInput::FileDrop(event))?;
                }
                self.show_end(pace::AFTER).await?;
            }
            Step::PasteFiles(files) => {
                let outer = self.native.outer.as_ref();
                let outer = outer.expect("a run with steps has one");
                let paths = files.iter().map(|path| outer.there(path));
                outer.copied.replace(paths.collect::<Result<_, _>>()?);
                let keys = if self.native.primary_is_command() {
                    "cmd-v"
                } else {
                    "ctrl-v"
                };
                let keystroke = Keystroke::parse(keys).expect("a keystroke");
                self.send(PlatformInput::KeyDown(KeyDownEvent {
                    keystroke: keystroke.clone(),
                    is_held: false,
                    prefer_character_input: false,
                }))?;
                self.send(PlatformInput::KeyUp(KeyUpEvent { keystroke }))?;
                // What a later press pastes is another text or file.
                outer.copied.take();
                self.show_end(pace::AFTER).await?;
            }
            Step::World(world) => return self.world(world).await,
            Step::Press(keystroke) => {
                self.send(PlatformInput::KeyDown(KeyDownEvent {
                    keystroke: keystroke.clone(),
                    is_held: false,
                    prefer_character_input: false,
                }))?;
                self.send(PlatformInput::KeyUp(KeyUpEvent {
                    keystroke: keystroke.clone(),
                }))?;
                self.show_end(pace::AFTER).await?;
            }
            _ => unreachable!("only actions act"),
        }
        self.drawn().await
    }

    /// Move the pointer to the middle of an element.
    async fn point_at(&mut self, at: &Locator) -> Result<Point<Pixels>, Trouble> {
        let position = self.middle(at)?;
        if let Some(film) = &mut self.film {
            film.glide(position);
        }
        self.send(moved(position, false))?;
        Ok(position)
    }

    /// The pointer of a film.
    fn pointer(&mut self, press: Press) {
        if let Some(film) = &mut self.film {
            film.press(press);
        }
    }

    /// Keep a film where it is.
    fn linger(&mut self, ms: u64) {
        if let Some(film) = &mut self.film {
            film.show(ms);
        }
    }

    /// Turn the wheel, all at once unless a film shows it.
    async fn scroll(&mut self, at: &Locator, across: f32, down: f32) -> Result<(), Trouble> {
        let position = self.point_at(at).await?;
        let way = point(px(-across), px(-down));
        let parts = match self.film {
            Some(_) => pace::haul(way),
            None => vec![1.],
        };
        let mut turned = point(px(0.), px(0.));
        for part in parts {
            let now = point((way.x * part).round(), (way.y * part).round());
            self.send(PlatformInput::Scroll(ScrollEvent {
                position,
                delta: ScrollDelta::Pixels(now - turned),
                ..Default::default()
            }))?;
            turned = now;
            self.show(pace::FRAME).await?;
        }
        self.linger(pace::AFTER);
        self.drawn().await
    }

    /// Do something with the world outside, and give the page what it answers
    /// at once.
    async fn world(&mut self, world: &World) -> Result<(), Trouble> {
        let native = self.native;
        match world {
            World::CloseWindow => {
                if native.may_close() {
                    self.cx.update(|cx| native.end(cx));
                }
            }
            World::AdvanceTime(ms) => {
                let ticks = match self.film {
                    Some(_) => pace::ticks(*ms),
                    None => vec![*ms],
                };
                for tick in ticks {
                    self.window
                        .update(self.cx, |view, window, cx| {
                            world::advance(native, tick, view, window, cx);
                            native.tell_if_late();
                        })
                        .map_err(|error| Trouble::Defect(error.to_string()))?;
                    self.show(tick).await?;
                }
                return self.drawn().await;
            }
            other => {
                let outer = native.outer.as_ref().expect("a run with steps has one");
                outer.act(other)?;
            }
        }
        // Much of this shows nothing, and that takes no time.
        if !self.waits && self.look_again().await? {
            self.linger(pace::AFTER);
        }
        self.drawn().await
    }

    fn seen(&self, seen: &Seen) -> Result<Vec<String>, Trouble> {
        if *seen == Seen::Ended {
            return if self.native.has_ended() {
                Ok(vec!["true".into()])
            } else {
                Err("the application still runs".to_owned().into())
            };
        }
        let outer = self
            .native
            .outer
            .as_ref()
            .expect("a run with steps has one");
        Ok(outer
            .seen(seen)
            .map_or_else(|| vec!["nothing".into()], |line| vec![line]))
    }

    fn send(&mut self, event: PlatformInput) -> Result<(), Trouble> {
        // The view is not borrowed meanwhile, because its handlers borrow it.
        self.cx
            .update_window(self.window.into(), |_, window, cx| {
                window.dispatch_event(event, cx);
            })
            .map_err(|error| Trouble::Defect(error.to_string()))
    }

    /// Type a letter at a time, each as a key press that a field may take.
    async fn type_text(&mut self, text: &str) -> Result<(), Trouble> {
        if let Some(film) = &mut self.film {
            film.hide();
        }
        let last = text.chars().count();
        for (at, letter) in text.chars().enumerate() {
            if !self.look(|view, window| view.takes_text(window))? {
                return Err("nothing that takes text has the focus".to_owned().into());
            }
            let keystroke = Keystroke {
                key: letter.to_lowercase().to_string(),
                key_char: Some(letter.to_string()),
                ..Default::default()
            };
            self.cx
                .update_window(self.window.into(), |_, window, cx| {
                    window.dispatch_keystroke(keystroke, cx);
                })
                .map_err(|error| Trouble::Defect(error.to_string()))?;
            self.drawn().await?;
            if at + 1 < last {
                self.show(pace::LETTER).await?;
            }
        }
        self.show_end(pace::AFTER).await
    }

    /// Press, move in a few steps as a hand does, and let go.
    async fn drag(&mut self, at: &Locator, by: Point<Pixels>) -> Result<(), Trouble> {
        let from = self.point_at(at).await?;
        let parts = match self.film {
            Some(_) => pace::haul(by),
            None => vec![0.25, 0.5, 0.75, 1.],
        };
        self.send(down(from))?;
        self.pointer(Press::Down);
        self.show(pace::PRESS).await?;
        for part in parts {
            self.drawn().await?;
            let now = from + by * part;
            self.send(moved(now, true))?;
            if let Some(film) = &mut self.film {
                film.follow(now);
            }
            self.show(pace::FRAME).await?;
        }
        self.drawn().await?;
        self.send(up(from + by))?;
        self.pointer(Press::Released);
        self.show_end(pace::RELEASE).await?;
        self.pointer(Press::Up);
        self.linger(pace::AFTER);
        self.drawn().await
    }

    /// The middle of the one element that a locator finds.
    fn middle(&mut self, at: &Locator) -> Result<Point<Pixels>, Trouble> {
        self.look(|view, window| {
            let found = view.find(at, window);
            let [key] = found.keys[..] else {
                let count = match found.keys.len() {
                    0 => "none".to_owned(),
                    count => count.to_string(),
                };
                let reason = format!("expected one {at}, saw {count}");
                return Err(Trouble::Failed(reason, found));
            };
            match view.reachable(key, window) {
                Some(bounds) => Ok(bounds.center()),
                None => Err(format!("{at} is out of sight, so nobody could reach it").into()),
            }
        })?
    }

    /// Wait until the window has drawn everything that changed.
    async fn drawn(&mut self) -> Result<(), Trouble> {
        // More than a list takes to come to rest.
        const FRAMES: usize = 8;
        for _ in 0..FRAMES {
            self.frame().await?;
            if !self.look(|view, _| view.moving())? {
                break;
            }
        }
        Ok(())
    }

    async fn frame(&mut self) -> Result<(), Trouble> {
        let (sent, received) = async_channel::bounded(1);
        // It must not keep the channel open once the window is gone.
        let late = sent.downgrade();
        self.look(|_, window| {
            window.on_next_frame(move |window, _| {
                // The callbacks run before their frame is drawn.
                window.on_next_frame(move |_, _| {
                    let _ = sent.try_send(true);
                });
            });
        })?;
        // A system may draw no window that nobody can see.
        let executor = self.cx.background_executor().clone();
        let patience = executor.timer(PATIENCE);
        let _limit = executor.spawn(async move {
            patience.await;
            if let Some(late) = late.upgrade() {
                let _ = late.try_send(false);
            }
        });
        match received.recv().await {
            Ok(true) => Ok(()),
            Ok(false) => Err(Trouble::Defect(format!(
                "the window was not drawn for {} s; it may be covered, or the screen locked",
                PATIENCE.as_secs()
            ))),
            Err(_) => Err(Trouble::Defect(
                "the window closed before the steps ended".into(),
            )),
        }
    }

    fn look<T>(&mut self, look: impl FnOnce(&AppView, &mut Window) -> T) -> Result<T, Trouble> {
        self.window
            .update(self.cx, |view, window, _| look(view, window))
            .map_err(|error| Trouble::Defect(error.to_string()))
    }

    /// Every counter since the application started. An action starts its own
    /// count of the most elements in a frame.
    fn counts(&mut self, action: bool) -> Result<Counts, Trouble> {
        let (requests, open) = self.native.requests();
        self.look(|view, _| {
            let session = view.session().borrow();
            let totals = session.totals();
            let allocated = session.allocations();
            if action {
                view.made().forget();
            }
            // A maximum, unlike the others, starts again at each action.
            vec![
                ("turns", Some(totals.turns)),
                ("commands", Some(totals.commands)),
                ("command-bytes", Some(totals.command_bytes)),
                ("nodes-changed", Some(totals.nodes_changed)),
                ("nodes-removed", Some(totals.nodes_removed)),
                ("allocations", allocated.map(|used| used.calls)),
                ("allocated-bytes", allocated.map(|used| used.bytes)),
                ("frame-elements", Some(view.made().most() as u64)),
                ("requests", Some(requests)),
                ("requests-open", Some(open)),
                ("jobs", Some(COUNTERS.asked.get())),
                ("jobs-faulted", Some(COUNTERS.faulted.get())),
                ("jobs-open", Some(COUNTERS.open())),
                ("job-threads", Some(COUNTERS.threads.get())),
                ("job-allocations-open", Some(COUNTERS.allocations_open())),
                ("frame-views", Some(view.made().most_views() as u64)),
                ("frame-parts", Some(view.made().most_parts() as u64)),
            ]
        })
    }
}

fn down(position: Point<Pixels>) -> PlatformInput {
    PlatformInput::MouseDown(MouseDownEvent {
        button: MouseButton::Left,
        position,
        modifiers: Modifiers::default(),
        click_count: 1,
        first_mouse: false,
    })
}

fn up(position: Point<Pixels>) -> PlatformInput {
    PlatformInput::MouseUp(MouseUpEvent {
        button: MouseButton::Left,
        position,
        modifiers: Modifiers::default(),
        click_count: 1,
    })
}

fn moved(position: Point<Pixels>, pressed: bool) -> PlatformInput {
    PlatformInput::MouseMove(MouseMoveEvent {
        position,
        pressed_button: pressed.then_some(MouseButton::Left),
        modifiers: Modifiers::default(),
    })
}

/// What a locator finds. The properties are those of a single element.
fn describe(view: &AppView, window: &Window, at: &Locator) -> Vec<String> {
    let session = view.session().borrow();
    let tree = session.tree();
    let found = view.find(at, window);
    let mut answer = vec![format!("count {}", found.keys.len())];
    if let [key] = found.keys[..] {
        answer.extend([
            format!("text {}", escape(&semantics::text(tree, key))),
            format!("enabled {}", semantics::enabled(tree.node(key))),
            format!("shown {}", view.reachable(key, window).is_some()),
            format!("focused {}", view.focused(window) == Some(key)),
        ]);
    }
    if let [key] = found.keys[..] {
        let value = semantics::value(tree.node(key));
        answer.extend(value.map(|value| format!("value {}", escape(value))));
        let expanded = view.expanded(key, window);
        answer.extend(expanded.map(|open| format!("expanded {open}")));
    }
    answer.extend(names(&found));
    answer
}

#[cfg(feature = "capture")]
fn capture(
    session: std::rc::Rc<std::cell::RefCell<roc_gui_wire::session::Session>>,
    held: roc_gui_view::Held,
    size: gpui::Size<Pixels>,
    path: &str,
) -> Result<(), String> {
    crate::capture::write(session, held, size, path)
}

#[cfg(not(feature = "capture"))]
fn capture(
    _: std::rc::Rc<std::cell::RefCell<roc_gui_wire::session::Session>>,
    _: roc_gui_view::Held,
    _: gpui::Size<Pixels>,
    _: &str,
) -> Result<(), String> {
    Err("this host was built without the capture feature".into())
}
