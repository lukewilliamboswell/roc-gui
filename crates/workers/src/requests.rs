//! The worker service: the page's requests for tasks, streams and kept inputs.
//!
//! A request becomes one [`Attempt`], which is one job of the pool. The memory
//! and the handles that Roc's code has in it belong to an [`Instance`]. A task
//! without a preparation has one of its own. The instance of a preparation can
//! wait for the next question to the same prepared state.

use crate::files::{self, FILES, Held, Part};
use crate::grants::Grants;
use crate::handles::{Ledger, exclusive, heap, new_owner, register};
use crate::heap::Heap;
use crate::job::{self, Ended, Failure, Spent, Stopped, Work};
use crate::lock;
use crate::pool::{Pool, Terms};
pub use crate::question::KINDS;
use crate::question::{
    FAULT, KEEP, KEPT, NOT_KEPT, Preparation, Question, REFUSED, RESULT, Record, STREAM, TASK,
    TIMEOUT, UNSENT, class, records,
};
use crate::service::{Answer, Outbox, Service};
use crate::updates::{Report, Updates};
use roc_gui_handles::slot::{Destroy, Owner, Sharing};
use roc_gui_handles::table::{KindTable, Refused};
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

/// Prepared states that wait for a question. A new one takes the place of the
/// one that waited longest.
const IDLE: usize = 8;

/// Slots that a job may open before the list of them is first tidied.
const TIDY_AT: usize = 256;

/// How long a job at a limit waits for the end of what was dropped, such as a
/// program that still has to die.
const PATIENCE: Duration = Duration::from_secs(5);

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
    /// Connections and commands ask here, and others are asked by the services.
    #[cfg_attr(not(unix), expect(dead_code, reason = "this system has neither"))]
    pub(crate) grants: Grants,
    pub(crate) facts: Facts,
    pub(crate) started: Instant,
    outbox: Arc<Outbox>,
    recorder: Recorder,
    /// The requests whose jobs have not ended. A cancelled one can be here, and
    /// its id never comes again.
    jobs: Mutex<HashMap<u64, Open>>,
    /// Oldest first.
    idle: Mutex<Vec<Prepared>>,
}

struct Open {
    /// The number that the pool gave the job.
    job: u32,
    updates: Option<Arc<Updates>>,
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

    /// The threads of the jobs, for whatever must stop them from elsewhere.
    pub fn pool(&self) -> &Arc<Pool> {
        &self.central.pool
    }

    /// How many jobs quitting still waits for (`on_quit: Finish`). The answer of
    /// each is in the outbox before it is no longer counted here.
    pub fn must_finish(&self) -> usize {
        self.central.pool.must_finish()
    }

    /// Stop every job but those that quitting waits for. The page can go on to
    /// take answers and to ask.
    pub fn stop_others(&self) {
        self.central.pool.stop_others();
    }

    /// Stop the jobs that quitting waits for too.
    pub fn stop_all(&self) {
        self.central.pool.stop_all();
    }

    /// The page reads and asks nothing any more. Stop every job but those that
    /// quitting waits for, wait for the end of all, and give up every prepared
    /// state.
    pub fn close(&self) {
        self.stop_others();
        let updates: Vec<_> = {
            let mut jobs = lock(&self.central.jobs);
            jobs.values_mut()
                .filter_map(|open| open.updates.take())
                .collect()
        };
        for updates in updates {
            updates.close();
        }
        self.central.pool.close();
        lock(&self.central.idle).clear();
    }

    /// Whether a job has not ended, be it one whose request was cancelled.
    pub fn busy(&self) -> bool {
        self.central.pool.jobs() > 0
    }

    /// Whether a job was stopped and has not ended.
    pub fn stopping(&self) -> bool {
        self.central.pool.stopping() > 0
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
                    Ok(token) => handles.push(token),
                    Err(_) => return Ok(Err(Failure::TooManyHandles)),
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
            input_bytes: question.input.len() as u64,
            timeout: (question.timeout_ms > 0)
                .then(|| Duration::from_millis(question.timeout_ms.into())),
            finish_on_cancel: question.finish_on_cancel,
            finish_on_quit: question.finish_on_quit,
        };
        // The lock keeps the job from ending before it is listed. The pool
        // calls nothing here while it is asked, as it is not full.
        let mut jobs = lock(&central.jobs);
        let updates = attempt.updates.clone();
        let job = central.pool.ask(terms, attempt);
        jobs.insert(id, Open { job, updates });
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
        let job = lock(&self.central.jobs).get(&id).map(|open| open.job);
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

    fn mint<T: Destroy + 'static>(
        &self,
        table: &KindTable<T>,
        resource: T,
    ) -> Result<Token, Refused<T>> {
        let token = table.mint(self.owner, resource)?;
        lock(&self.ledger).minted(token.slot_ref());
        Ok(token)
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
}

/// Stands for no start.
const NOT_STARTED: u64 = u64::MAX;

/// One job of the program.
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
    /// Give up the handles that the running job has dropped. Roc drops one as
    /// soon as the call that names it last begins, so that call has looked its
    /// tokens up by now.
    pub(crate) fn publish(&self) {
        // An ask names a builder that only the wait after it looks up.
        if lock(&self.asked).is_none() && job::take_drops() {
            lock(&self.instance.ledger).publish();
        }
    }

    /// Open a handle for the running job. The error is the limit that the job or
    /// the application has reached. The call must have looked up all that it
    /// names.
    pub(crate) fn mint<T: Destroy + 'static>(
        &self,
        table: &KindTable<T>,
        mut resource: T,
    ) -> Result<Result<Token, u32>, Stopped> {
        self.publish();
        let until = Instant::now() + PATIENCE;
        loop {
            match self.instance.mint(table, resource) {
                Ok(token) => return Ok(Ok(token)),
                Err(Refused::AtCap {
                    pending,
                    limit,
                    resource: back,
                }) => {
                    if !pending || Instant::now() >= until {
                        return Ok(Err(limit));
                    }
                    resource = back;
                }
            }
            job::sleep(Duration::from_millis(1))?;
        }
    }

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
            service: roc_gui_wire::batch::service(self.kind),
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
                    roc_gui_observe::notice(&format!(
                        "worker task {:?} answered with a file that it has not finished",
                        self.task
                    ));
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
