//! Runs steps against the open window. Input goes in as platform events, and
//! what a step finds goes to standard output for the `gui` tool to judge.
//!
//! An answer is `@LINE step` and then a line after a `|` for each thing to
//! say. `@done` ends a run whose every step was carried out.

use crate::run::Native;
use crate::{EXIT_FAILED, EXIT_FAULT, world};
use gpui::{
    AppContext, AsyncApp, ExternalPaths, FileDropEvent, KeyDownEvent, KeyUpEvent, Keystroke,
    Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput,
    Point, ScrollDelta, ScrollEvent, Window, WindowHandle, point, px,
};
use roc_gui_observe::{SpecStep, SpecWork};
use roc_gui_view::steps::{self, Found, Line, Locator, Seen, Step, World, escape, outline};
use roc_gui_view::{AppView, Host, semantics};
use roc_gui_workers::counters::COUNTERS;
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
    cx: &mut AsyncApp,
) -> i32 {
    let mut driver = Driver {
        window,
        native,
        cx,
        mark: Counts::new(),
        cost: Counts::new(),
    };
    if let Err(Trouble::Failed(reason, _) | Trouble::Defect(reason)) = driver.drawn().await {
        eprintln!("roc-gui: {reason}");
        return EXIT_FAULT;
    }
    for line in lines {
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

impl Driver<'_> {
    async fn step(&mut self, step: &Step) -> Result<Vec<String>, Trouble> {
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
                let (session, size, held) = self
                    .window
                    .update(self.cx, |view, window, cx| {
                        let session = view.session().clone();
                        (session, window.viewport_size(), view.held(window, cx))
                    })
                    .map_err(|error| Trouble::Defect(error.to_string()))?;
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
        let events = match action {
            Step::Click(at) => {
                let position = self.middle(at)?;
                vec![moved(position, false), down(position), up(position)]
            }
            Step::Hover(at) => vec![moved(self.middle(at)?, false)],
            Step::Type(text) => return self.type_text(text).await,
            Step::Scroll(at, across, down) => {
                let position = self.middle(at)?;
                vec![
                    moved(position, false),
                    PlatformInput::Scroll(ScrollEvent {
                        position,
                        delta: ScrollDelta::Pixels(point(px(-*across as f32), px(-*down as f32))),
                        ..Default::default()
                    }),
                ]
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
                return self.drawn().await;
            }
            Step::DropFiles(at, files) => {
                let position = self.middle(at)?;
                let outer = self.native.outer.as_ref();
                let outer = outer.expect("a run with steps has one");
                let paths = files.iter().map(|path| outer.there(path));
                let paths = ExternalPaths(paths.collect::<Result<_, _>>()?);
                for event in [
                    FileDropEvent::Entered { position, paths },
                    FileDropEvent::Pending { position },
                    FileDropEvent::Submit { position },
                ] {
                    self.send(PlatformInput::FileDrop(event))?;
                }
                return self.drawn().await;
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
                return self.drawn().await;
            }
            Step::World(world) => return self.world(world).await,
            Step::Press(keystroke) => vec![
                PlatformInput::KeyDown(KeyDownEvent {
                    keystroke: keystroke.clone(),
                    is_held: false,
                    prefer_character_input: false,
                }),
                PlatformInput::KeyUp(KeyUpEvent {
                    keystroke: keystroke.clone(),
                }),
            ],
            _ => unreachable!("only actions act"),
        };
        for event in events {
            self.send(event)?;
        }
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
            World::AdvanceTime(ms) => self
                .window
                .update(self.cx, |view, window, cx| {
                    world::advance(native, *ms, view, window, cx);
                    native.tell_if_late();
                })
                .map_err(|error| Trouble::Defect(error.to_string()))?,
            other => {
                let outer = native.outer.as_ref().expect("a run with steps has one");
                outer.act(other)?;
            }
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
        for letter in text.chars() {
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
        }
        Ok(())
    }

    /// Press, move in a few steps as a hand does, and let go.
    async fn drag(&mut self, at: &Locator, by: Point<Pixels>) -> Result<(), Trouble> {
        const MOVES: usize = 4;
        let from = self.middle(at)?;
        self.send(moved(from, false))?;
        self.send(down(from))?;
        for step in 1..=MOVES {
            self.drawn().await?;
            self.send(moved(from + by * (step as f32 / MOVES as f32), true))?;
        }
        self.drawn().await?;
        self.send(up(from + by))?;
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
        self.look(|_, window| {
            window.on_next_frame(move |window, _| {
                // The callbacks run before their frame is drawn.
                window.on_next_frame(move |_, _| {
                    let _ = sent.try_send(());
                });
            });
        })?;
        received
            .recv()
            .await
            .map_err(|_| Trouble::Defect("the window closed before the steps ended".into()))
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
