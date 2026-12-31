//! Databases for jobs.
//!
//! A database is a handle that one job has at a time. Each of its requests runs
//! on a thread that may block, while the job's own thread runs other jobs. A
//! job that is stopped also stops the statement that it waits for.

mod connection;

use crate::access::Access;
use crate::lock;
use crate::place::Place;
use crate::storage::NAMELESS;
use connection::{CLOSED, Connection, Failure, Which, can_see_logs, is_still, now_ms};
use roc_gui_wire::reader::Reader;
use roc_gui_workers::blocking;
use roc_gui_workers::calls::{Call, NOT_IN_A_TASK};
use roc_gui_workers::files::{FileData, Part};
use roc_gui_workers::handles::slot::{Destroy, Owner};
use roc_gui_workers::handles::table::KindTable;
use roc_gui_workers::handles::token::{Kind, Token};
use roc_gui_workers::handles::{exclusive, register};
use roc_gui_workers::job::Stopped;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

const DATABASE: Kind = Kind(84);
const ROWS: Kind = Kind(87);

const MOST: u32 = 16;
const MOST_IN_A_JOB: u32 = 4;
const MOST_STREAMS: u32 = 256;
const MOST_STREAMS_IN_A_JOB: u32 = 16;

const NOT_GRANTED: u8 = 253;
const INVALID_FILE: u8 = 217;
const TOO_MANY: u8 = 218;
const NO_PLACE_YET: u8 = 224;
const JOURNAL_OUT_OF_REACH: u8 = 225;

/// How long a job waits for a place among the application's databases.
const PATIENCE_MS: u64 = 10_000;

static DATABASES: LazyLock<Arc<KindTable<Handle>>> =
    LazyLock::new(|| register(exclusive(84, MOST, MOST_IN_A_JOB)));

static STREAMS: LazyLock<Arc<KindTable<Rows>>> =
    LazyLock::new(|| register(exclusive(87, MOST_STREAMS, MOST_STREAMS_IN_A_JOB)));

/// Make the kinds of handles known before a token of them can come.
pub(crate) fn register_kinds() {
    LazyLock::force(&DATABASES);
    LazyLock::force(&STREAMS);
}

/// An answer, or a sentence about a request that the platform should not have
/// made.
type Answer = Result<Vec<u8>, String>;

struct Database {
    connection: Mutex<Option<Connection>>,
    /// Ends the statement that runs, and every later one.
    stop: Arc<AtomicBool>,
    /// The person's file that this reads.
    picked: Option<Arc<FileData>>,
    access: Arc<Access>,
}

impl Database {
    fn is_withdrawn(&self) -> bool {
        let picked = self.picked.as_ref();
        !self.access.sqlite() || picked.is_some_and(|file| file.is_withdrawn())
    }

    fn with<R>(&self, work: impl FnOnce(&mut Connection) -> R) -> Option<R> {
        let mut connection = lock(&self.connection);
        if self.is_withdrawn() {
            *connection = None;
        }
        connection.as_mut().map(work)
    }
}

struct Handle(Arc<Database>);

impl Destroy for Handle {
    fn destroy(self: Box<Self>) {
        self.0.stop.store(true, Ordering::Relaxed);
        // The last connection to a file writes its log back, which can block.
        blocking::submit(move || drop(lock(&self.0.connection).take()));
    }
}

/// Rows that a job reads a piece at a time.
struct Rows {
    database: Arc<Database>,
    id: u64,
}

impl Destroy for Rows {
    fn destroy(self: Box<Self>) {
        blocking::submit(move || {
            if let Some(connection) = &mut *lock(&self.database.connection) {
                connection.end_stream(self.id);
            }
        });
    }
}

/// Where the databases are.
pub struct Databases {
    access: Arc<Access>,
    /// `None` while the application has no identifier.
    place: Option<Arc<Place>>,
    /// The folder of those that go with this run.
    run: Mutex<Option<tempfile::TempDir>>,
}

/// Whether this can be the name of a database.
fn is_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_'))
}

/// What a job asks to open.
enum Asked {
    Memory,
    Own { name: String, lasts: bool },
    Picked(Arc<FileData>),
}

impl Databases {
    pub fn new(access: Arc<Access>, place: Option<Arc<Place>>) -> Arc<Self> {
        Arc::new(Self {
            access,
            place,
            run: Mutex::default(),
        })
    }

