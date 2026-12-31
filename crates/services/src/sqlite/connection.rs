//! One SQLite connection. It runs a request's bytes and gives an answer's
//! bytes, as `platform/Sqlite.roc` writes and reads them.
//!
//! One thread at a time uses it, and not always the same one. A statement
//! outlives a call only when a job reads its rows a piece at a time.
//!
//! Ported from native-macos `SqliteDatabase.swift`, e8f4e65, UPL-1.0,
//! © 2026 Luke Boswell.

use libsqlite3_sys as ffi;
use roc_gui_wire::reader::Reader;
use roc_gui_workers::files::FileData;
use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::ptr::{NonNull, null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Instant;

use crate::lock;

/// The longest value, row and result.
const MOST_BYTES: usize = 16 << 20;
const MOST_ROWS: usize = 100_000;
const MOST_SQL: c_int = 1 << 20;
const MOST_PARAMETERS: c_int = 32_766;
/// What one call reads of a stream of rows.
const PIECE_ROWS: usize = 256;
const PIECE_BYTES: usize = 256 << 10;

pub(super) const CLOSED: u8 = 48;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Failure {
    Sql {
        code: c_int,
        message: String,
    },
    NotPrepared {
        code: c_int,
        message: String,
    },
    Refused(Refusal),
    /// Another program wrote to a file that this reads without locks.
    FileChanged,
    /// The platform wrote a request that means nothing.
    Malformed(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Refusal {
    NotOneStatement,
    NotAQuery,
    ReturnsRows,
    Parameters { expected: u64, given: u64 },
    Forbidden,
    RowTooLarge(u64),
    Undone,
}

impl From<String> for Failure {
    fn from(why: String) -> Self {
        Self::Malformed(why)
    }
}

type Result<T> = std::result::Result<T, Failure>;

impl Failure {
    pub(super) fn cannot_open(why: &io::Error) -> Self {
        let is_full = why.kind() == io::ErrorKind::StorageFull;
        Self::Sql {
            code: if is_full {
                ffi::SQLITE_FULL
            } else {
                ffi::SQLITE_CANTOPEN
            },
            message: "there is no folder for the database".into(),
        }
    }

    fn is_busy(&self) -> bool {
        matches!(self, Self::Sql { code, .. } if code & 0xff == ffi::SQLITE_BUSY)
    }

    /// The bytes of the answer. `asks_again` says that the job can repeat what
    /// found the database busy. The error is a sentence about a malformed
    /// request.
    pub(super) fn answer(self, asks_again: bool) -> std::result::Result<Vec<u8>, String> {
        let mut out = Vec::new();
        match self {
            _ if asks_again && self.is_busy() => {
                // The job waits and asks again. This clock says for how long.
                out.push(222);
                out.extend(now_ms().to_le_bytes());
            }
            Self::Sql { code, message } => {
                out.push(219);
                out.extend(code.to_le_bytes());
                out.extend(message.as_bytes());
            }
            Self::NotPrepared { code, message } => {
                out.push(220);
                // SAFETY: this reads a constant.
                let version = unsafe { ffi::sqlite3_libversion_number() };
                out.extend(version.to_le_bytes());
                out.extend(code.to_le_bytes());
                out.extend(message.as_bytes());
            }
            Self::FileChanged => out.push(223),
            Self::Refused(refusal) => {
                out.push(221);
                match refusal {
                    Refusal::NotOneStatement => out.push(0),
                    Refusal::NotAQuery => out.push(1),
                    Refusal::ReturnsRows => out.push(2),
                    Refusal::Parameters { expected, given } => {
                        out.push(3);
                        out.extend(expected.to_le_bytes());
                        out.extend(given.to_le_bytes());
                    }
                    Refusal::Forbidden => out.push(4),
                    Refusal::RowTooLarge(limit) => {
                        out.push(6);
                        out.extend(limit.to_le_bytes());
                    }
                    Refusal::Undone => out.push(7),
                }
            }
            Self::Malformed(why) => return Err(why),
        }
        Ok(out)
    }
}

/// Milliseconds since the first call.
pub(super) fn now_ms() -> u64 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    START.elapsed().as_millis() as u64 + 1
}

/// Which database, and what may happen to it.
pub(super) enum Which {
    /// It is only in memory.
    Memory,
    /// A file of the application's. One that does not last goes with this run,
    /// so none of its commits waits for the disk.
    Own { path: PathBuf, lasts: bool },
    /// A file that the person picked, to read only. SQLite reads one that is
    /// `still` without locks, and makes no file beside it.
    Picked {
        path: PathBuf,
        file: Arc<FileData>,
        is_still: bool,
    },
}

/// What the authorizer looks at and sets. SQLite calls it on the thread that
/// uses the connection.
#[derive(Default)]
struct Rules {
    /// It denied something. SQLite has no code of its own for that.
    is_denied: AtomicBool,
    /// VACUUM runs a transaction of its own, after it attached its file.
    is_vacuum: AtomicBool,
    /// The host itself begins or ends a transaction.
    is_host: AtomicBool,
    /// A statement is compiled, and does not run yet.
    is_compiling: AtomicBool,
}

fn set(flag: &AtomicBool, value: bool) {
    flag.store(value, Ordering::Relaxed);
}

fn get(flag: &AtomicBool) -> bool {
    flag.load(Ordering::Relaxed)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Transaction {
    None,
    Open,
    /// SQLite undid it after a failure. Nothing runs before the job ends it.
    Undone,
}

/// The rows of a statement that a job reads a piece at a time.
#[derive(Default)]
struct Stream {
    statement: Option<Statement>,
    /// The statement is at a row that no piece has.
    has_row: bool,
    /// The rows that were kept before a write.
    kept: Option<Kept>,
    /// What comes after the last row that could be read.
    failure: Option<Failure>,
    /// How many pieces the job has.
    given: u64,
}

pub(super) struct Connection {
    db: NonNull<ffi::sqlite3>,
    rules: Box<Rules>,
    /// Ends a statement that runs. SQLite reads it, so it is freed last.
    _stop: Arc<AtomicBool>,
    longest_value: usize,
    reads_only: bool,
    /// The person's file, when SQLite reads it without locks.
    still: Option<Arc<FileData>>,
    /// The job began a transaction and has not ended it.
    has_begun: bool,
    /// The job ended it, and SQLite has not undone it yet. Nothing runs before
    /// that.
    must_undo: bool,
    streams: HashMap<u64, Stream>,
    next_stream: u64,
}

// SAFETY: SQLite is opened with its own mutex, and `Connection` is used by one
// thread at a time.
unsafe impl Send for Connection {}

/// The files that a connection gives a write-ahead log now. SQLite can refuse
/// both of two that do so at once to a new file, so the second is refused
/// before it touches the file, and asks again.
static OPENING: LazyLock<Mutex<HashSet<PathBuf>>> = LazyLock::new(Mutex::default);

struct Opening(PathBuf);

impl Opening {
    fn of(path: &Path) -> Result<Self> {
        if lock(&OPENING).insert(path.to_owned()) {
            return Ok(Self(path.to_owned()));
        }
        Err(Failure::Sql {
            code: ffi::SQLITE_BUSY,
            message: "another job opens the database".into(),
        })
    }
}

impl Drop for Opening {
    fn drop(&mut self) {
        lock(&OPENING).remove(&self.0);
    }
}

unsafe extern "C" fn is_stopped(stop: *mut c_void) -> c_int {
    // SAFETY: the connection keeps the flag for as long as it is open.
    c_int::from(get(unsafe { &*stop.cast::<AtomicBool>() }))
}

impl Connection {
    /// `stop` ends a statement that runs, and every later one, once it is set.
    pub(super) fn open(which: Which, stop: Arc<AtomicBool>) -> Result<Self> {
        let (path, reads_only, still) = match &which {
            Which::Memory => (CString::from(c":memory:"), false, None),
            Which::Own { path, .. } => (c_path(path, "")?, false, None),
            Which::Picked {
                path,
                file,
                is_still,
            } => {
                let still = is_still.then(|| file.clone());
                let path = if *is_still {
                    still_uri(path)
                } else {
                    c_path(path, "")?
                };
                (path, true, still)
            }
        };
        let _opening = match &which {
            Which::Own { path, .. } => Some(Opening::of(path)?),
            _ => None,
        };
        let mut mode = ffi::SQLITE_OPEN_FULLMUTEX;
        mode |= match &which {
            Which::Picked { .. } => ffi::SQLITE_OPEN_READONLY,
            // The folder is given without links, so one is the file itself.
            Which::Own { .. } => {
                ffi::SQLITE_OPEN_READWRITE | ffi::SQLITE_OPEN_CREATE | ffi::SQLITE_OPEN_NOFOLLOW
            }
            Which::Memory => ffi::SQLITE_OPEN_READWRITE | ffi::SQLITE_OPEN_CREATE,
        };
        if still.is_some() {
            mode |= ffi::SQLITE_OPEN_URI;
        }
        let mut db = null_mut();
        // SAFETY: the path ends in a zero, and `db` has room for a pointer.
        let status = unsafe { ffi::sqlite3_open_v2(path.as_ptr(), &mut db, mode, null()) };
        let Some(db) = NonNull::new(db) else {
            return Err(Failure::Sql {
                code: status,
                message: "SQLite has no memory for a database".into(),
            });
        };
        // The connection closes itself from here on.
        let mut connection = Self {
            db,
            rules: Box::default(),
            _stop: stop.clone(),
            longest_value: MOST_BYTES,
            reads_only,
            still,
            has_begun: false,
            must_undo: false,
            streams: HashMap::new(),
            next_stream: 0,
        };
        connection.check(status)?;
        // SAFETY: the connection is open, and it keeps `stop` until it closes.
        unsafe {
            ffi::sqlite3_limit(db.as_ptr(), ffi::SQLITE_LIMIT_LENGTH, MOST_BYTES as c_int);
            ffi::sqlite3_limit(db.as_ptr(), ffi::SQLITE_LIMIT_SQL_LENGTH, MOST_SQL);
            ffi::sqlite3_limit(
                db.as_ptr(),
                ffi::SQLITE_LIMIT_VARIABLE_NUMBER,
                MOST_PARAMETERS,
            );
            let longest = ffi::sqlite3_limit(db.as_ptr(), ffi::SQLITE_LIMIT_LENGTH, -1);
            connection.longest_value = longest as usize;
            let stop = Arc::as_ptr(&stop).cast_mut().cast();
            ffi::sqlite3_progress_handler(db.as_ptr(), 1000, Some(is_stopped), stop);
        }
        match connection.set_up(&which) {
            Err(_) if connection.is_changed() => return Err(Failure::FileChanged),
            other => other?,
        }
        let rules: *const Rules = &*connection.rules;
        // SAFETY: the rules are in a box that lives as long as the connection.
        let status = unsafe {
            ffi::sqlite3_set_authorizer(db.as_ptr(), Some(authorize), rules.cast_mut().cast())
        };
        connection.check(status)?;
        Ok(connection)
    }

    fn set_up(&mut self, which: &Which) -> Result<()> {
        self.execute(c"PRAGMA foreign_keys=ON; PRAGMA trusted_schema=OFF; PRAGMA temp_store=FILE")?;
        match which {
            Which::Memory => return Ok(()),
            Which::Picked { .. } => {}
            Which::Own { lasts: true, .. } => self.execute(
                c"PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; PRAGMA fullfsync=ON",
            )?,
            Which::Own { lasts: false, .. } => {
                self.execute(c"PRAGMA journal_mode=WAL; PRAGMA synchronous=OFF")?;
            }
        }
        // This reads the header, so a file that is no database fails here.
        self.execute(c"PRAGMA schema_version")
    }

    /// Another program wrote to a file that is read without locks, or to a log
    /// that it made beside it.
    fn is_changed(&self) -> bool {
        let Some(still) = &self.still else {
            return false;
        };
        still.path().is_none_or(|path| !has_empty_log(&path))
    }

    fn check(&self, status: c_int) -> Result<()> {
        if status == ffi::SQLITE_OK {
            Ok(())
        } else {
            Err(self.failure(status))
        }
    }

    fn failure(&self, status: c_int) -> Failure {
        // SAFETY: the connection is open. The message is copied before SQLite
        // changes it.
        let (extended, message) = unsafe {
            let message = CStr::from_ptr(ffi::sqlite3_errmsg(self.db.as_ptr()));
            (
                ffi::sqlite3_extended_errcode(self.db.as_ptr()),
                message.to_string_lossy().into_owned(),
            )
        };
        let is_same = extended & 0xff == status & 0xff;
        Failure::Sql {
            code: if is_same { extended } else { status },
            message,
        }
    }

    fn execute(&self, sql: &CStr) -> Result<()> {
        // SAFETY: the connection is open and the text ends in a zero.
        let status = unsafe {
            ffi::sqlite3_exec(self.db.as_ptr(), sql.as_ptr(), None, null_mut(), null_mut())
        };
        self.check(status)
    }

    fn execute_as_host(&self, sql: &CStr) -> Result<()> {
        set(&self.rules.is_host, true);
        let result = self.execute(sql);
        set(&self.rules.is_host, false);
        result
    }

    fn is_in_transaction(&self) -> bool {
        // SAFETY: the connection is open.
        unsafe { ffi::sqlite3_get_autocommit(self.db.as_ptr()) == 0 }
    }

    fn transaction(&self) -> Transaction {
        match (self.has_begun, self.is_in_transaction()) {
            (false, _) => Transaction::None,
            (true, true) => Transaction::Open,
            (true, false) => Transaction::Undone,
        }
    }

    // -- Requests --

    /// Run one request and give its answer.
    pub(super) fn run(&mut self, request: &[u8]) -> std::result::Result<Vec<u8>, String> {
        set(&self.rules.is_denied, false);
        set(&self.rules.is_vacuum, false);
        let result = self.perform(&mut Reader::new(request));
        match result {
            Err(Failure::Malformed(why)) => Err(why),
            // What SQLite read can mix two versions of the file, and so can
            // its error.
            _ if self.is_changed() => Failure::FileChanged.answer(true),
            Ok(answer) => Ok(answer),
            Err(failure) => failure.answer(true),
        }
    }

    fn perform(&mut self, input: &mut Reader<'_>) -> Result<Vec<u8>> {
        if self.must_undo {
            self.rollback()?;
        }
        let request = input.u8()?;
        match request {
            2 => return self.begin(input.u8()? == 1),
            3 => return self.commit(),
            4 => {
                self.rollback()?;
                return Ok(vec![0]);
            }
            _ => {}
        }
        // A failure can undo the transaction. A later statement would then
        // commit by itself.
        if self.transaction() == Transaction::Undone {
            return Err(Failure::Refused(Refusal::Undone));
        }
        match request {
            0 => self.query(input),
            1 => self.change(input),
            6 => self.change_each(input),
            8 => self.open_rows(input),
            other => Err(format!("no request to a database has the number {other}").into()),
        }
    }

    fn query(&mut self, input: &mut Reader<'_>) -> Result<Vec<u8>> {
        let most = (input.u32()? as usize).min(MOST_ROWS);
        let statement = self.prepare(input)?;
        self.expect_query(&statement)?;
        self.bind(input, &statement)?;
        let mut has_row = self.step(&statement)?;
        let mut late = None;
        let answer = self.rows(&statement, &mut has_row, most, MOST_BYTES, &mut late)?;
        late.map_or(Ok(answer), Err)
    }

    fn expect_query(&self, statement: &Statement) -> Result<()> {
        if statement.width() > 0 && statement.reads_only() {
            Ok(())
        } else {
            Err(Failure::Refused(Refusal::NotAQuery))
        }
    }

    /// Write rows from the one that the statement is at, as an answer. SQLite
    /// may compile the statement again at its first step, when the tables
    /// changed, so this looks at the columns after it. A failure after a row is
    /// `late`.
    fn rows(
        &self,
        statement: &Statement,
        has_row: &mut bool,
        most_rows: usize,
        most_bytes: usize,
        late: &mut Option<Failure>,
    ) -> Result<Vec<u8>> {
        let width = statement.width();
        let mut answer = vec![0, 0];
        answer.extend(width.to_le_bytes());
        answer.extend([0; 4]);
        for column in 0..width {
            let name = statement.name(column);
            let name = name.ok_or_else(|| self.failure(ffi::SQLITE_NOMEM))?;
            put_bytes(&mut answer, name);
        }
        let mut count = 0usize;
        while *has_row && count < most_rows {
            let size: usize = (0..width).map(|column| statement.size(column)).sum();
            if size <= MOST_BYTES && count > 0 && answer.len() + size > most_bytes {
                break;
            }
            let row = if size > MOST_BYTES {
                Err(self.row_too_large())
            } else {
                for column in 0..width {
                    statement.put(&mut answer, column);
                }
                count += 1;
                self.step(statement)
            };
            match row {
                Ok(more) => *has_row = more,
                Err(failure) if count == 0 => return Err(failure),
                Err(failure) => {
                    *late = Some(failure);
                    break;
                }
            }
        }
        answer[1] = u8::from(*has_row || late.is_some());
        answer[6..10].copy_from_slice(&(count as u32).to_le_bytes());
        Ok(answer)
    }

    fn row_too_large(&self) -> Failure {
        Failure::Refused(Refusal::RowTooLarge(self.longest_value as u64))
    }

    // -- Changes --

    fn change(&mut self, input: &mut Reader<'_>) -> Result<Vec<u8>> {
        let statement = self.prepare(input)?;
        if statement.width() != 0 {
            return Err(Failure::Refused(Refusal::ReturnsRows));
        }
        self.bind(input, &statement)?;
        self.keep_streams(Some(&statement));
        let changed = self.run_to_end(&statement)?;
        Ok(self.changes(changed))
    }

    /// Run one statement once for each list of parameters.
    fn change_each(&mut self, input: &mut Reader<'_>) -> Result<Vec<u8>> {
        let statement = self.prepare(input)?;
        if statement.width() != 0 {
            return Err(Failure::Refused(Refusal::ReturnsRows));
        }
        self.keep_streams(Some(&statement));
        let mut changed = 0;
        while !input.done() {
            self.bind(input, &statement)?;
            changed += self.run_to_end(&statement)?;
            statement.reset();
        }
        Ok(self.changes(changed))
    }

    fn run_to_end(&self, statement: &Statement) -> Result<u64> {
        // SAFETY: the connection is open.
        let total = || unsafe { ffi::sqlite3_total_changes64(self.db.as_ptr()) };
        let before = total();
        while self.step(statement)? {}
        // The number of the last statement stays after one that changes no
        // table's rows, such as CREATE TABLE.
        if total() == before {
            return Ok(0);
        }
        // SAFETY: the connection is open.
        Ok(unsafe { ffi::sqlite3_changes64(self.db.as_ptr()) } as u64)
    }

    fn changes(&self, changed: u64) -> Vec<u8> {
        let mut answer = vec![0];
        answer.extend(changed.to_le_bytes());
        // SAFETY: the connection is open.
        let last = unsafe { ffi::sqlite3_last_insert_rowid(self.db.as_ptr()) };
        answer.extend(last.to_le_bytes());
        answer
    }

    // -- Transactions --

    /// Begin a transaction, and answer whether this did. `joins` allows one
    /// that is open already. A writer takes its place now, so it never has to
    /// give up halfway because another one wrote first.
    fn begin(&mut self, joins: bool) -> Result<Vec<u8>> {
        if self.transaction() != Transaction::None {
            return if joins {
                Ok(vec![0, 0])
            } else {
                Err(Failure::Refused(Refusal::Forbidden))
            };
        }
        self.keep_streams(None);
        self.execute_as_host(if self.reads_only {
            c"BEGIN"
        } else {
            c"BEGIN IMMEDIATE"
        })?;
        self.has_begun = true;
        Ok(vec![0, 1])
    }

    /// A commit that finds the database busy leaves the transaction open, so
    /// the job can ask again.
    fn commit(&mut self) -> Result<Vec<u8>> {
        if self.transaction() != Transaction::Open {
            self.has_begun = false;
            return Err(Failure::Refused(Refusal::Undone));
        }
        if let Err(failure) = self.execute_as_host(c"COMMIT") {
            if !failure.is_busy() {
                // One that fails is tried again before the next request.
                let _ = self.rollback();
            }
            return Err(failure);
        }
        self.has_begun = false;
        Ok(vec![0])
    }

    /// Rows that a job still reads can be of the transaction, so they are kept.
    /// When this fails, each later request tries again first and gives that
    /// failure, so no write goes into a transaction that nobody commits.
    fn rollback(&mut self) -> Result<()> {
        self.must_undo = true;
        if self.is_in_transaction() {
            self.keep_streams(None);
            self.execute_as_host(c"ROLLBACK")?;
        }
        self.must_undo = false;
        self.has_begun = false;
        Ok(())
    }

    // -- Streams of rows --

    /// Start to read a statement's rows. The answer has the number of the
    /// stream, or 0 when the first piece is all.
    fn open_rows(&mut self, input: &mut Reader<'_>) -> Result<Vec<u8>> {
        let statement = self.prepare(input)?;
        self.expect_query(&statement)?;
        self.bind(input, &statement)?;
        let mut stream = Stream {
            has_row: self.step(&statement)?,
            statement: Some(statement),
            given: 1,
            ..Stream::default()
        };
        let (piece, is_over) = self.next_piece(&mut stream)?;
        let number = if is_over {
            0
        } else {
            self.next_stream += 1;
            self.streams.insert(self.next_stream, stream);
            self.next_stream
        };
        let mut answer = vec![0];
        answer.extend(number.to_le_bytes());
        answer.extend(&piece[1..]);
        Ok(answer)
    }

    /// Piece `number` of a stream, counted from 0. `None` says that the job
    /// read it before.
    pub(super) fn piece(&mut self, id: u64, number: u64) -> Option<Vec<u8>> {
        set(&self.rules.is_denied, false);
        let Some(mut stream) = self.streams.remove(&id) else {
            return Some(vec![CLOSED]);
        };
        if stream.given != number {
            self.streams.insert(id, stream);
            return None;
        }
        stream.given += 1;
        let result = self.next_piece(&mut stream);
        if self.is_changed() {
            return Failure::FileChanged.answer(false).ok();
        }
        match result {
            Ok((piece, is_over)) => {
                if !is_over {
                    self.streams.insert(id, stream);
                }
                Some(piece)
            }
            // The rows before have gone to the job, so it can't ask again.
            Err(failure) => failure.answer(false).ok(),
        }
    }

    pub(super) fn end_stream(&mut self, id: u64) {
        self.streams.remove(&id);
    }

    /// The next piece, and whether it is the last.
    fn next_piece(&self, stream: &mut Stream) -> Result<(Vec<u8>, bool)> {
        if let Some(kept) = &mut stream.kept
            && !kept.is_at_end()
        {
            let piece = kept.next().map_err(|_| lost_rows())?;
            let is_over = kept.is_at_end() && stream.failure.is_none();
            return Ok((piece, is_over));
        }
        let Some(statement) = &stream.statement else {
            return Err(stream.failure.take().unwrap_or_else(lost_rows));
        };
        let piece = self.rows(
            statement,
            &mut stream.has_row,
            PIECE_ROWS,
            PIECE_BYTES,
            &mut stream.failure,
        )?;
        if stream.failure.is_some() || !stream.has_row {
            stream.statement = None;
        }
        Ok((
            piece,
            stream.statement.is_none() && stream.failure.is_none(),
        ))
    }

    /// Before a write or a transaction, read what jobs still read into files. A
    /// statement that is halfway would otherwise see the write or not, as it
    /// happens, and a connection that reads an old state of the database can't
    /// write to it. VACUUM and DROP TABLE want no other statement at all.
    fn keep_streams(&mut self, before: Option<&Statement>) {
        if before.is_some_and(Statement::reads_only) {
            return;
        }
        let mut streams = std::mem::take(&mut self.streams);
        for stream in streams.values_mut() {
            if stream.statement.is_some() {
                match self.keep(stream) {
                    Ok(kept) => stream.kept = Some(kept),
                    Err(_) => {
                        stream.statement = None;
                        stream.failure = Some(lost_rows());
                    }
                }
            }
        }
        self.streams = streams;
    }

    /// Read the rest of the rows into a file, a piece at a time.
    fn keep(&self, stream: &mut Stream) -> io::Result<Kept> {
        let mut file = BufWriter::new(tempfile::tempfile()?);
        let mut size = 0;
        while let Some(statement) = &stream.statement {
            let piece = self.rows(
                statement,
                &mut stream.has_row,
                PIECE_ROWS,
                PIECE_BYTES,
                &mut stream.failure,
            );
            match piece {
                Ok(piece) => {
                    file.write_all(&(piece.len() as u64).to_le_bytes())?;
                    file.write_all(&piece)?;
                    size += 8 + piece.len() as u64;
                }
                Err(failure) => stream.failure = Some(failure),
            }
            if stream.failure.is_some() || !stream.has_row {
                stream.statement = None;
            }
        }
        let mut file = file.into_inner().map_err(io::IntoInnerError::into_error)?;
        file.seek(SeekFrom::Start(0))?;
        Ok(Kept {
            file: BufReader::new(file),
            at: 0,
            size,
        })
    }

    // -- Statements --

    fn prepare(&self, input: &mut Reader<'_>) -> Result<Statement> {
        let len = input.u32()? as usize;
        let sql = input.raw(len)?;
        let one = Failure::Refused(Refusal::NotOneStatement);
        // SQLite stops reading at a zero byte.
        if sql.contains(&0) {
            return Err(one);
        }
        let (statement, mut rest) = self.compile(sql)?;
        let Some(statement) = statement else {
            return Err(one);
        };
        // White space and comments may follow, and nothing else.
        while !rest.is_empty() {
            match self.compile(rest) {
                Ok((None, after)) if after.len() < rest.len() => rest = after,
                _ => return Err(one),
            }
        }
        Ok(statement)
    }

    /// Compile the first statement, if there is one, and give what follows it.
    fn compile<'a>(&self, sql: &'a [u8]) -> Result<(Option<Statement>, &'a [u8])> {
        if sql.len() > MOST_SQL as usize {
            return Err(Failure::NotPrepared {
                code: ffi::SQLITE_TOOBIG,
                message: "statement too long".into(),
            });
        }
        if sql.is_empty() {
            return Ok((None, sql));
        }
        let start = sql.as_ptr().cast::<c_char>();
        let (mut statement, mut tail) = (null_mut(), null());
        set(&self.rules.is_compiling, true);
        // SAFETY: the text has as many bytes as this says, and the connection
        // is open.
        let status = unsafe {
            let len = sql.len() as c_int;
            ffi::sqlite3_prepare_v2(self.db.as_ptr(), start, len, &mut statement, &mut tail)
        };
        set(&self.rules.is_compiling, false);
        if status != ffi::SQLITE_OK {
            if get(&self.rules.is_denied) {
                return Err(Failure::Refused(Refusal::Forbidden));
            }
            // SQLite reads the tables' definitions here, so it can also find
            // the database busy or damaged.
            return Err(match self.failure(status) {
                Failure::Sql { code, message }
                    if matches!(status, ffi::SQLITE_ERROR | ffi::SQLITE_TOOBIG) =>
                {
                    Failure::NotPrepared { code, message }
                }
                other => other,
            });
        }
        let used = if tail.is_null() {
            sql.len()
        } else {
            tail as usize - start as usize
        };
        Ok((NonNull::new(statement).map(Statement), &sql[used..]))
    }

    /// Bind the cells that come next in the request. SQLite copies them.
    fn bind(&self, input: &mut Reader<'_>, statement: &Statement) -> Result<()> {
        let given = input.u32()?;
        let raw = statement.0.as_ptr();
        // SAFETY: the statement is this connection's and still there.
        let expected = unsafe { ffi::sqlite3_bind_parameter_count(raw) } as u32;
        if given != expected {
            return Err(Failure::Refused(Refusal::Parameters {
                expected: expected.into(),
                given: given.into(),
            }));
        }
        let copies = ffi::SQLITE_TRANSIENT();
        for at in 1..=given as c_int {
            let kind = input.u8()?;
            // SAFETY: as above, and each text or blob has as many bytes as
            // this says. A slice without bytes still has an address, which
            // SQLite needs to tell an empty blob from NULL.
            let status = unsafe {
                match kind {
                    0 => ffi::sqlite3_bind_null(raw, at),
                    1 => ffi::sqlite3_bind_int64(raw, at, input.i64()?),
                    2 => ffi::sqlite3_bind_double(raw, at, f64::from_bits(input.u64()?)),
                    3 | 4 => {
                        let len = input.u32()?;
                        let bytes = input.raw(len as usize)?;
                        let start = bytes.as_ptr();
                        if kind == 3 {
                            let utf8 = ffi::SQLITE_UTF8 as u8;
                            ffi::sqlite3_bind_text64(
                                raw,
                                at,
                                start.cast(),
                                len.into(),
                                copies,
                                utf8,
                            )
                        } else {
                            ffi::sqlite3_bind_blob64(raw, at, start.cast(), len.into(), copies)
                        }
                    }
                    other => return Err(format!("no SQLite value has the kind {other}").into()),
                }
            };
            self.check(status)?;
        }
        Ok(())
    }

    /// Go to the next row. False is the end.
    fn step(&self, statement: &Statement) -> Result<bool> {
        // SAFETY: the statement is this connection's and still there.
        match unsafe { ffi::sqlite3_step(statement.0.as_ptr()) } {
            ffi::SQLITE_ROW => Ok(true),
            ffi::SQLITE_DONE => Ok(false),
            _ if get(&self.rules.is_denied) => Err(Failure::Refused(Refusal::Forbidden)),
            ffi::SQLITE_TOOBIG if statement.width() > 0 => Err(self.row_too_large()),
            status => Err(self.failure(status)),
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        // Statements end before their connection. The last one to a file also
        // writes its log back here, which can take long.
        self.streams.clear();
        // SAFETY: nothing else has the connection.
        unsafe { ffi::sqlite3_close(self.db.as_ptr()) };
    }
}

/// A compiled statement. It does not outlive its connection, which clears its
/// streams first and lends the others to no one.
struct Statement(NonNull<ffi::sqlite3_stmt>);

impl Statement {
    fn width(&self) -> u32 {
        // SAFETY: the statement is still there, as in all that follow.
        unsafe { ffi::sqlite3_column_count(self.0.as_ptr()) as u32 }
    }

    fn reads_only(&self) -> bool {
        // SAFETY: as above.
        unsafe { ffi::sqlite3_stmt_readonly(self.0.as_ptr()) != 0 }
    }

    fn reset(&self) {
        // SAFETY: as above. The status repeats that of the last step.
        unsafe { ffi::sqlite3_reset(self.0.as_ptr()) };
    }

    fn name(&self, column: u32) -> Option<&[u8]> {
        // SAFETY: SQLite keeps the name until the statement is compiled again,
        // which no caller does while it has it.
        unsafe {
            let name = ffi::sqlite3_column_name(self.0.as_ptr(), column as c_int);
            (!name.is_null()).then(|| CStr::from_ptr(name).to_bytes())
        }
    }

    /// How many bytes a cell takes in an answer.
    fn size(&self, column: u32) -> usize {
        let (raw, column) = (self.0.as_ptr(), column as c_int);
        // SAFETY: the statement is at a row.
        unsafe {
            match ffi::sqlite3_column_type(raw, column) {
                ffi::SQLITE_NULL => 1,
                ffi::SQLITE_INTEGER | ffi::SQLITE_FLOAT => 9,
                _ => 5 + ffi::sqlite3_column_bytes(raw, column) as usize,
            }
        }
    }

    fn put(&self, out: &mut Vec<u8>, column: u32) {
        let (raw, column) = (self.0.as_ptr(), column as c_int);
        // SAFETY: the statement is at a row. The value is asked for before its
        // length, which it may change, and copied before another call.
        unsafe {
            match ffi::sqlite3_column_type(raw, column) {
                ffi::SQLITE_NULL => out.push(0),
                ffi::SQLITE_INTEGER => {
                    out.push(1);
                    out.extend(ffi::sqlite3_column_int64(raw, column).to_le_bytes());
                }
                ffi::SQLITE_FLOAT => {
                    out.push(2);
                    let value = ffi::sqlite3_column_double(raw, column);
                    out.extend(value.to_bits().to_le_bytes());
                }
                kind => {
                    let is_text = kind == ffi::SQLITE_TEXT;
                    out.push(if is_text { 3 } else { 4 });
                    let start = if is_text {
                        ffi::sqlite3_column_text(raw, column)
                    } else {
                        ffi::sqlite3_column_blob(raw, column).cast()
                    };
                    if start.is_null() {
                        put_bytes(out, &[]);
                    } else {
                        let len = ffi::sqlite3_column_bytes(raw, column) as usize;
                        put_bytes(out, std::slice::from_raw_parts(start, len));
                    }
                }
            }
        }
    }
}

impl Drop for Statement {
    fn drop(&mut self) {
        // SAFETY: nothing uses the statement after this.
        unsafe { ffi::sqlite3_finalize(self.0.as_ptr()) };
    }
}

fn put_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend((bytes.len() as u32).to_le_bytes());
    out.extend(bytes);
}

fn lost_rows() -> Failure {
    Failure::Sql {
        code: ffi::SQLITE_IOERR,
        message: "the rows that were still to read could not be kept in a temporary file".into(),
    }
}

/// Pieces of rows in a temporary file that has no name, each after its length.
struct Kept {
    file: BufReader<File>,
    at: u64,
    size: u64,
}

impl Kept {
    fn is_at_end(&self) -> bool {
        self.at == self.size
    }

    fn next(&mut self) -> io::Result<Vec<u8>> {
        let mut len = [0; 8];
        self.file.read_exact(&mut len)?;
        let mut piece = vec![0; u64::from_le_bytes(len) as usize];
        self.file.read_exact(&mut piece)?;
        self.at += 8 + piece.len() as u64;
        Ok(piece)
    }
}

// -- Files --

fn c_path(path: &Path, end: &str) -> Result<CString> {
    let mut bytes = path.as_os_str().as_encoded_bytes().to_vec();
    bytes.extend(end.as_bytes());
    CString::new(bytes).map_err(|_| Failure::cannot_open(&io::ErrorKind::InvalidInput.into()))
}

/// Each byte that could mean something in a URI is written as a number.
fn still_uri(path: &Path) -> CString {
    let mut uri = String::from("file:");
    for &byte in path.as_os_str().as_encoded_bytes() {
        if byte.is_ascii_alphanumeric() || byte == b'/' {
            uri.push(byte.into());
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    uri.push_str("?immutable=1");
    CString::new(uri).expect("a zero is written as a number")
}

fn beside(path: &Path, end: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(end);
    name.into()
}

/// How many bytes a file has, `None` when it is not there.
fn size_of(path: &Path) -> io::Result<Option<u64>> {
    match std::fs::metadata(path) {
        Ok(facts) => Ok(Some(facts.len())),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::InvalidFilename
            ) =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

/// Whether the log beside a database has no commits. A program commits to it
/// first, and the database itself changes later.
fn has_empty_log(path: &Path) -> bool {
    matches!(size_of(&beside(path, "-wal")), Ok(None | Some(0)))
}

/// Whether the host may look for the files that SQLite keeps beside a
/// database. SQLite takes a journal that it can't see for one that is not
/// there, and would read what an interrupted write left, without an error.
pub(super) fn can_see_logs(path: &Path) -> bool {
    ["-journal", "-wal"]
        .iter()
        .all(|end| size_of(&beside(path, end)).is_ok())
}

/// A database in write-ahead mode without commits in a log beside it, such as a
/// copy or an attachment. SQLite can't open it to read without making files
/// there. A program that holds it for itself alone looks the same, so the
/// connection looks for a change after each statement.
pub(super) fn is_still(file: &FileData, path: &Path) -> bool {
    // The header has 2 for the versions that write and read the file.
    let header = file.read(0, 20.min(file.size)).unwrap_or_default();
    header.get(18..20) == Some(&[2, 2])
        && match size_of(&beside(path, "-wal")) {
            Ok(None) => true,
            Ok(Some(0)) => matches!(size_of(&beside(path, "-shm")), Ok(None)),
            _ => false,
        }
}

// -- What a statement may do --

/// Metadata that an application may ask for.
const METADATA: [&str; 6] = [
    "table_info",
    "table_xinfo",
    "index_list",
    "index_info",
    "index_xinfo",
    "foreign_key_list",
];

/// Settings that it may read. SQLite's own FTS5 and R-tree read the last two.
const SETTINGS: [&str; 7] = [
    "foreign_keys",
    "synchronous",
    "fullfsync",
    "schema_version",
    "page_count",
    "data_version",
    "page_size",
];

/// Refuse what would leave the database's file, load code or begin a
/// transaction. `fts3_tokenizer` takes the address of code from SQL.
/// `user_version` is the application's own number.
unsafe extern "C" fn authorize(
    rules: *mut c_void,
    action: c_int,
    first: *const c_char,
    second: *const c_char,
    _: *const c_char,
    _: *const c_char,
) -> c_int {
    // SAFETY: the connection keeps the rules for as long as it is open, and
    // SQLite's texts end in a zero.
    let (rules, first, second) = unsafe {
        let text = |text: *const c_char| {
            (!text.is_null()).then(|| CStr::from_ptr(text).to_string_lossy().to_ascii_lowercase())
        };
        (&*rules.cast::<Rules>(), text(first), text(second))
    };
    let is_host = get(&rules.is_host);
    let is_allowed = match action {
        // VACUUM attaches a temporary file as it runs, which has no name.
        // VACUUM INTO names its file.
        ffi::SQLITE_ATTACH => {
            let is_vacuum = !get(&rules.is_compiling) && first.as_deref() == Some("");
            set(&rules.is_vacuum, is_vacuum);
            is_vacuum
        }
        ffi::SQLITE_TRANSACTION => get(&rules.is_vacuum) || is_host,
        ffi::SQLITE_DETACH | ffi::SQLITE_SAVEPOINT => false,
        ffi::SQLITE_FUNCTION => {
            !matches!(second.as_deref(), Some("load_extension" | "fts3_tokenizer"))
        }
        ffi::SQLITE_PRAGMA => {
            let name = first.as_deref().unwrap_or_default();
            is_host
                || name == "user_version"
                || METADATA.contains(&name)
                || second.is_none() && SETTINGS.contains(&name)
        }
        _ => true,
    };
    if is_allowed {
        ffi::SQLITE_OK
    } else {
        set(&rules.is_denied, true);
        ffi::SQLITE_DENY
    }
}
