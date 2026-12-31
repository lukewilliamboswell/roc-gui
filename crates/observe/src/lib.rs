//! The observatory's recorder.
//!
//! Whoever does a piece of work measures it and gives the `Recorder` a row.
//! A recorder that is off holds nothing: each call tests one pointer, reads no
//! clock and builds no row, because rows are built inside closures.

mod script;
mod tables;

#[cfg(all(feature = "sqlite", not(target_family = "wasm")))]
mod process;
#[cfg(all(feature = "sqlite", not(target_family = "wasm")))]
mod sqlite;

#[cfg(all(feature = "sqlite", not(target_family = "wasm")))]
pub use process::identity;
pub use script::Script;
#[cfg(all(feature = "sqlite", not(target_family = "wasm")))]
pub use sqlite::{Full, record_file};
pub use tables::*;

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

/// Where rows go. Natively that is a SQLite file, and on the web it is a
/// script that makes the same file.
pub trait Sink: Send {
    /// Take one row. Answers whether it was kept.
    fn record(&mut self, row: Row) -> bool;
    /// Write the last rows and close.
    fn finish(&mut self, last: Vec<Row>) -> Result<(), String>;
}

/// Something that this run can't measure, and why.
pub struct Absent {
    pub family: &'static str,
    /// `not_recorded` when the run had none, or `unavailable` when no
    /// component of ours could measure it.
    pub status: &'static str,
    pub reason: &'static str,
}

thread_local! {
    /// This thread does something that is not the application's.
    static ASIDE: Cell<bool> = const { Cell::new(false) };
}

static CURRENT: OnceLock<Recorder> = OnceLock::new();

/// The recorder of this process, for whoever is given none. It is off unless
/// `set_current` was called.
pub fn current() -> Recorder {
    CURRENT.get().cloned().unwrap_or_default()
}

/// Make this the recorder of the process. The first one stays.
pub fn set_current(recorder: Recorder) {
    let _ = CURRENT.set(recorder);
}

/// Keep that something was said to the developer, and not what.
pub fn log(kind: &'static str, text: &str) {
    let recorder = current();
    if let Some(at_ns) = recorder.now() {
        recorder.write(|| Log {
            id: recorder.id(),
            at_ns,
            kind,
            bytes: text.len() as u64,
        });
    }
}

/// Tell the developer something that does not end the program.
pub fn notice(text: &str) {
    log("notice", text);
    eprintln!("roc-gui: {text}");
}

/// A handle to the recording of this run, for any thread.
#[derive(Clone, Default)]
pub struct Recorder(Option<Arc<Shared>>);

