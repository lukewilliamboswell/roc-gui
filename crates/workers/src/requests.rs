//! The worker service: the page's requests for tasks, streams and kept inputs.
//!
//! A request becomes one [`Attempt`], which is one job of the pool. The memory
//! and the handles that Roc's code has in it belong to an [`Instance`]. A task
//! without a preparation has one of its own. The instance of a preparation can
//! wait for the next question to the same prepared state.

use crate::files::{self, FILES, Held, Part};
use crate::grants::Grants;
use crate::handles::{Ledger, OwnerLedger, exclusive, heap, new_owner, register};
use crate::heap::Heap;
use crate::job::{Ended, Failure, Spent, Work};
use crate::lock;
use crate::pool::{Pool, Terms};
use crate::service::{Answer, Outbox, Service};
use crate::updates::{Report, Updates};
use roc_gui_handles::slot::{Destroy, Owner, Sharing};
use roc_gui_handles::table::KindTable;
use roc_gui_handles::token::{Kind, Token};
use roc_gui_observe::{Job as JobRow, Recorder};
use roc_gui_wire::batch::Call;
use roc_gui_wire::reader::{Reader, put_str};
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, Weak};
use std::time::{Duration, Instant};

const TASK: u16 = 8;
const STREAM: u16 = 184;
const KEEP: u16 = 185;

/// The requests that [`Workers`] answers.
pub const KINDS: [u16; 3] = [TASK, STREAM, KEEP];

const RESULT: u16 = 10;
const FAULT: u16 = 11;
const TIMEOUT: u16 = 7;
const REFUSED: u16 = 12;
const KEPT: u16 = 193;
const NOT_KEPT: u16 = 194;
const UNSENT: u16 = 195;

/// Prepared states that wait for a question. A new one takes the place of the
/// one that waited longest.
const IDLE: usize = 8;

/// Slots that a job may open before the list of them is first tidied.
const TIDY_AT: usize = 256;

static KEPT_INPUTS: LazyLock<Arc<KindTable<KeptHandle>>> =
    LazyLock::new(|| register(exclusive(88, 65_536, 1)));

/// The entries of the program's code. Each runs on the stack of a job, which
/// may end inside of it and never return, so an implementation holds nothing
/// there that needs a drop.
pub trait Entries: Send + Sync {
    /// Run the task named in `payload`.
    fn work(&self, payload: &[u8], handles: &[Token]) -> Vec<u8>;

    /// Build a prepared state. The answer says whether that failed.
    fn prepare(&self, payload: &[u8], handles: &[Token]) -> (bool, *mut c_void);

    /// Run a task on a prepared state, which moves in and out again.
    ///
    /// # Safety
    /// `state` came from [`Entries::prepare`] or the last call of this, in the
    /// heap of the running job.
    unsafe fn ask(
        &self,
        state: *mut c_void,
        payload: &[u8],
        handles: &[Token],
    ) -> (*mut c_void, Vec<u8>);
}

/// A server at `at` on this machine that answers for `host` and `port`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StandIn {
    pub host: String,
    pub port: u16,
    pub at: u16,
}

/// Where a job's time and chance come from.
#[derive(Clone, Debug)]
pub enum Facts {
    System,
    /// A run that can be repeated: it starts at this time, and its random
    /// bytes follow from the seed.
    Fixed {
        now_ms: u64,
        seed: [u8; 16],
        /// Jobs may connect to others.
        tcp: bool,
        /// The ports of this machine whose servers stand in for others.
        servers: Vec<StandIn>,
        /// Jobs may start programs.
        programs: bool,
    },
}

/// The worker service, on the page's thread.
pub struct Workers {
    central: Arc<Central>,
}

/// What the page's thread and the jobs share.
pub(crate) struct Central {
    pub(crate) pool: Arc<Pool>,
    entries: Box<dyn Entries>,
    pub(crate) grants: Grants,
    pub(crate) facts: Facts,
    pub(crate) started: Instant,
    outbox: Arc<Outbox>,
    recorder: Recorder,
    /// The job of each request.
    jobs: Mutex<HashMap<u64, u32>>,
    /// Oldest first.
    idle: Mutex<Vec<Prepared>>,
}

