//! Runs steps against the open window. Input goes in as platform events, and
//! what a step finds goes to standard output for the `gui` tool to judge.
//!
//! An answer is `@LINE step` and then a line after a `|` for each thing to
//! say. `@done` ends a run whose every step was carried out.

use crate::{EXIT_FAILED, EXIT_FAULT};
use gpui::{
    AppContext, AsyncApp, Bounds, KeyDownEvent, KeyUpEvent, Modifiers, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, Point, Window, WindowHandle, point,
};
use roc_gui_observe::{SpecStep, SpecWork};
use roc_gui_view::steps::{self, Found, Line, Locator, Step, escape, outline};
use roc_gui_view::{AppView, semantics};
use roc_gui_wire::tree::Key;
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
    cx: &'a mut AsyncApp,
    /// The counters as they were before the last action.
    mark: Counts,
    /// What the last `work` step answered.
    cost: Counts,
}

/// The deterministic counters by name. `None` was not measured.
type Counts = Vec<(&'static str, Option<u64>)>;

/// The counters that say how much there is, not what an action did.
const LEVELS: [&str; 3] = ["jobs-open", "job-threads", "job-allocations-open"];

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
pub async fn run(lines: &[Line], window: WindowHandle<AppView>, cx: &mut AsyncApp) -> i32 {
    let mut driver = Driver {
        window,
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
            Step::Find(at) => self.look(|view, window| describe(view, window, at)),
            Step::Tree(at) => self.look(|view, _| {
                let session = view.session().borrow();
                let tree = session.tree();
                let shown = if at.is_empty() {
                    outline(tree, &steps::top(tree))
                } else {
                    let found = at.find(tree);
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
                let (session, size) =
                    self.look(|view, window| (view.session().clone(), window.viewport_size()))?;
                // Drawing the image is not the application's work.
                let recorder = crate::observing::recorder();
                recorder.aside(|| capture(session, size, path))?;
                Ok(Vec::new())
            }
            _ => unreachable!("every action acts"),
        }
    }

    /// Wait until a locator finds something, and until that is drawn.
    async fn wait(&mut self, at: &Locator) -> Result<Vec<String>, Trouble> {
        let started = Instant::now();
        loop {
            let found = self.look(|view, _| at.find(view.session().borrow().tree()))?;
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

    /// Do one action and wait until its result is drawn.
    async fn act(&mut self, action: &Step) -> Result<(), Trouble> {
        let events = match action {
            Step::Click(at) => {
                let position = self.middle(at)?;
                let modifiers = Modifiers::default();
                vec![
                    moved(position),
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
                ]
            }
            Step::Hover(at) => vec![moved(self.middle(at)?)],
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
            // The view is not borrowed meanwhile, because its handlers
            // borrow it.
            self.cx
                .update_window(self.window.into(), |_, window, cx| {
                    window.dispatch_event(event, cx);
                })
                .map_err(|error| Trouble::Defect(error.to_string()))?;
        }
        self.drawn().await
    }

    /// The middle of the one element that a locator finds.
    fn middle(&mut self, at: &Locator) -> Result<Point<Pixels>, Trouble> {
        self.look(|view, window| {
            let found = at.find(view.session().borrow().tree());
            let [key] = found.keys[..] else {
                let count = match found.keys.len() {
                    0 => "none".to_owned(),
                    count => count.to_string(),
                };
                let reason = format!("expected one {at}, saw {count}");
                return Err(Trouble::Failed(reason, found));
            };
            match shown(view, window, key) {
                Some(bounds) => Ok(bounds.center()),
                None => Err(format!("{at} is outside the window, so nobody could reach it").into()),
            }
        })?
    }

    /// Wait until the window has drawn everything that changed.
    async fn drawn(&mut self) -> Result<(), Trouble> {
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
                ("jobs", Some(COUNTERS.asked.get())),
                ("jobs-faulted", Some(COUNTERS.faulted.get())),
                ("jobs-open", Some(COUNTERS.open())),
                ("job-threads", Some(COUNTERS.threads.get())),
                ("job-allocations-open", Some(COUNTERS.allocations_open())),
            ]
        })
    }
}

fn moved(position: Point<Pixels>) -> PlatformInput {
    PlatformInput::MouseMove(MouseMoveEvent {
        position,
        pressed_button: None,
        modifiers: Modifiers::default(),
    })
}

/// The part of an element that is inside the window.
fn shown(view: &AppView, window: &Window, key: Key) -> Option<Bounds<Pixels>> {
    let inside = Bounds {
        origin: point(Pixels::ZERO, Pixels::ZERO),
        size: window.viewport_size(),
    };
    let seen = view.place(key)?.bounds.intersect(&inside);
    (seen.size.width > Pixels::ZERO && seen.size.height > Pixels::ZERO).then_some(seen)
}

/// What a locator finds. The properties are those of a single element.
fn describe(view: &AppView, window: &Window, at: &Locator) -> Vec<String> {
    let session = view.session().borrow();
    let tree = session.tree();
    let found = at.find(tree);
    let mut answer = vec![format!("count {}", found.keys.len())];
    if let [key] = found.keys[..] {
        answer.extend([
            format!("text {}", escape(&tree.caption(key))),
            format!("enabled {}", semantics::enabled(tree.node(key))),
            format!("shown {}", shown(view, window, key).is_some()),
            format!("focused {}", view.focused(window) == Some(key)),
        ]);
    }
    answer.extend(names(&found));
    answer
}

#[cfg(feature = "capture")]
fn capture(
    session: std::rc::Rc<std::cell::RefCell<roc_gui_wire::session::Session>>,
    size: gpui::Size<Pixels>,
    path: &str,
) -> Result<(), String> {
    crate::capture::write(session, size, path)
}

#[cfg(not(feature = "capture"))]
fn capture(
    _: std::rc::Rc<std::cell::RefCell<roc_gui_wire::session::Session>>,
    _: gpui::Size<Pixels>,
    _: &str,
) -> Result<(), String> {
    Err("this host was built without the capture feature".into())
}