    /// The path of one of the application's own databases. SQLite follows no
    /// link in it.
    fn path(&self, name: &str, lasts: bool) -> io::Result<PathBuf> {
        let folder = if lasts {
            let place = self.place.as_ref().ok_or(io::ErrorKind::Unsupported)?;
            place.folder("databases")?;
            place.path("databases").canonicalize()?
        } else {
            let mut run = lock(&self.run);
            if run.is_none() {
                *run = Some(tempfile::Builder::new().prefix("roc-gui-db-").tempdir()?);
            }
            let folder = run.as_ref().expect("just made").path();
            folder.canonicalize()?
        };
        let name = crate::place::file_name(&format!("{name}.db")).expect("a short name");
        Ok(folder.join(name))
    }

    /// Open a database. The error is an answer.
    fn connect(&self, asked: Asked) -> Result<Database, Answer> {
        let stop = Arc::new(AtomicBool::new(false));
        let failed = |failure: Failure| failure.answer(true);
        let (which, picked) = match asked {
            Asked::Memory => (Which::Memory, None),
            Asked::Own { name, lasts } => {
                let path = self.path(&name, lasts);
                let path = path.map_err(|error| failed(Failure::cannot_open(&error)))?;
                (Which::Own { path, lasts }, None)
            }
            Asked::Picked(file) => {
                let path = file.path().ok_or_else(|| Ok(vec![INVALID_FILE]))?;
                if !can_see_logs(&path) {
                    return Err(Ok(vec![JOURNAL_OUT_OF_REACH]));
                }
                let which = Which::Picked {
                    is_still: is_still(&file, &path),
                    file: file.clone(),
                    path,
                };
                (which, Some(file))
            }
        };
        let opened = match &which {
            Which::Picked { path, is_still, .. } => Some((path.clone(), *is_still)),
            _ => None,
        };
        let connection = Connection::open(which, stop.clone()).map_err(failed)?;
        if let (Some(file), Some((path, was_still))) = (&picked, opened) {
            // SQLite opened what has the name, so it must still be the file.
            if file.path().as_ref() != Some(&path) {
                return Err(Ok(vec![INVALID_FILE]));
            }
            // A program can have opened it since, and made its log.
            if was_still && !is_still(file, &path) {
                return Err(failed(Failure::FileChanged));
            }
        }
        Ok(Database {
            connection: Mutex::new(Some(connection)),
            stop,
            picked,
            access: self.access.clone(),
        })
    }

    /// Open what the request names. `None` is a request that should not have
    /// been made, and ends the job.
    pub fn open(
        self: &Arc<Self>,
        call: &Call<'_>,
        request: &[u8],
    ) -> Result<Option<Vec<u8>>, Stopped> {
        if call.is_preparing() {
            return Ok(Some(vec![NOT_IN_A_TASK]));
        }
        if !self.access.sqlite() {
            return Ok(Some(vec![NOT_GRANTED]));
        }
        let mut input = Reader::new(request);
        let part = |token, start, len| call.part(token, start, len);
        let Ok((since, asked)) = decode(&mut input, part) else {
            return Ok(None);
        };
        let asked = match asked {
            Some(asked) => asked,
            None => return Ok(Some(vec![INVALID_FILE])),
        };
        if self.place.is_none() && matches!(asked, Asked::Own { lasts: true, .. }) {
            roc_gui_observe::notice(NAMELESS);
            return Ok(None);
        }
        if !DATABASES.has_room(Owner::Page, 1) {
            return Ok(Some(no_place(since, now_ms())));
        }
        let databases = self.clone();
        let opened = blocking::run(move || databases.connect(asked))?;
        Ok(match opened {
            Err(answer) => answer.ok(),
            Ok(database) => match call.open_handle(&DATABASES, Handle(Arc::new(database))) {
                Some(token) => {
                    let mut answer = vec![0];
                    answer.extend(token.0.to_le_bytes());
                    Some(answer)
                }
                // The application has room, so the job has too many.
                None if DATABASES.has_room(Owner::Page, 1) => Some(too_many(MOST_IN_A_JOB)),
                None => Some(no_place(since, now_ms())),
            },
        })
    }
}