impl Workers {
    pub fn new(
        pool: Arc<Pool>,
        entries: Box<dyn Entries>,
        grants: Grants,
        facts: Facts,
        outbox: Arc<Outbox>,
        recorder: Recorder,
    ) -> Self {
        // The kinds of handles exist before a token of them can come.
        LazyLock::force(&FILES);
        LazyLock::force(&KEPT_INPUTS);
        #[cfg(unix)]
        crate::tcp::register();
        #[cfg(unix)]
        crate::cmd::register();
        Self {
            central: Arc::new(Central {
                pool,
                entries,
                grants,
                facts,
                started: Instant::now(),
                outbox,
                recorder,
                jobs: Mutex::default(),
                idle: Mutex::default(),
            }),
        }
    }

    /// Stop every job but those that quitting waits for, wait for the end of
    /// all, and give up every prepared state.
    pub fn close(&self) {
        self.central.pool.close();
        lock(&self.central.idle).clear();
    }

    fn answer(&self, id: u64, tag: u16, body: Vec<u8>) {
        self.central.outbox.send(Answer::last(id, tag, body));
    }

    fn try_request(&self, id: u64, call: &Call) -> Result<(), String> {
        let mut reader = Reader::new(&call.body);
        match call.kind {
            KEEP => return self.keep(id, call, reader),
            STREAM => {
                let keep = reader.u8()?;
                if keep != 0 {
                    return Err(format!("unknown rule {keep} for the updates of a stream"));
                }
            }
            _ => {}
        }
        let question = Question::decode(reader, &call.handles)?;
        if let Preparation::Unsent(why) = question.preparation {
            self.answer(id, UNSENT, vec![why]);
            return Ok(());
        }
        if self.central.pool.is_full(question.input.len() as u64) {
            self.answer(id, REFUSED, Vec::new());
            return Ok(());
        }
        match self.start(id, call, &question)? {
            Ok(()) => {}
            Err(failure) => self.answer(id, FAULT, vec![class(failure)]),
        }
        Ok(())
    }

