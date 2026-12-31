//! The native sink: a thread that writes rows to a SQLite file. It commits
//! ten times a second, so another process can read a capture that is still
//! being recorded.

use crate::script::insert;
use crate::{Absent, Family, Recorder, RecorderHealth, Row, Sample, Sink, Value, process, schema};
use rusqlite::types::{ToSqlOutput, ValueRef};
use rusqlite::{Connection, OpenFlags, ToSql, params_from_iter};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, channel, sync_channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Rows that may wait for the writer.
const QUEUE: usize = 1 << 16;
const COMMIT_EVERY: Duration = Duration::from_millis(100);
const SAMPLE_EVERY: Duration = Duration::from_millis(250);

/// How often to try to end the log when a reader has the capture open.
const FOLDS: usize = 5;

/// What to do with a row when the writer is behind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Full {
    /// Make the producer wait, so that nothing is lost. For runs that are
    /// judged by their counts.
    Wait,
    /// Leave the row out and count it. For a person, who must not wait.
    Omit,
}

/// Record to a new file at `path`.
pub fn record_file(
    path: &Path,
    full: Full,
    metadata: Vec<(&'static str, String)>,
    absent: Vec<Absent>,
) -> Result<Recorder, String> {
    if path.exists() {
        return Err("there is already a file with the recording's name".into());
    }
    let began = Instant::now();
    let connection = open(path).map_err(|error| format!("can't make the recording: {error}"))?;
    let (rows, received) = sync_channel(QUEUE);
    let waiting = Arc::new(AtomicU64::new(0));
    let writer = Writer {
        connection,
        waiting: waiting.clone(),
        health: RecorderHealth {
            id: 1,
            transactions: 0,
            rows_written: 0,
            queue_high_water: 0,
            writer_active_ns: 0,
        },
    };
    let writer = std::thread::Builder::new()
        .name("roc-gui-observe".into())
        .spawn(move || writer.run(received))
        .map_err(|error| format!("can't start the recorder: {error}"))?;
    let (stop, stopped) = channel();
    let recorder = Recorder::start(
        Box::new(File {
            rows: Some(rows),
            full,
            waiting,
            writer: Some(writer),
            stop,
        }),
        Box::new(move || began.elapsed().as_nanos() as u64),
        metadata,
        absent,
    );
    let sampled = recorder.clone();
    let sampler = std::thread::Builder::new()
        .name("roc-gui-sample".into())
        .spawn(move || sample(&sampled, &stopped))
        .map_err(|error| format!("can't start the sampler: {error}"))?;
    drop(sampler);
    Ok(recorder)
}

/// Sample now and then until the recording ends.
fn sample(recorder: &Recorder, stopped: &Receiver<()>) {
    loop {
        if let Some(at_ns) = recorder.now() {
            let used = process::usage();
            recorder.write(|| Sample {
                id: recorder.id(),
                at_ns,
                resident_bytes: used.resident_bytes,
                peak_resident_bytes: used.peak_resident_bytes,
                cpu_ns: used.cpu_ns,
            });
        }
        if stopped.recv_timeout(SAMPLE_EVERY) != Err(RecvTimeoutError::Timeout) {
            return;
        }
    }
}

fn open(path: &Path) -> rusqlite::Result<Connection> {
    let connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    connection.execute_batch(&format!(
        "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; BEGIN; {} COMMIT;",
        schema()
    ))?;
    connection.set_prepared_statement_cache_capacity(Family::ALL.len());
    Ok(connection)
}

/// The producers' side of the writer's queue.
struct File {
    rows: Option<SyncSender<Row>>,
    full: Full,
    waiting: Arc<AtomicU64>,
    writer: Option<JoinHandle<Result<(), String>>>,
    stop: Sender<()>,
}

impl File {
    fn send(&self, row: Row, full: Full) -> bool {
        let Some(rows) = &self.rows else { return false };
        self.waiting.fetch_add(1, Ordering::Relaxed);
        let kept = match full {
            Full::Wait => rows.send(row).is_ok(),
            Full::Omit => rows.try_send(row).is_ok(),
        };
        if !kept {
            self.waiting.fetch_sub(1, Ordering::Relaxed);
        }
        kept
    }
}

impl Sink for File {
    fn record(&mut self, row: Row) -> bool {
        self.send(row, self.full)
    }

    fn finish(&mut self, last: Vec<Row>) -> Result<(), String> {
        let _ = self.stop.send(());
        for row in last {
            self.send(row, Full::Wait);
        }
        self.rows = None;
        match self.writer.take().map(JoinHandle::join) {
            Some(Ok(result)) => result,
            _ => Err("the recorder stopped on a defect".into()),
        }
    }
}

struct Writer {
    connection: Connection,
    waiting: Arc<AtomicU64>,
    health: RecorderHealth,
}

impl Writer {
    /// Write until every sender is gone. After an error nobody receives, so
    /// producers find the queue closed and count what they lose.
    fn run(mut self, rows: Receiver<Row>) -> Result<(), String> {
        self.write_all(&rows)
            .map_err(|error| format!("can't write the recording: {error}"))
    }

    fn write_all(&mut self, rows: &Receiver<Row>) -> rusqlite::Result<()> {
        let mut open = false;
        let mut commit_at = Instant::now();
        loop {
            // With nothing to commit there is nothing to wake for.
            let received = if open {
                rows.recv_timeout(commit_at.saturating_duration_since(Instant::now()))
            } else {
                rows.recv().map_err(|_| RecvTimeoutError::Disconnected)
            };
            let began = Instant::now();
            match received {
                Ok(row) => {
                    if !open {
                        self.connection.execute_batch("BEGIN")?;
                        open = true;
                        commit_at = began + COMMIT_EVERY;
                    }
                    let waiting = self.waiting.fetch_sub(1, Ordering::Relaxed);
                    self.health.queue_high_water = self.health.queue_high_water.max(waiting);
                    self.insert(&row)?;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    if !open {
                        self.connection.execute_batch("BEGIN")?;
                    }
                    self.health.transactions += 1;
                    let health = self.health.clone();
                    self.insert(&health.into())?;
                    self.connection.execute_batch("COMMIT")?;
                    self.fold();
                    return Ok(());
                }
            }
            if open && Instant::now() >= commit_at {
                self.connection.execute_batch("COMMIT")?;
                self.health.transactions += 1;
                open = false;
            }
            self.health.writer_active_ns += began.elapsed().as_nanos() as u64;
        }
    }

    /// Make the capture one file, with nothing beside it, which is what people
    /// copy. Somebody who reads it can prevent that. Then what is written stays
    /// in the log beside it, and is whole too.
    fn fold(&self) {
        for _ in 0..FOLDS {
            let folded = self
                .connection
                .execute_batch("PRAGMA journal_mode = DELETE");
            if folded.is_ok() {
                return;
            }
            std::thread::sleep(COMMIT_EVERY);
        }
    }

    fn insert(&mut self, row: &Row) -> rusqlite::Result<()> {
        let holes = vec!["?"; row.values.len()].join(",");
        self.connection
            .prepare_cached(&format!("{}({holes})", insert(row.family)))?
            .execute(params_from_iter(&row.values))?;
        self.health.rows_written += 1;
        Ok(())
    }
}

impl ToSql for Value {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(ToSqlOutput::Borrowed(match self {
            Self::Null => ValueRef::Null,
            Self::Int(number) => ValueRef::Integer(*number),
            Self::Text(text) => ValueRef::Text(text.as_bytes()),
        }))
    }
}