fn too_many(limit: u32) -> Vec<u8> {
    let mut answer = vec![TOO_MANY];
    answer.extend(u64::from(limit).to_le_bytes());
    answer
}

/// Every place of the application is taken. Databases that were dropped close
/// soon, so the job asks again for a while. The answer says since when.
fn no_place(since: u64, now: u64) -> Vec<u8> {
    let since = if since == 0 { now } else { since };
    if now.saturating_sub(since) >= PATIENCE_MS {
        return too_many(MOST);
    }
    let mut answer = vec![NO_PLACE_YET];
    answer.extend(since.to_le_bytes());
    answer
}

/// `None` is a file that can't be a database.
fn decode(
    input: &mut Reader<'_>,
    part: impl Fn(u64, u64, u64) -> Option<Part>,
) -> Result<(u64, Option<Asked>), String> {
    let since = input.u64()?;
    let form = input.u8()?;
    let asked = match form {
        0 => Some(Asked::Memory),
        1 | 3 => {
            let name = input.str()?;
            if !is_name(&name) {
                return Err("a request names a database that has no such name".into());
            }
            Some(Asked::Own {
                name,
                lasts: form == 1,
            })
        }
        2 => {
            let (token, start, len) = (input.u64()?, input.u64()?, input.u64()?);
            let part = part(token, start, len);
            let whole = part.filter(|part| part.start == 0 && part.len == part.data.size);
            whole.map(|part| Asked::Picked(part.data))
        }
        other => return Err(format!("no database opens by the number {other}")),
    };
    if !input.done() {
        return Err("a request for a database has bytes after its end".into());
    }
    Ok((since, asked))
}

/// Run a request on an open database or on a stream of rows. `None` is a
/// request that the platform should not have made, or a piece of rows that the
/// job read before.
pub fn run(call: &Call<'_>, token: u64, request: Vec<u8>) -> Result<Option<Vec<u8>>, Stopped> {
    if call.is_preparing() {
        return Ok(Some(vec![NOT_IN_A_TASK]));
    }
    let token = Token(token);
    if token.kind() == ROWS {
        let rows = STREAMS.with(token, &call.owned(), |rows| {
            (rows.database.clone(), rows.id)
        });
        let Ok((database, id)) = rows else {
            return Ok(Some(vec![CLOSED]));
        };
        let Ok(number) = Reader::new(&request).u64() else {
            return Ok(None);
        };
        return on(&database, move |connection| connection.piece(id, number));
    }
    if token.kind() != DATABASE {
        return Ok(None);
    }
    let database = DATABASES.with(token, &call.owned(), |handle| handle.0.clone());
    let Ok(database) = database else {
        return Ok(Some(vec![CLOSED]));
    };
    match request.first() {
        Some(5) => {
            call.close_handle(token);
            return Ok(Some(vec![0]));
        }
        Some(8) => {}
        _ => {
            return on(&database, move |connection| connection.run(&request).ok());
        }
    }
    let answer = on(&database, move |connection| connection.run(&request).ok())?;
    // The number of the stream goes behind a handle of the job.
    let Some(mut answer) = answer else {
        return Ok(None);
    };
    if answer[0] == 0 {
        let id = u64::from_le_bytes(answer[1..9].try_into().expect("eight bytes"));
        if id != 0 {
            let rows = Rows {
                database: database.clone(),
                id,
            };
            let Some(token) = call.open_handle(&STREAMS, rows) else {
                let end = move |connection: &mut Connection| {
                    connection.end_stream(id);
                    Some(too_many(MOST_STREAMS_IN_A_JOB))
                };
                return on(&database, end);
            };
            answer[1..9].copy_from_slice(&token.0.to_le_bytes());
        }
    }
    Ok(Some(answer))
}

/// Do something with a connection on a thread that may block.
fn on(
    database: &Arc<Database>,
    work: impl FnOnce(&mut Connection) -> Option<Vec<u8>> + Send + 'static,
) -> Result<Option<Vec<u8>>, Stopped> {
    let shared = database.clone();
    let answer = blocking::run(move || shared.with(work).unwrap_or(Some(vec![CLOSED])));
    if answer.is_err() {
        // Nobody waits for the statement any more, and the database closes with
        // its job.
        database.stop.store(true, Ordering::Relaxed);
    }
    answer
}

#[cfg(test)]
mod tests;