    /// Start the job of a request. The outer error is a malformed request, and
    /// the inner one a job that can't start.
    fn start(
        &self,
        id: u64,
        call: &Call,
        question: &Question<'_>,
    ) -> Result<Result<(), Failure>, String> {
        let central = &self.central;
        let mut tokens: &[u64] = &call.handles;
        let mut records: &[Record] = &question.records;
        let mut inputs = question.input;
        let prepared = match question.preparation {
            Preparation::None | Preparation::Unsent(_) => None,
            Preparation::With {
                name,
                input,
                handles,
            } => {
                let (init, rest) = inputs
                    .split_at_checked(input)
                    .ok_or("a preparation's input exceeds the request")?;
                if handles > records.len() {
                    return Err("a preparation has more handles than its request".into());
                }
                let own = (&tokens[..handles], &records[..handles]);
                inputs = rest;
                tokens = &tokens[handles..];
                records = &records[handles..];
                let files = match prepared_files(own.0, own.1) {
                    Ok(files) => files,
                    Err(failure) => return Ok(Err(failure)),
                };
                Some(Input {
                    prep: name.to_owned(),
                    bytes: init.to_vec(),
                    files,
                    kept: None,
                })
            }
            Preparation::Kept { name } => {
                let (&own, others) = tokens.split_first().ok_or("a kept input has no handle")?;
                tokens = others;
                let kept = KEPT_INPUTS.with(Token(own), &of_page, |kept| kept.0.clone());
                let Ok(kept) = kept else {
                    return Ok(Err(Failure::HandleUnavailable));
                };
                Some(Input {
                    prep: name.to_owned(),
                    bytes: Vec::new(),
                    files: Vec::new(),
                    kept: Some(kept),
                })
            }
        };
        let idle = prepared.as_ref().and_then(|input| central.take_idle(input));
        let is_ready = idle.is_some();
        let instance = idle.unwrap_or_else(|| Arc::new(Instance::new()));
        let mut prepare = None;
        if let (Some(input), false) = (&prepared, is_ready) {
            let (bytes, files) = match &input.kept {
                Some(kept) => (&kept.bytes, &kept.files),
                None => (&input.bytes, &input.files),
            };
            let mut payload = Vec::new();
            put_str(&mut payload, &input.prep);
            payload.extend_from_slice(bytes);
            let mut handles = Vec::with_capacity(files.len());
            for file in files {
                match instance.mint(&FILES, Held::File(file.clone())) {
                    Some(token) => handles.push(token),
                    None => return Ok(Err(Failure::TooManyHandles)),
                }
            }
            prepare = Some((payload, handles));
        }
        let handles = match instance.receive(tokens, records) {
            Ok(handles) => handles,
            Err(failure) => {
                // The prepared state itself is as good as before.
                if let (Some(input), true) = (prepared, is_ready) {
                    central.put_idle(Prepared { input, instance });
                }
                return Ok(Err(failure));
            }
        };
        let mut payload = Vec::new();
        put_str(&mut payload, question.task);
        payload.extend_from_slice(inputs);
        let limit = usize::try_from(question.memory_mib).unwrap_or(usize::MAX);
        // SAFETY: the job has not started, and an idle instance has none.
        unsafe {
            let limit = limit.saturating_mul(1 << 20);
            instance.heap.begin((limit > 0).then_some(limit));
        }
        let every = Duration::from_millis(call.progress_ms.into());
        let attempt = Arc::new(Attempt {
            id,
            kind: call.kind,
            asked_ns: central.recorder.now(),
            started_ns: AtomicU64::new(NOT_STARTED),
            task: question.task.to_owned(),
            payload,
            handles,
            prepare,
            prepared: Mutex::new(prepared),
            instance,
            is_preparing: AtomicBool::new(false),
            asked: Mutex::default(),
            aside: Mutex::default(),
            read: Mutex::default(),
            built: AtomicU64::new(0),
            random: AtomicU64::new(0),
            output: Mutex::default(),
            updates: (call.kind == STREAM)
                .then(|| Updates::new(id, central.outbox.clone(), &central.pool)),
            report: (call.kind == TASK && !every.is_zero())
                .then(|| Report::new(id, every, central.outbox.clone(), &central.pool)),
            central: central.clone(),
        });
        let terms = Terms {
            task: question.task.to_owned(),
            input_bytes: question.input.len() as u64,
            timeout: (question.timeout_ms > 0)
                .then(|| Duration::from_millis(question.timeout_ms.into())),
            finish_on_cancel: question.finish_on_cancel,
            finish_on_quit: question.finish_on_quit,
        };
        // The lock keeps the job from ending before it is listed. The pool
        // calls nothing here while it is asked, as it is not full.
        let mut jobs = lock(&central.jobs);
        jobs.insert(id, central.pool.ask(terms, attempt));
        Ok(Ok(()))
    }

    fn keep(&self, id: u64, call: &Call, mut reader: Reader<'_>) -> Result<(), String> {
        let most = reader.u32()?;
        let length = reader.u32()? as usize;
        let bytes = reader.raw(length)?.to_vec();
        let records = records(&mut reader, &call.handles)?;
        if !reader.done() {
            return Err("a kept input has bytes after its end".into());
        }
        let files = match prepared_files(&call.handles, &records) {
            Ok(files) => files,
            Err(failure) => {
                self.answer(id, FAULT, vec![class(failure)]);
                return Ok(());
            }
        };
        let kept = Arc::new(KeptInput {
            bytes,
            files,
            is_dropped: AtomicBool::new(false),
        });
        let handle = KeptHandle(kept, Arc::downgrade(&self.central));
        let mut answer = Answer::last(id, KEPT, Vec::new());
        // The page's thread alone keeps inputs, so none comes in between.
        if roc_gui_handles::table::KindOps::counts(&**KEPT_INPUTS).resources >= most {
            answer = Answer::last(id, NOT_KEPT, vec![0]);
        } else if answer.handles.mint(&KEPT_INPUTS, handle).is_err() {
            answer = Answer::last(id, NOT_KEPT, vec![1]);
        }
        self.central.outbox.send(answer);
        Ok(())
    }
}

impl Service for Workers {
    fn request(&self, id: u64, call: Call) -> Result<(), String> {
        self.try_request(id, &call)
    }