struct Shared {
    /// Nanoseconds since any fixed instant.
    clock: Box<dyn Fn() -> u64 + Send + Sync>,
    began: u64,
    next: AtomicU64,
    kept: [AtomicU64; Family::ALL.len()],
    omitted: [AtomicU64; Family::ALL.len()],
    absent: Vec<Absent>,
    /// Syncs that changed something and that no frame has drawn yet.
    undrawn: Mutex<Vec<u64>>,
    /// `None` once the recording has ended.
    sink: Mutex<Option<Box<dyn Sink>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Recorder {
    /// A recorder that records nothing.
    pub fn off() -> Self {
        Self::default()
    }

    /// Start recording. Each pair of `metadata` says something about the run
    /// that a comparison needs.
    pub fn start(
        sink: Box<dyn Sink>,
        clock: Box<dyn Fn() -> u64 + Send + Sync>,
        metadata: Vec<(&'static str, String)>,
        absent: Vec<Absent>,
    ) -> Self {
        let recorder = Self(Some(Arc::new(Shared {
            began: clock(),
            clock,
            next: AtomicU64::new(1),
            kept: Default::default(),
            omitted: Default::default(),
            absent,
            undrawn: Mutex::default(),
            sink: Mutex::new(Some(sink)),
        })));
        let version = ("schema_version", SCHEMA_VERSION.to_string());
        for (key, value) in std::iter::once(version).chain(metadata) {
            recorder.write(|| Metadata { key, value });
        }
        let absent = recorder.0.iter().flat_map(|shared| &shared.absent);
        for absent in absent {
            recorder.write(|| MeasurementStatus {
                family: absent.family,
                status: absent.status,
                reason: absent.reason.into(),
                rows_recorded: 0,
                omitted: 0,
            });
        }
        recorder
    }

    fn active(&self) -> Option<&Shared> {
        self.0.as_deref().filter(|_| !ASIDE.get())
    }

    pub fn is_on(&self) -> bool {
        self.active().is_some()
    }

    /// Nanoseconds since recording began, when it is on.
    pub fn now(&self) -> Option<u64> {
        self.active()
            .map(|shared| (shared.clock)().saturating_sub(shared.began))
    }

    /// An id that no other row of the capture has.
    pub fn id(&self) -> u64 {
        self.active()
            .map_or(0, |shared| shared.next.fetch_add(1, Ordering::Relaxed))
    }

    /// Record what `row` makes, which runs only when recording is on.
    pub fn write<R: Into<Row>>(&self, row: impl FnOnce() -> R) {
        if let Some(shared) = self.active() {
            shared.write(row().into());
        }
    }

    /// Leave out what `work` does on this thread, because it is not the
    /// application's. Other threads go on with what is.
    pub fn aside<T>(&self, work: impl FnOnce() -> T) -> T {
        let was = ASIDE.replace(true);
        let result = work();
        ASIDE.set(was);
        result
    }

    /// Record a sync. The next frame to be drawn takes it as its cause when
    /// it changed anything.
    pub fn sync(&self, sync: TreeSync, work: &[(&'static str, usize)]) {
        let Some(shared) = self.active() else { return };
        let sync_id = sync.id;
        shared.write(sync.into());
        let done = work.iter().filter(|(_, count)| *count > 0);
        for &(op, count) in done.clone() {
            let count = count as u64;
            shared.write(SyncWork { sync_id, op, count }.into());
        }
        if done.count() > 0 {
            lock(&shared.undrawn).push(sync_id);
        }
    }

    /// Begin a frame, before its elements are made.
    pub fn begin_frame(&self) -> Option<Drawing> {
        let shared = self.active()?;
        Some(Drawing {
            recorder: self.clone(),
            start_ns: self.now()?,
            syncs: std::mem::take(&mut *lock(&shared.undrawn)),
        })
    }

    /// End the recording. `state` says how the run ended: `complete`, or what
    /// cut it short. Later rows are ignored.
    pub fn finish(&self, state: &'static str) -> Result<(), String> {
        let Some(shared) = &self.0 else { return Ok(()) };
        let Some(mut sink) = lock(&shared.sink).take() else {
            return Ok(());
        };
        let mut last = vec![
            Metadata {
                key: "final_state",
                value: state.into(),
            }
            .into(),
        ];
        for (index, family) in Family::ALL.iter().enumerate() {
            if matches!(
                family,
                Family::Metadata | Family::MeasurementStatus | Family::RecorderHealth
            ) || shared
                .absent
                .iter()
                .any(|absent| absent.family == family.table())
            {
                continue;
            }
            let omitted = shared.omitted[index].load(Ordering::Relaxed);
            let (status, reason) = if omitted == 0 {
                ("complete", String::new())
            } else {
                ("partial", "the writer fell behind".into())
            };
            last.push(
                MeasurementStatus {
                    family: family.table(),
                    status,
                    reason,
                    rows_recorded: shared.kept[index].load(Ordering::Relaxed),
                    omitted,
                }
                .into(),
            );
        }
        sink.finish(last)
    }
}

impl Shared {
    fn write(&self, row: Row) {
        let family = row.family as usize;
        if let Some(sink) = lock(&self.sink).as_mut() {
            let counts = if sink.record(row) {
                &self.kept
            } else {
                &self.omitted
            };
            counts[family].fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// A frame that is being drawn. One that is dropped before it ends hands its
/// syncs to the next frame, which is then the first to draw them.
pub struct Drawing {
    recorder: Recorder,
    start_ns: u64,
    syncs: Vec<u64>,
}

/// What each stage of a frame took.
#[derive(Clone, Copy, Debug, Default)]
pub struct Stages {
    pub build_ns: u64,
    pub layout_request_ns: u64,
    pub prepaint_ns: u64,
    pub paint_ns: u64,
}

impl Drawing {
    /// The recording's clock.
    pub fn now(&self) -> u64 {
        self.recorder.now().unwrap_or(self.start_ns)
    }

    /// The frame is painted. `drawn` counts its views and the parts that they
    /// placed, and `elements` what it made, by kind.
    pub fn end(
        mut self,
        stages: Stages,
        drawn: (usize, usize),
        elements: impl IntoIterator<Item = (&'static str, usize)>,
    ) {
        let recorder = self.recorder.clone();
        let id = recorder.id();
        recorder.write(|| Frame {
            id,
            start_ns: self.start_ns,
            end_ns: self.now(),
            build_ns: stages.build_ns,
            layout_request_ns: stages.layout_request_ns,
            prepaint_ns: stages.prepaint_ns,
            paint_ns: stages.paint_ns,
            views: drawn.0 as u64,
            parts: drawn.1 as u64,
        });
        for (element, count) in elements {
            if count > 0 {
                recorder.write(|| FrameElement {
                    frame_id: id,
                    element,
                    count: count as u64,
                });
            }
        }
        for sync_id in std::mem::take(&mut self.syncs) {
            recorder.write(|| FrameSync {
                frame_id: id,
                sync_id,
            });
        }
    }
}

impl Drop for Drawing {
    fn drop(&mut self) {
        if let (Some(shared), false) = (&self.recorder.0, self.syncs.is_empty()) {
            let mut undrawn = lock(&shared.undrawn);
            self.syncs.append(&mut undrawn);
            *undrawn = std::mem::take(&mut self.syncs);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Default)]
    struct Kept(Arc<Mutex<Vec<Row>>>);

    impl Sink for Kept {
        fn record(&mut self, row: Row) -> bool {
            // Refuse logs, as a writer that is behind would.
            let keep = row.family != Family::Log;
            if keep {
                lock(&self.0).push(row);
            }
            keep
        }
        fn finish(&mut self, last: Vec<Row>) -> Result<(), String> {
            lock(&self.0).extend(last);
            Ok(())
        }
    }

    fn started() -> (Recorder, Kept) {
        let kept = Kept::default();
        let ticks = AtomicU64::new(100);
        let recorder = Recorder::start(
            Box::new(kept.clone()),
            Box::new(move || ticks.fetch_add(1, Ordering::Relaxed)),
            Vec::new(),
            vec![Absent {
                family: "presentation",
                status: "unavailable",
                reason: "GPUI owns it",
            }],
        );
        (recorder, kept)
    }

    fn log() -> Log {
        Log {
            id: 1,
            at_ns: 0,
            kind: "notice",
            bytes: 1,
        }
    }

    #[test]
    fn a_recorder_that_is_off_makes_no_row_and_reads_no_clock() {
        let off = Recorder::off();
        off.write(|| -> Log { unreachable!("a row was made") });
        assert_eq!((off.now(), off.id(), off.is_on()), (None, 0, false));
        assert!(off.begin_frame().is_none());
        assert_eq!(size_of::<Recorder>(), size_of::<usize>());
    }

    #[test]
    fn a_frame_takes_the_syncs_that_no_frame_has_drawn() {
        let (recorder, kept) = started();
        let sync = |id, changed| {
            let sync = TreeSync {
                id,
                tick_id: 0,
                start_ns: 0,
                end_ns: 0,
            };
            recorder.sync(sync, &[("node-update", changed)]);
        };
        sync(1, 3);
        // Nothing changed, so there is nothing to draw.
        sync(2, 0);
        drop(recorder.begin_frame().unwrap());
        sync(3, 1);
        let elements = [("text", 2), ("button", 0)];
        recorder
            .begin_frame()
            .unwrap()
            .end(Stages::default(), (2, 1), elements);
        recorder
            .begin_frame()
            .unwrap()
            .end(Stages::default(), (2, 1), elements);
        let rows = lock(&kept.0);
        let of = |family| {
            rows.iter()
                .filter(|row| row.family == family)
                .collect::<Vec<_>>()
        };
        let drawn: Vec<_> = of(Family::FrameSync)
            .iter()
            .map(|row| row.values[1].clone())
            .collect();
        assert_eq!(drawn, [Value::Int(1), Value::Int(3)]);
        assert_eq!(of(Family::Frame).len(), 2);
        assert_eq!(of(Family::FrameElement).len(), 2);
    }

    #[test]
    fn only_the_thread_that_steps_aside_is_left_out() {
        let (recorder, kept) = started();
        let tick = || Tick {
            id: recorder.id(),
            cause: "event",
            start_ns: 0,
            end_ns: 1,
        };
        recorder.aside(|| {
            recorder.write(tick);
            std::thread::scope(|scope| scope.spawn(|| recorder.write(tick)).join().unwrap());
        });
        recorder.write(tick);
        let rows = lock(&kept.0);
        let ticks = rows.iter().filter(|row| row.family == Family::Tick);
        assert_eq!(ticks.count(), 2);
    }

    #[test]
    fn what_a_run_cannot_measure_is_said_from_the_start() {
        let (_recorder, kept) = started();
        let said = |row: &Row| row.family == Family::MeasurementStatus;
        assert_eq!(lock(&kept.0).iter().filter(|row| said(row)).count(), 1);
    }

    #[test]
    fn what_was_refused_makes_its_family_partial() {
        let (recorder, kept) = started();
        recorder.write(log);
        recorder.aside(|| recorder.write(log));
        recorder.finish("complete").unwrap();
        recorder.write(log);
        recorder.finish("again").unwrap();
        let rows = lock(&kept.0);
        let status = |family: &str| {
            let family = Value::Text(family.into());
            let row = rows
                .iter()
                .find(|row| row.family == Family::MeasurementStatus && row.values[0] == family);
            row.unwrap().values[1..].to_vec()
        };
        assert_eq!(status("logs")[0], Value::Text("partial".into()));
        assert_eq!(status("logs")[3], Value::Int(1));
        assert_eq!(status("turns")[0], Value::Text("complete".into()));
        assert_eq!(status("presentation")[0], Value::Text("unavailable".into()));
    }
}