    fn cancel(&self, id: u64) {
        let job = lock(&self.central.jobs).get(&id).copied();
        if let Some(job) = job {
            self.central.pool.cancel(job);
        }
    }
}

fn of_page(owner: Owner) -> bool {
    owner == Owner::Page
}

/// The files that a preparation gets. It can have nothing else, because a state
/// may be prepared more than once.
fn prepared_files(tokens: &[u64], records: &[Record]) -> Result<Vec<Part>, Failure> {
    let part = |(&token, record): (&u64, &Record)| {
        let token = Token(token);
        let Record::Part { start, len } = *record else {
            return Err(Failure::ExclusiveInPreparation);
        };
        let part = FILES.with(token, &of_page, |held| held.file()?.part(start, len));
        part.ok().flatten().ok_or(Failure::HandleUnavailable)
    };
    tokens.iter().zip(records).map(part).collect()
}

/// What a request says about one of its handles.
#[derive(Clone, Copy, Debug)]
enum Record {
    Part { start: u64, len: u64 },
    Whole,
}

/// `count:u32 record*count`, for the last `count` of `tokens`.
fn records(reader: &mut Reader<'_>, tokens: &[u64]) -> Result<Vec<Record>, String> {
    let count = reader.u32()? as usize;
    let first = tokens
        .len()
        .checked_sub(count)
        .ok_or("a request has more records than handles")?;
    let record = |&token: &u64| {
        Ok(if Token(token).kind() == files::KIND {
            Record::Part {
                start: reader.u64()?,
                len: reader.u64()?,
            }
        } else {
            Record::Whole
        })
    };
    tokens[first..].iter().map(record).collect()
}

/// A request for a job, as it is on the wire.
struct Question<'a> {
    task: &'a str,
    input: &'a [u8],
    records: Vec<Record>,
    timeout_ms: u32,
    memory_mib: u32,
    finish_on_quit: bool,
    finish_on_cancel: bool,
    preparation: Preparation<'a>,
}

enum Preparation<'a> {
    None,
    /// The state is made of the first `input` bytes and `handles` handles.
    With {
        name: &'a str,
        input: usize,
        handles: usize,
    },
    /// The state is made of the kept input that the first handle names.
    Kept {
        name: &'a str,
    },
    /// The request could not be sent, for this reason.
    Unsent(u8),
}

impl<'a> Question<'a> {
    fn decode(mut reader: Reader<'a>, tokens: &[u64]) -> Result<Self, String> {
        let finishes = |byte| match byte {
            1 => Ok(false),
            2 => Ok(true),
            byte => Err(format!("unknown rule {byte} for the end of a job")),
        };
        let task = reader.string()?;
        let length = reader.u32()? as usize;
        let question = Self {
            task,
            input: reader.raw(length)?,
            records: records(&mut reader, tokens)?,
            timeout_ms: reader.u32()?,
            memory_mib: reader.u32()?,
            finish_on_quit: finishes(reader.u8()?)?,
            finish_on_cancel: finishes(reader.u8()?)?,
            preparation: match reader.u8()? {
                0 => Preparation::None,
                1 => Preparation::With {
                    name: reader.string()?,
                    input: reader.u32()? as usize,
                    handles: reader.u32()? as usize,
                },
                2 => Preparation::Kept {
                    name: reader.string()?,
                },
                3 => Preparation::Unsent(reader.u8()?),
                form => return Err(format!("unknown form {form} of a preparation")),
            },
        };
        let is_kept = matches!(question.preparation, Preparation::Kept { .. });
        if question.records.len() + usize::from(is_kept) != tokens.len() {
            return Err("a request has more handles than records".into());
        }
        if !reader.done() {
            return Err("a worker request has bytes after its end".into());
        }
        Ok(question)
    }
}

/// How the page's code numbers the reasons for having no result.
fn class(failure: Failure) -> u8 {
    match failure {
        Failure::Contract => 1,
        Failure::ResourceLimit => 2,
        Failure::OutOfMemory => 3,
        Failure::Crash => 4,
        Failure::ExpectFailed => 5,
        Failure::Unavailable => 6,
        Failure::Executor => 7,
        Failure::Internal => 8,
        Failure::HandleUnavailable => 24,
        Failure::ExclusiveInPreparation => 25,
        Failure::TooManyHandles => 26,
    }
}

/// An input that the page keeps for many questions.
struct KeptInput {
    bytes: Vec<u8>,
    files: Vec<Part>,
    is_dropped: AtomicBool,
}

struct KeptHandle(Arc<KeptInput>, Weak<Central>);

impl Destroy for KeptHandle {
    fn destroy(self: Box<Self>) {
        self.0.is_dropped.store(true, Ordering::Release);
        if let Some(central) = self.1.upgrade() {
            let mut idle = lock(&central.idle);
            let is_own = |state: &mut Prepared| state.input.is_dropped();
            let gone: Vec<_> = idle.extract_if(.., is_own).collect();
            drop(idle);
            drop(gone);
        }
    }
}

/// What a prepared state was made of. Equal inputs make equal states.
struct Input {
    prep: String,
    bytes: Vec<u8>,
    files: Vec<Part>,
    kept: Option<Arc<KeptInput>>,
}

impl Input {
    fn is_dropped(&self) -> bool {
        self.kept
            .as_ref()
            .is_some_and(|kept| kept.is_dropped.load(Ordering::Acquire))
    }
}

impl PartialEq for Input {
    fn eq(&self, other: &Self) -> bool {
        let same_kept = match (&self.kept, &other.kept) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        same_kept
            && self.prep == other.prep
            && self.bytes == other.bytes
            && self.files == other.files
    }
}

/// A state that no job uses.
struct Prepared {
    input: Input,
    instance: Arc<Instance>,
}

impl Central {
    fn take_idle(&self, input: &Input) -> Option<Arc<Instance>> {
        let mut idle = lock(&self.idle);
        let at = idle.iter().position(|state| state.input == *input)?;
        Some(idle.remove(at).instance)
    }

    fn put_idle(&self, state: Prepared) {
        let mut idle = lock(&self.idle);
        // Under the lock, so that a drop of the input finds the state or this
        // finds the drop.
        if state.input.is_dropped() {
            return;
        }
        let oldest = (idle.len() == IDLE).then(|| idle.remove(0));
        idle.push(state);
        drop(idle);
        drop(oldest);
    }
}

/// The memory and handles of a job, or of a prepared state between jobs.
pub(crate) struct Instance {
    heap: Heap,
    pub(crate) owner: Owner,
    ledger: Mutex<Ledger>,
    /// The prepared state, or null.
    state: AtomicPtr<c_void>,
    /// Preparing it failed, so only this question is told.
    failed: AtomicBool,
}

impl Instance {
    fn new() -> Self {
        let owner = new_owner();
        Self {
            heap: Heap::default(),
            owner,
            ledger: Mutex::new(Ledger::new(owner, heap().clone(), TIDY_AT)),
            state: AtomicPtr::new(null_mut()),
            failed: AtomicBool::new(false),
        }
    }

    /// Open a handle, or answer `None` when it has too many.
    pub(crate) fn mint<T: Destroy + 'static>(
        &self,
        table: &KindTable<T>,
        resource: T,
    ) -> Option<Token> {
        let token = table.mint(self.owner, resource).ok()?;
        lock(&self.ledger).minted(token.slot_ref());
        Some(token)
    }

    /// Take the page's handles. When one can't be taken, none is.
    fn receive(&self, tokens: &[u64], records: &[Record]) -> Result<Vec<Token>, Failure> {
        let mut wanted: HashMap<Kind, u32> = HashMap::new();
        for (at, (&token, record)) in tokens.iter().zip(records).enumerate() {
            let token = Token(token);
            let kind = heap().kind(token.kind());
            let kind = kind.ok_or(Failure::HandleUnavailable)?;
            kind.check_usable(token, &of_page)
                .map_err(|_| Failure::HandleUnavailable)?;
            if let Record::Part { start, len } = *record {
                let has = |held: &mut Held| {
                    held.file()
                        .is_some_and(|file| file.part(start, len).is_some())
                };
                if FILES.with(token, &of_page, has) != Ok(true) {
                    return Err(Failure::HandleUnavailable);
                }
            }
            let count = wanted.entry(token.kind()).or_default();
            *count += 1;
            let fits = match kind.spec().sharing {
                Sharing::Shared => kind.room_for(self.owner, *count),
                Sharing::Exclusive if tokens[..at].contains(&token.0) => {
                    return Err(Failure::HandleUnavailable);
                }
                Sharing::Exclusive => *count <= kind.spec().per_owner_cap,
            };
            if !fits {
                return Err(Failure::TooManyHandles);
            }
        }
        let mut own = Vec::with_capacity(tokens.len());
        for (&token, record) in tokens.iter().zip(records) {
            let kind = heap().kind(Token(token).kind()).expect("just checked");
            let token = kind
                .pass_to(Token(token), &of_page, self.owner)
                .map_err(|_| Failure::TooManyHandles)?;
            lock(&self.ledger).minted(token.slot_ref());
            if let Record::Part { start, len } = *record {
                let narrowed = FILES.with(token, &|_| true, |held| {
                    if let Some(part) = held.file().and_then(|file| file.part(start, len)) {
                        *held = Held::File(part);
                    }
                });
                narrowed.map_err(|_| Failure::HandleUnavailable)?;
            }
            own.push(token);
        }
        Ok(own)
    }

    /// Free what is left. No job uses it any more.
    fn close(&self) {
        // SAFETY: as said, and a closed instance never gets another job.
        unsafe { self.heap.sweep() };
        lock(&self.ledger).retire_all();
    }

    /// Close what the job has dropped, but not its files: Roc drops a file's
    /// box before the last call that reads it.
    pub(crate) fn publish(&self) {
        if heap().job_drops_pending() {
            for &slot in lock(&self.ledger).entries() {
                if slot.kind != files::KIND {
                    heap().publish(slot);
                }
            }
        }
    }
}

/// One job of the program.
/// Stands for no start.
const NOT_STARTED: u64 = u64::MAX;

pub(crate) struct Attempt {
    pub(crate) id: u64,
    kind: u16,
    /// When it was asked for, if that is recorded.
    asked_ns: Option<u64>,
    started_ns: AtomicU64,
    pub(crate) task: String,
    payload: Vec<u8>,
    handles: Vec<Token>,
    /// What to prepare first.
    prepare: Option<(Vec<u8>, Vec<Token>)>,
    prepared: Mutex<Option<Input>>,
    pub(crate) instance: Arc<Instance>,
    pub(crate) is_preparing: AtomicBool,
    /// The reading that the job has asked for and not waited for.
    pub(crate) asked: Mutex<Option<crate::calls::Asked>>,
    /// What another service keeps between two calls of the job.
    pub(crate) aside: Mutex<Option<Box<dyn std::any::Any + Send>>>,
    /// What the last reading gave.
    pub(crate) read: Mutex<Vec<u8>>,
    /// Bytes that it has written to files.
    pub(crate) built: AtomicU64,
    /// Draws of random bytes.
    pub(crate) random: AtomicU64,
    output: Mutex<Vec<u8>>,
    pub(crate) updates: Option<Arc<Updates>>,
    pub(crate) report: Option<Arc<Report>>,
    pub(crate) central: Arc<Central>,
}

impl Work for Attempt {
    fn heap(&self) -> &Heap {
        &self.instance.heap
    }

    fn run(&self) {
        let entries = &*self.central.entries;
        let instance = &*self.instance;
        if let Some(now) = self.central.recorder.now() {
            self.started_ns.store(now, Ordering::Relaxed);
        }
        if let Some((payload, handles)) = &self.prepare {
            self.is_preparing.store(true, Ordering::Relaxed);
            let (failed, state) = entries.prepare(payload, handles);
            instance.failed.store(failed, Ordering::Relaxed);
            instance.state.store(state, Ordering::Relaxed);
            self.is_preparing.store(false, Ordering::Relaxed);
        }
        let state = instance.state.swap(null_mut(), Ordering::Relaxed);
        let output = if state.is_null() {
            entries.work(&self.payload, &self.handles)
        } else {
            // SAFETY: the state is this instance's, and nobody else has it.
            let (state, output) = unsafe { entries.ask(state, &self.payload, &self.handles) };
            instance.state.store(state, Ordering::Relaxed);
            output
        };
        *lock(&self.output) = output;
    }

    fn end(&self, ended: Ended, spent: Spent) {
        self.record(ended, spent);
        // Before the last answer, the page hears of what came before it.
        if ended != Ended::Cancelled {
            if let Some(updates) = &self.updates {
                updates.finish();
            }
            if let Some(report) = &self.report {
                report.finish();
            }
        } else if let Some(updates) = &self.updates {
            updates.close();
        }
        let answer = match ended {
            Ended::Returned => Some(self.result().unwrap_or_else(|failure| self.fault(failure))),
            Ended::Failed(failure) => Some(self.fault(failure)),
            Ended::TimedOut => Some(Answer::last(self.id, TIMEOUT, Vec::new())),
            Ended::Refused => Some(Answer::last(self.id, REFUSED, Vec::new())),
            Ended::Cancelled => None,
        };
        let input = lock(&self.prepared).take();
        let is_sound = ended == Ended::Returned && !self.instance.failed.load(Ordering::Relaxed);
        match input {
            Some(input) if is_sound => {
                lock(&self.instance.ledger).publish();
                self.central.put_idle(Prepared {
                    input,
                    instance: self.instance.clone(),
                });
            }
            _ => self.instance.close(),
        }
        lock(&self.central.jobs).remove(&self.id);
        if let Some(answer) = answer {
            self.central.outbox.send(answer);
        }
    }
}

impl Attempt {
    fn record(&self, ended: Ended, spent: Spent) {
        let recorder = &self.central.recorder;
        let (Some(asked_ns), Some(ended_ns)) = (self.asked_ns, recorder.now()) else {
            return;
        };
        let started_ns = self.started_ns.load(Ordering::Relaxed);
        recorder.write(|| JobRow {
            id: recorder.id(),
            request: self.id,
            kind: self.kind.into(),
            asked_ns,
            started_ns: (started_ns != NOT_STARTED).then_some(started_ns),
            ended_ns,
            waits: spent.waits.into(),
            slices: spent.slices.into(),
            outcome: match ended {
                Ended::Returned => "returned",
                Ended::Failed(_) => "failed",
                Ended::Cancelled => "cancelled",
                Ended::TimedOut => "timed-out",
                Ended::Refused => "refused",
            },
        });
    }

    fn fault(&self, failure: Failure) -> Answer {
        Answer::last(self.id, FAULT, vec![class(failure)])
    }

    /// The answer to the page from what the job returned:
    /// `n:u32 (token:u64)*n output`.
    fn result(&self) -> Result<Answer, Failure> {
        let output = std::mem::take(&mut *lock(&self.output));
        let mut reader = Reader::new(&output);
        let broken = |_| Failure::Internal;
        let count = reader.u32().map_err(broken)?;
        let mut answer = Answer::last(self.id, RESULT, Vec::new());
        let mut snapshots = Vec::new();
        for _ in 0..count {
            let token = Token(reader.u64().map_err(broken)?);
            if token.kind() == files::KIND {
                let owned = |owner| owner == self.instance.owner;
                let file = FILES.with(token, &owned, |held| held.file().cloned());
                let file = file.map_err(|_| Failure::HandleUnavailable)?;
                let Some(file) = file else {
                    eprintln!(
                        "roc-gui: worker task {:?} answered with a file that it has not finished",
                        self.task
                    );
                    return Err(Failure::Contract);
                };
                snapshots.extend_from_slice(&file.data.size.to_le_bytes());
                put_str(&mut snapshots, &file.data.name);
                put_str(&mut snapshots, &file.data.mime);
            }
            answer
                .handles
                .pass(token, self.instance.owner)
                .map_err(|_| Failure::HandleUnavailable)?;
        }
        // Every handle counts, and a file has its snapshot too.
        answer.body.extend_from_slice(&count.to_le_bytes());
        answer.body.extend_from_slice(&snapshots);
        answer.body.extend_from_slice(reader.rest());
        Ok(answer)
    }
}
