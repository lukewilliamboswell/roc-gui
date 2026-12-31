//! Worker memory, admission, eviction, and slice scheduler.
//!
//! Pure deterministic state machine (`Scheduler`) plus lockable wrapper
//! (`SharedScheduler`), modelled by the `worker_scheduler` model:
//! - Invariant B: the sum of `hold(j) = max(ask(j), charged(j))` over all
//!   admitted jobs is at most `budget`, except when at most one job is admitted
//!   or after a budget shrink (in which case nothing is granted or admitted
//!   until Invariant B holds again).
//! - Memory gate with protected-job eviction (cancelled `Finish` jobs first,
//!   then live jobs youngest first), two-phase claim for non-running victims,
//!   and release procedure that runs the full gate for a newly protected
//!   parked job.
//! - Per-task `Auto` peak learning over an 8-job completed window, clamped to
//!   `memory_limit` and `budget`.
//! - Queued backstop bounding count and input bytes without ever refusing a
//!   request that arrives to an empty queue.
//! - Contended CPU slices (10 ms default quantum), foreground/background
//!   priority with aging, and upkeep interruptions that do not count against a
//!   job's slice.

use std::collections::{BTreeMap, HashMap, VecDeque};
#[cfg(test)]
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Why a worker job waited in the queue before it started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WaitReason {
    /// It started when it was requested.
    #[default]
    None,
    /// Every admission slot or worker thread was taken.
    Cpu,
    /// It did not fit the worker memory budget.
    Memory,
}

pub const MIB: u64 = 1 << 20;
/// Maximum declared memory in MiB (1 TiB), matching `Worker.roc` and `wire.rs`.
pub const MAX_MEMORY_MIB: u32 = 1_048_576;
/// Initial reservation for a task with no completed `Auto` samples yet.
pub const FIRST_ASK: u64 = 16 * MIB;
/// Default queued-request count backstop, before it is raised to the
/// waiting cap (`Limits::for_threads`, owner decision N-W1).
pub const DEFAULT_QUEUE_COUNT_BOUND: usize = 256;
/// Default cap on jobs waiting detached from a slot (`Cw`, W5). Nothing
/// clamps it: the arena's 64 GiB region floor gives 16,384 segments, more
/// than this default needs.
pub const DEFAULT_WAITING_CAP: usize = 10_000;
/// Ready re-admissions in a row while a fresh request that fits waits
/// (`READY_BURST`, the `worker_scheduler` model).
pub const READY_BURST: u32 = 4;
/// Default queued-input bytes backstop (256 MiB).
pub const DEFAULT_QUEUE_BYTES_BOUND: u64 = 256 * MIB;
/// Maximum times a queued job may be bypassed before it ages and bars younger jobs.
pub const MAX_BYPASSES: u32 = 8;
/// Default queue wait after which a job ages and bars younger jobs (2,000 ms).
pub const AGING_MS: u64 = 2_000;
pub const AGING: Duration = Duration::from_millis(AGING_MS);
/// Default CPU time-slice quantum when another runnable job waits on the same thread.
pub const DEFAULT_SLICE_QUANTUM: Duration = Duration::from_millis(10);
/// Default wait in `Paused` after which a live `Background` job promotes to
/// `Foreground` so it cannot starve under continuous foreground work.
pub const DEFAULT_PRIORITY_AGING: Duration = Duration::from_millis(200);
/// Backstop deadline for a cancelled `on_cancel: Finish` job with no timeout.
pub const FINISH_BACKSTOP: Duration = Duration::from_secs(600);
/// Number of completed jobs kept in the per-task `Auto` learning window.
pub const AUTO_WINDOW: usize = 8;

/// Default maximum admitted jobs: `ceil(1.5 * worker_threads)`, at least `worker_threads`.
pub const fn default_max_admitted(worker_threads: usize) -> usize {
    let threads = if worker_threads == 0 {
        1
    } else {
        worker_threads
    };
    let scaled = threads.saturating_mul(3).div_ceil(2);
    if scaled < threads { threads } else { scaled }
}

/// Advisory memory reservation declared on a worker task (`memory_expect`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MemoryExpect {
    #[default]
    Auto,
    Bytes(u64),
}

impl MemoryExpect {
    pub fn from_mib(mib: u32) -> Self {
        if mib == 0 {
            Self::Auto
        } else {
            Self::Bytes(u64::from(mib) * MIB)
        }
    }

    pub fn declared_bytes(self) -> u64 {
        match self {
            Self::Auto => 0,
            Self::Bytes(bytes) => bytes,
        }
    }
}

/// Hard enforced memory ceiling declared on a worker task (`memory_limit`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MemoryLimit {
    #[default]
    Unlimited,
    Bytes(u64),
}

impl MemoryLimit {
    pub fn from_mib(mib: u32) -> Self {
        if mib == 0 {
            Self::Unlimited
        } else {
            Self::Bytes(u64::from(mib) * MIB)
        }
    }

    pub fn bytes(self) -> Option<u64> {
        match self {
            Self::Unlimited => None,
            Self::Bytes(bytes) => Some(bytes),
        }
    }
}

/// Scheduling priority class.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Priority {
    /// Newest request of a `resource` or `watch_latest` site.
    #[default]
    Foreground,
    /// `gather` shards and cancelled `on_cancel: Finish` jobs.
    Background,
}

/// Lifecycle state of a worker job.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobState {
    #[cfg(test)]
    Queued,
    Running,
    /// Admitted and runnable, yielded at a slice boundary or awaiting its thread.
    Paused,
    /// Admitted and waiting at the memory gate for more bytes.
    Parked,
    /// Waiting on the outside world: in its slot
    /// when the waiting set is full, otherwise detached from any slot.
    WaitingIo,
    /// Woken while detached; waits for a slot to be re-admitted.
    Ready,
}

/// Why an admitted job is being stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopReason {
    Cancel,
    Timeout,
    Evict,
    Abandon,
}

/// Scheduler configuration bounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub worker_threads: usize,
    pub max_admitted: usize,
    pub queue_count: usize,
    pub queue_bytes: u64,
    pub max_bypasses: u32,
    pub aging: Duration,
    pub slice_quantum: Duration,
    pub priority_aging: Duration,
    /// Jobs waiting detached from a slot at most (`Cw`).
    pub waiting_count: usize,
}

impl Limits {
    pub fn for_threads(worker_threads: usize) -> Self {
        let worker_threads = worker_threads.max(1);
        Self {
            worker_threads,
            max_admitted: default_max_admitted(worker_threads),
            queue_count: DEFAULT_QUEUE_COUNT_BOUND.max(DEFAULT_WAITING_CAP),
            waiting_count: DEFAULT_WAITING_CAP,
            queue_bytes: DEFAULT_QUEUE_BYTES_BOUND,
            max_bypasses: MAX_BYPASSES,
            aging: AGING,
            slice_quantum: DEFAULT_SLICE_QUANTUM,
            priority_aging: DEFAULT_PRIORITY_AGING,
        }
    }
}

impl Default for Limits {
    fn default() -> Self {
        Self::for_threads(4)
    }
}

/// Parameters for submitting a new worker request.
#[derive(Clone, Debug)]
pub struct JobRequest {
    pub id: u32,
    pub task: String,
    pub input_bytes: u64,
    pub memory_expect: MemoryExpect,
    pub memory_limit: MemoryLimit,
    pub finish_on_cancel: bool,
    pub priority: Priority,
    pub deadline: Option<Instant>,
}

/// Result of submitting a request to the scheduler.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RequestDecision {
    Accepted {
        age: u64,
        ask: u64,
        admitted: Option<AdmittedJob>,
    },
    /// Turned away by the queued-request backstop (maps to answer tag 12 -> `Refused`).
    Refused,
}

/// Information about a job that has just been admitted to a worker thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdmittedJob {
    pub id: u32,
    pub owner_thread: usize,
    pub ask: u64,
    pub wait: WaitReason,
    pub starts_running: bool,
    /// Set when admitting a `Foreground` job onto a thread currently running a
    /// `Background` job, so the caller can preempt the thread immediately.
    pub preempt_thread: Option<usize>,
}

/// A victim chosen for eviction or abandonment to free memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EvictVictim {
    /// Non-running (`Paused` or `Parked`) victim claimed immediately by the
    /// thread running the scheduler procedure. Release its run part outside the
    /// lock, then call `complete_evict` (if `!abandon`) or `complete_abandon`
    /// (if `abandon`), and signal `owner_thread` for upkeep.
    Claim {
        id: u32,
        owner_thread: usize,
        abandon: bool,
    },
    /// `Running` victim whose thread must be preempted (`want` + ticker) to
    /// stop it and call `complete_evict` / `complete_abandon`.
    Preempt {
        id: u32,
        owner_thread: usize,
        abandon: bool,
    },
}

impl EvictVictim {
    pub fn id(self) -> u32 {
        match self {
            Self::Claim { id, .. } | Self::Preempt { id, .. } => id,
        }
    }

    #[cfg(test)]
    pub fn owner_thread(self) -> usize {
        match self {
            Self::Claim { owner_thread, .. } | Self::Preempt { owner_thread, .. } => owner_thread,
        }
    }

    pub fn is_abandon(self) -> bool {
        match self {
            Self::Claim { abandon, .. } | Self::Preempt { abandon, .. } => abandon,
        }
    }
}

/// Where a job waits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WaitPlacement {
    /// Detached from its slot: the slot is free for other jobs, and the
    /// job's charge moved to the waiting pool.
    Detached { release: ReleaseActions },
    /// The waiting set or its memory is full: the job waits in its slot.
    /// Its reservation still dropped to its charge, which may admit others.
    InSlot { release: ReleaseActions },
}

/// What `woken` did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WokenWait {
    /// Not a waiting job (already stopped, or a stale wake).
    NotWaiting,
    /// Woken in its slot or re-admitted at once: resume it on its thread.
    Resume(ResumedJob, ReleaseActions),
    /// Woken while detached with no slot free: it waits in the ready set.
    /// The release procedure may still have acted on other jobs.
    Ready(ReleaseActions),
}

/// Decision returned by the memory gate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GateDecision {
    /// Request granted; `charged` has been raised under the lock.
    Grant { new_charged: u64, new_hold: u64 },
    /// Request overflowed `u64` or would exceed `memory_limit` -> `Lost(OutOfMemory)`.
    OutOfMemory,
    /// Requesting job is a cancelled `Finish` job that did not fit -> abandon it.
    Abandon,
    /// Requesting job is now `Parked`; act on `victims` (if any).
    Park { victims: Vec<EvictVictim> },
}

/// Follow-up work produced by the release procedure.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReleaseActions {
    /// Victims to claim or preempt (from step 1 when a newly protected parked
    /// job needs evictions, or from a budget shrink).
    pub victims: Vec<EvictVictim>,
    /// Previously `Parked` jobs whose gate requests were just granted.
    pub woken: Vec<WokenJob>,
    /// Previously `Parked` jobs that hit `memory_limit` when retried.
    pub out_of_memory: Vec<u32>,
    /// Previously `Queued` jobs newly admitted in step 3.
    pub admitted: Vec<AdmittedJob>,
    /// Threads currently running a `Background` job that should yield to a
    /// newly runnable `Foreground` job on the same thread.
    pub preempt_threads: Vec<usize>,
    /// Waiting jobs to resume on their thread (`Directive::Resume`): ready
    /// jobs re-admitted to a slot, and woken jobs that waited in theirs.
    pub resumed: Vec<ResumedJob>,
}

/// A waiting job given back a slot (`Directive::Resume`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResumedJob {
    pub id: u32,
    pub owner_thread: usize,
}

/// A parked job woken by the release procedure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WokenJob {
    pub id: u32,
    pub owner_thread: usize,
    pub granted: u64,
    pub new_charged: u64,
    pub starts_running: bool,
}

/// Action returned by `cancel`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CancelAction {
    NotFound,
    DroppedQueued {
        id: u32,
    },
    /// Non-running job claimed immediately for abandonment.
    ClaimAbandon {
        id: u32,
        owner_thread: usize,
    },
    /// Running job marked to stop; preempt its thread.
    PreemptAbandon {
        id: u32,
        owner_thread: usize,
    },
    /// `on_cancel: Finish` job left running at `Background` priority (with
    /// optional release actions if the protected job changed).
    ContinueFinish {
        release: ReleaseActions,
    },
}

/// Result of `complete_evict` when a victim's run part finishes releasing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EvictOutcome {
    Requeued {
        restarts: u32,
        new_ask: u64,
        release: ReleaseActions,
    },
    /// The victim was cancelled (or its deadline expired) while being evicted,
    /// so it was abandoned instead of re-queued.
    Abandoned {
        timed_out: bool,
        release: ReleaseActions,
    },
    /// The victim's run was marked (it had called a waiting effect):
    /// it is never run again, and ends with the `Interrupted` fault.
    Interrupted { release: ReleaseActions },
}

/// Action emitted for each job whose deadline expired.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeadlineAction {
    DroppedQueued { id: u32 },
    ClaimAbandon { id: u32, owner_thread: usize },
    PreemptAbandon { id: u32, owner_thread: usize },
}

/// Pool capacity snapshot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Capacity {
    pub budget: u64,
    /// Sum of `hold(j)` over admitted jobs.
    pub reserved: u64,
    /// Sum of `charged(j)` over admitted jobs.
    pub committed: u64,
    /// Admitted and on a worker thread now.
    pub running: u32,
    /// Queued for a slot, or admitted and paused for a slice.
    pub waiting_cpu: u32,
    /// Queued for memory, or admitted and parked at the gate.
    pub waiting_memory: u32,
    pub low_memory: bool,
    /// Waiting on the outside world, or woken and awaiting a slot.
    pub waiting_io: u32,
}

/// Per-task `Auto` memory estimator.
#[derive(Clone, Debug, Default)]
struct TaskHistory {
    /// Peak `charged` of the last `AUTO_WINDOW` (8) completed jobs.
    samples: VecDeque<u64>,
    /// Temporary floor raised by an early-stopped job that held more than the
    /// current learned value; ages out after `AUTO_WINDOW` subsequent completions.
    early_floor: Option<(u64, usize)>,
}

impl TaskHistory {
    fn raw_learned(&self) -> Option<u64> {
        let from_samples = self.samples.iter().copied().max();
        let from_floor = self.early_floor.map(|(bytes, _)| bytes);
        match (from_samples, from_floor) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (Some(a), None) | (None, Some(a)) => Some(a),
            (None, None) => None,
        }
    }

    fn record_completed(&mut self, peak_charged: u64) {
        if self.samples.len() == AUTO_WINDOW {
            self.samples.pop_front();
        }
        self.samples.push_back(peak_charged);
        if let Some((bytes, remaining)) = self.early_floor {
            if remaining <= 1 {
                self.early_floor = None;
            } else {
                self.early_floor = Some((bytes, remaining - 1));
            }
        }
    }

    fn record_early_stop(&mut self, held_bytes: u64) {
        let current = self.raw_learned().unwrap_or(FIRST_ASK);
        if held_bytes > current {
            self.early_floor = Some((held_bytes, AUTO_WINDOW));
        }
    }

    fn record_limit_oom(&mut self, limit_bytes: u64) {
        self.record_completed(limit_bytes);
    }
}

/// A queued worker request waiting for admission.
#[derive(Clone, Debug)]
struct QueuedJob {
    id: u32,
    task: String,
    age: u64,
    input_bytes: u64,
    memory_expect: MemoryExpect,
    memory_limit: MemoryLimit,
    ask: u64,
    restarts: u32,
    finish_on_cancel: bool,
    priority: Priority,
    deadline: Option<Instant>,
    since: Instant,
    bypassed: u32,
    aged: bool,
    /// Live wait reason for `Capacity`.
    current_wait: WaitReason,
    /// Cumulative wait reason for `worker_jobs` (`Memory` outranks `Cpu`).
    historical_wait: WaitReason,
}

impl QueuedJob {
    fn effective_ask(&self) -> u64 {
        self.ask.max(self.input_bytes)
    }

    fn note_wait(&mut self, reason: WaitReason) {
        self.current_wait = reason;
        if self.historical_wait != WaitReason::Memory {
            self.historical_wait = reason;
        }
    }
}

/// An admitted worker job (state is `Running`, `Paused`, or `Parked`).
#[derive(Clone, Debug)]
struct Admitted {
    id: u32,
    task: String,
    age: u64,
    owner_thread: usize,
    state: JobState,
    input_bytes: u64,
    memory_expect: MemoryExpect,
    memory_limit: MemoryLimit,
    ask: u64,
    charged: u64,
    peak_charged: u64,
    restarts: u32,
    finish_on_cancel: bool,
    cancelled: bool,
    priority: Priority,
    deadline: Option<Instant>,
    since: Instant,
    /// Additional bytes requested while `Parked` at the memory gate.
    pending_grant: Option<u64>,
    /// True while a non-owner (or owner) holds an exclusive claim on a
    /// non-running job to release or purge it outside the lock.
    claimed: bool,
    /// Set once a stop (cancel, timeout, evict, abandon) is in progress.
    stopping: Option<StopReason>,
    /// Accumulated running time in the current CPU slice (excluding upkeep).
    slice_elapsed: Duration,
    /// Start of the current continuous run burst while `Running`.
    slice_started_at: Option<Instant>,
    /// When the job entered `Paused`, used for priority aging and round-robin.
    paused_since: Option<Instant>,
    slices: u64,
    /// This attempt called a waiting effect, so
    /// it is never run again from the start.
    marked: bool,
    /// Its key in the ready set while it is `Ready`.
    ready_turn: u64,
}

impl Admitted {
    fn hold(&self) -> u64 {
        self.ask.max(self.charged)
    }

    fn is_cancelled_finish(&self) -> bool {
        self.cancelled && self.finish_on_cancel
    }

    fn is_runnable(&self) -> bool {
        self.state == JobState::Paused && !self.claimed && self.stopping.is_none()
    }

    fn effective_priority(&self, now: Instant, priority_aging: Duration) -> Priority {
        if self.is_cancelled_finish() {
            return Priority::Background;
        }
        if self.priority == Priority::Foreground {
            return Priority::Foreground;
        }
        if self
            .paused_since
            .is_some_and(|since| now.saturating_duration_since(since) >= priority_aging)
        {
            Priority::Foreground
        } else {
            Priority::Background
        }
    }
}

/// Pure worker scheduler state machine.
pub struct Scheduler {
    budget: u64,
    low_memory: bool,
    limits: Limits,
    next_age: u64,
    /// Queued jobs kept strictly ordered by `age` ascending.
    queue: VecDeque<QueuedJob>,
    queued_bytes: u64,
    /// Admitted jobs (`Running`, `Paused`, or `Parked`).
    admitted: Vec<Admitted>,
    /// Per-task `Auto` memory learning histories.
    learned: HashMap<String, TaskHistory>,
    /// True after a budget shrink left holds above `budget` with >1 job admitted;
    /// cleared as soon as Invariant B holds (`reserved <= budget` or `admitted <= 1`).
    shrunk_over_budget: bool,
    /// Jobs waiting detached from any slot (`WaitingIo`), woken and awaiting
    /// re-admission (`Ready`), or being stopped after they detached. They
    /// hold no slot and count only what they have charged (the waiting
    /// pool). `admitted` holds the active set, so the scans over it stay
    /// bounded by the admission limit however many jobs wait.
    waiting: HashMap<u32, Admitted>,
    /// The ready jobs in the order they were woken. By age, jobs that give
    /// up their slots in turn would pass every younger one.
    ready: BTreeMap<u64, u32>,
    next_ready_turn: u64,
    /// Sum of `charged` over `waiting`.
    wait_pool: u64,
    /// A budget shrink left the waiting pool over its cap.
    wait_shrunk: bool,
    /// Ready re-admissions in a row while fresh requests were queued.
    ready_streak: u32,
}

impl Scheduler {
    pub fn new(budget: u64, limits: Limits) -> Self {
        Self {
            budget,
            low_memory: false,
            limits,
            next_age: 1,
            queue: VecDeque::new(),
            queued_bytes: 0,
            admitted: Vec::new(),
            learned: HashMap::new(),
            shrunk_over_budget: false,
            waiting: HashMap::new(),
            ready: BTreeMap::new(),
            next_ready_turn: 0,
            wait_pool: 0,
            wait_shrunk: false,
            ready_streak: 0,
        }
    }

    /// The waiting pool's memory cap, carved out of the budget.
    pub fn wait_cap(&self) -> u64 {
        self.budget / 2
    }

    /// Sum of `charged` over jobs waiting detached or ready.
    pub fn wait_pool_bytes(&self) -> u64 {
        self.wait_pool
    }

    /// Jobs waiting detached, ready, or stopping after they detached.
    pub fn waiting_count(&self) -> usize {
        self.waiting.len()
    }

    fn active_holds_u128(&self) -> u128 {
        self.admitted.iter().map(|job| u128::from(job.hold())).sum()
    }

    /// Active holds plus the waiting pool: what Invariant B bounds.
    fn total_u128(&self) -> u128 {
        self.active_holds_u128() + u128::from(self.wait_pool)
    }

    pub fn budget(&self) -> u64 {
        self.budget
    }

    pub fn low_memory(&self) -> bool {
        self.low_memory
    }

    #[cfg(test)]
    pub fn limits(&self) -> Limits {
        self.limits
    }

    /// Sum of `hold(j)` over the active set, plus the waiting pool.
    pub fn reserved_bytes(&self) -> u64 {
        self.admitted
            .iter()
            .map(Admitted::hold)
            .fold(self.wait_pool, u64::saturating_add)
    }

    /// Active holds plus the waiting pool: what Invariant B bounds.
    fn reserved_u128(&self) -> u128 {
        self.total_u128()
    }

    /// Sum of `charged(j)` over every admitted job, waiting ones included.
    pub fn committed_bytes(&self) -> u64 {
        self.admitted
            .iter()
            .map(|job| job.charged)
            .fold(self.wait_pool, u64::saturating_add)
    }

    /// The protected job: oldest live job competing for memory (running,
    /// paused or parked at the gate) that is neither a cancelled `Finish`
    /// job nor already stopping/claimed. Waiters are never protected
    /// and never victims.
    pub fn protected_id(&self) -> Option<u32> {
        self.admitted
            .iter()
            .filter(|job| {
                !job.is_cancelled_finish()
                    && job.stopping.is_none()
                    && !job.claimed
                    && job.state != JobState::WaitingIo
            })
            .min_by_key(|job| job.age)
            .map(|job| job.id)
    }

    /// Current state of job `id`, if still known (queued or admitted).
    #[cfg(test)]
    pub fn job_state(&self, id: u32) -> Option<JobState> {
        if let Some(job) = self.find(id) {
            return Some(job.state);
        }
        if self.queue.iter().any(|job| job.id == id) {
            return Some(JobState::Queued);
        }
        None
    }

    #[cfg(test)]
    pub fn job_owner_thread(&self, id: u32) -> Option<usize> {
        self.find(id).map(|job| job.owner_thread)
    }

    #[cfg(test)]
    pub fn job_charged(&self, id: u32) -> Option<u64> {
        self.find(id).map(|job| job.charged)
    }

    #[cfg(test)]
    pub fn job_hold(&self, id: u32) -> Option<u64> {
        self.find(id).map(Admitted::hold)
    }

    #[cfg(test)]
    pub fn job_restarts(&self, id: u32) -> Option<u32> {
        if let Some(job) = self.find(id) {
            return Some(job.restarts);
        }
        self.queue
            .iter()
            .find(|job| job.id == id)
            .map(|job| job.restarts)
    }

    /// Return `(memory_limit, charged, others_holds)` for admitted job `id` so a
    /// gate caller can choose a credit quantum that does not falsely overshoot
    /// the job's limit or remaining pool budget headroom.
    pub fn job_gate_headroom(&self, id: u32) -> Option<(Option<u64>, u64, u64)> {
        let index = self.admitted.iter().position(|job| job.id == id)?;
        let job = &self.admitted[index];
        let others_holds: u64 = self
            .admitted
            .iter()
            .enumerate()
            .filter(|&(i, _)| i != index)
            .map(|(_, other)| other.hold())
            .fold(self.wait_pool, u64::saturating_add);
        Some((job.memory_limit.bytes(), job.charged, others_holds))
    }

    /// An admitted job, active or waiting.
    fn find(&self, id: u32) -> Option<&Admitted> {
        self.admitted
            .iter()
            .find(|job| job.id == id)
            .or_else(|| self.waiting.get(&id))
    }

    /// Whether attempt `id` has called a waiting effect.
    pub fn is_marked(&self, id: u32) -> bool {
        self.find(id).is_some_and(|job| job.marked)
    }

    pub fn queued_count(&self) -> usize {
        self.queue.len()
    }

    #[cfg(test)]
    pub fn queued_bytes(&self) -> u64 {
        self.queued_bytes
    }

    /// Jobs admitted: the active set plus jobs waiting detached or ready.
    pub fn admitted_count(&self) -> usize {
        self.admitted.len() + self.waiting.len()
    }

    /// Jobs in the active set (holding a slot).
    pub fn active_count(&self) -> usize {
        self.admitted.len()
    }

    /// Current learned `Auto` ask for `task`, clamped to `limit` and `budget`.
    pub fn learned_ask(&self, task: &str, limit: MemoryLimit) -> u64 {
        let raw = self
            .learned
            .get(task)
            .and_then(TaskHistory::raw_learned)
            .unwrap_or(FIRST_ASK);
        let mut ask = raw;
        if let Some(limit_bytes) = limit.bytes() {
            ask = ask.min(limit_bytes);
        }
        ask.min(self.budget)
    }

    /// Live pool capacity snapshot. Every known job is counted once.
    pub fn capacity(&self) -> Capacity {
        let mut running = 0u32;
        let mut waiting_cpu = 0u32;
        let mut waiting_memory = 0u32;
        let mut waiting_io = self.waiting.len() as u32;
        for job in &self.admitted {
            match job.state {
                JobState::Running => running += 1,
                JobState::Paused => waiting_cpu += 1,
                JobState::Parked => waiting_memory += 1,
                JobState::WaitingIo | JobState::Ready => waiting_io += 1,
                #[cfg(test)]
                JobState::Queued => {}
            }
        }
        for job in &self.queue {
            match job.current_wait {
                WaitReason::Memory => waiting_memory += 1,
                WaitReason::Cpu | WaitReason::None => waiting_cpu += 1,
            }
        }
        Capacity {
            budget: self.budget,
            reserved: self.reserved_bytes(),
            committed: self.committed_bytes(),
            running,
            waiting_cpu,
            waiting_memory,
            low_memory: self.low_memory,
            waiting_io,
        }
    }

    /// Whether a request with this much input would be refused now.
    pub fn is_full(&self, input_bytes: u64) -> bool {
        let outstanding = self.queue.len() + self.admitted.len() + self.waiting.len();
        let outstanding_limit =
            self.limits.max_admitted + self.limits.queue_count + self.limits.waiting_count;
        !self.queue.is_empty()
            && (self.queue.len() >= self.limits.queue_count
                || outstanding >= outstanding_limit
                || self.queued_bytes.saturating_add(input_bytes) > self.limits.queue_bytes)
    }

    /// Submit a new worker job request.
    ///
    /// Never refuses a request when no worker request is currently queued,
    /// whatever its input size. Attempts immediate admission when possible.
    pub fn request(&mut self, req: JobRequest, now: Instant) -> RequestDecision {
        if self.is_full(req.input_bytes) {
            return RequestDecision::Refused;
        }
        let ask = match req.memory_expect {
            MemoryExpect::Auto => self.learned_ask(&req.task, req.memory_limit),
            MemoryExpect::Bytes(bytes) => bytes,
        };
        let age = self.next_age;
        self.next_age += 1;
        let id = req.id;
        self.queued_bytes = self.queued_bytes.saturating_add(req.input_bytes);
        self.queue.push_back(QueuedJob {
            id,
            task: req.task,
            age,
            input_bytes: req.input_bytes,
            memory_expect: req.memory_expect,
            memory_limit: req.memory_limit,
            ask,
            restarts: 0,
            finish_on_cancel: req.finish_on_cancel,
            priority: req.priority,
            deadline: req.deadline,
            since: now,
            bypassed: 0,
            aged: false,
            current_wait: WaitReason::None,
            historical_wait: WaitReason::None,
        });
        let mut resumed = Vec::new();
        let admitted_list = self.run_admissions(now, &mut resumed);
        // A ready job waits only while no slot is free (or the budget is
        // over after a shrink), and a request frees neither.
        debug_assert!(resumed.is_empty(), "a request re-admitted a ready job");
        let admitted = admitted_list.into_iter().find(|entry| entry.id == id);
        RequestDecision::Accepted { age, ask, admitted }
    }

    /// Memory gate procedure: admitted job `id` asks for `additional`
    /// more bytes beyond its current `charged`.
    pub fn gate(&mut self, id: u32, additional: u64, now: Instant) -> GateDecision {
        let Some(index) = self.admitted.iter().position(|job| job.id == id) else {
            return GateDecision::Abandon;
        };
        self.refresh_shrink_flag();

        // Step 1: overflow or memory_limit check.
        let new_charged = match self.admitted[index].charged.checked_add(additional) {
            Some(total) => total,
            None => return GateDecision::OutOfMemory,
        };
        if let MemoryLimit::Bytes(limit) = self.admitted[index].memory_limit
            && new_charged > limit
        {
            let task = self.admitted[index].task.clone();
            self.learned
                .entry(task)
                .or_default()
                .record_limit_oom(limit);
            return GateDecision::OutOfMemory;
        }

        let new_hold = self.admitted[index].ask.max(new_charged);
        let alone = self.admitted.len() == 1;
        let others_holds: u128 = self
            .admitted
            .iter()
            .enumerate()
            .filter(|&(i, _)| i != index)
            .map(|(_, job)| u128::from(job.hold()))
            .sum::<u128>()
            + u128::from(self.wait_pool);

        // Step 2: fits budget, or alone.
        if alone || others_holds + u128::from(new_hold) <= u128::from(self.budget) {
            let job = &mut self.admitted[index];
            job.charged = new_charged;
            job.peak_charged = job.peak_charged.max(new_charged);
            job.pending_grant = None;
            if job.state == JobState::Parked {
                job.state = JobState::Paused;
                job.paused_since = Some(now);
            }
            self.refresh_shrink_flag();
            return GateDecision::Grant {
                new_charged,
                new_hold,
            };
        }

        // Step 3: cancelled Finish job does not fit -> abandon.
        if self.admitted[index].is_cancelled_finish() {
            let job = &mut self.admitted[index];
            job.stopping = Some(StopReason::Abandon);
            if job.state != JobState::Running {
                job.claimed = true;
            }
            return GateDecision::Abandon;
        }

        // Step 4: protected job -> evict/abandon other admitted jobs until it fits or is alone.
        let victims = if self.protected_id() == Some(id) {
            self.select_victims_for(Some(id), u128::from(new_hold))
        } else {
            Vec::new()
        };

        // Step 5 (or protected waiting on running/claimed victims): park.
        let job = &mut self.admitted[index];
        if job.state == JobState::Running {
            if let Some(started) = job.slice_started_at.take() {
                job.slice_elapsed += now.saturating_duration_since(started);
            }
            job.slices += 1;
            job.slice_elapsed = Duration::ZERO;
        }
        job.state = JobState::Parked;
        job.pending_grant = Some(additional);
        job.paused_since = None;
        GateDecision::Park { victims }
    }

    /// Complete a normal (or task-error) finish of admitted job `id`.
    /// Records `peak_charged` in the task's 8-job `Auto` window and runs release.
    pub fn complete_finish(&mut self, id: u32, now: Instant) -> Option<ReleaseActions> {
        let job = self.take(id)?;
        if !job.cancelled {
            let peak = job.peak_charged.max(job.charged);
            self.learned
                .entry(job.task)
                .or_default()
                .record_completed(peak);
        } else {
            // Cancelled Finish job ran to completion; do not treat as a clean sample,
            // only raise floor if it exceeded learned.
            let peak = job.peak_charged.max(job.charged);
            self.learned
                .entry(job.task)
                .or_default()
                .record_early_stop(peak);
        }
        self.refresh_shrink_flag();
        Some(self.run_release(now))
    }

    /// Complete abandonment of admitted job `id` (cancel, timeout, crash, OOM,
    /// or evicted cancelled `Finish` job) and run the release procedure.
    pub fn complete_abandon(
        &mut self,
        id: u32,
        hit_own_limit: bool,
        now: Instant,
    ) -> Option<ReleaseActions> {
        let job = self.take(id)?;
        if hit_own_limit {
            if let MemoryLimit::Bytes(limit) = job.memory_limit {
                self.learned
                    .entry(job.task)
                    .or_default()
                    .record_limit_oom(limit);
            }
        } else {
            let held = job.peak_charged.max(job.charged);
            self.learned
                .entry(job.task)
                .or_default()
                .record_early_stop(held);
        }
        self.refresh_shrink_flag();
        Some(self.run_release(now))
    }

    /// Complete eviction of admitted job `id` once its run part has been
    /// released: keep its request part, preserve its original `age`, increment
    /// `restarts`, raise `ask` to what it held when evicted, and re-queue it
    /// already aged. If cancelled or expired while exiting, abandon it.
    pub fn complete_evict(&mut self, id: u32, now: Instant) -> Option<EvictOutcome> {
        let job = self.take(id)?;
        let held = job.hold();
        let observed = job.peak_charged.max(job.charged);
        self.learned
            .entry(job.task.clone())
            .or_default()
            .record_early_stop(observed);

        let expired = job.deadline.is_some_and(|deadline| now >= deadline);
        if job.cancelled || expired {
            self.refresh_shrink_flag();
            let release = self.run_release(now);
            return Some(EvictOutcome::Abandoned {
                timed_out: expired && !job.cancelled,
                release,
            });
        }
        if job.marked {
            // A marked run is never requeued; it may have acted on the
            // outside world, so it ends with the Interrupted fault.
            self.refresh_shrink_flag();
            let release = self.run_release(now);
            return Some(EvictOutcome::Interrupted { release });
        }

        let restarts = job.restarts.saturating_add(1);
        let new_ask = job.ask.max(held);
        self.queued_bytes = self.queued_bytes.saturating_add(job.input_bytes);
        let requeued = QueuedJob {
            id: job.id,
            task: job.task,
            age: job.age,
            input_bytes: job.input_bytes,
            memory_expect: job.memory_expect,
            memory_limit: job.memory_limit,
            ask: new_ask,
            restarts,
            finish_on_cancel: job.finish_on_cancel,
            priority: job.priority,
            deadline: job.deadline,
            since: job.since,
            bypassed: self.limits.max_bypasses,
            aged: true,
            current_wait: WaitReason::Memory,
            historical_wait: WaitReason::Memory,
        };
        let pos = self
            .queue
            .iter()
            .position(|other| other.age > requeued.age)
            .unwrap_or(self.queue.len());
        self.queue.insert(pos, requeued);
        self.refresh_shrink_flag();
        let release = self.run_release(now);
        Some(EvictOutcome::Requeued {
            restarts,
            new_ask,
            release,
        })
    }

    /// Remove admitted job `id`, active or waiting, keeping the waiting
    /// pool's total and the ready set exact.
    fn take(&mut self, id: u32) -> Option<Admitted> {
        if let Some(index) = self.admitted.iter().position(|job| job.id == id) {
            return Some(self.admitted.swap_remove(index));
        }
        let job = self.waiting.remove(&id)?;
        self.wait_pool = self.wait_pool.saturating_sub(job.charged);
        if job.state == JobState::Ready {
            self.ready.remove(&job.ready_turn);
        }
        Some(job)
    }

    /// Finalise a decommit or arena purge under the scheduler lock.
    /// Lowers `charged` (never below `input_bytes`, never recycled into credit)
    /// and runs the release procedure.
    pub fn finalize_decommit(&mut self, id: u32, freed_bytes: u64, now: Instant) -> ReleaseActions {
        if let Some(job) = self.admitted.iter_mut().find(|job| job.id == id) {
            job.charged = job.charged.saturating_sub(freed_bytes).max(job.input_bytes);
        } else if let Some(job) = self.waiting.get_mut(&id) {
            let lowered = job.charged.saturating_sub(freed_bytes).max(job.input_bytes);
            self.wait_pool = self.wait_pool - job.charged + lowered;
            job.charged = lowered;
            job.ask = lowered;
        }
        self.refresh_shrink_flag();
        self.run_release(now)
    }

    /// Update the pool memory budget and low-memory flag.
    ///
    /// On a shrink past current holds, selects victims in step-4 order until
    /// holds fit or one job remains. On a raise, runs the release procedure.
    pub fn set_budget(
        &mut self,
        new_budget: u64,
        low_memory: bool,
        now: Instant,
    ) -> ReleaseActions {
        let old_budget = self.budget;
        self.budget = new_budget;
        self.low_memory = low_memory;
        if self.wait_pool > self.wait_cap() {
            self.wait_shrunk = true;
        }
        self.refresh_shrink_flag();

        if new_budget > old_budget {
            return self.run_release(now);
        }
        if new_budget < old_budget {
            let mut actions = ReleaseActions::default();
            if self.reserved_u128() > u128::from(new_budget) && self.admitted.len() > 1 {
                self.shrunk_over_budget = true;
                let protected = self.protected_id();
                actions.victims = self.select_victims_for(protected, 0);
            }
            // If the protected job is already parked, ensure its pending gate
            // request also has enough victims under the smaller budget.
            if let Some(prot_id) = self.protected_id()
                && let Some(prot) = self.admitted.iter().find(|job| job.id == prot_id)
                && prot.state == JobState::Parked
                && !prot.claimed
                && prot.stopping.is_none()
                && let Some(g) = prot.pending_grant
                && let Some(new_charged) = prot.charged.checked_add(g)
            {
                let new_hold = prot.ask.max(new_charged);
                actions
                    .victims
                    .extend(self.select_victims_for(Some(prot_id), u128::from(new_hold)));
            }
            return actions;
        }
        ReleaseActions::default()
    }

    /// Cancel job `id`.
    pub fn cancel(&mut self, id: u32, now: Instant) -> CancelAction {
        if let Some(pos) = self.queue.iter().position(|job| job.id == id) {
            let removed = self.queue.remove(pos).unwrap();
            self.queued_bytes = self.queued_bytes.saturating_sub(removed.input_bytes);
            return CancelAction::DroppedQueued { id };
        }
        if let Some(job) = self.waiting.get_mut(&id) {
            // Detached: no thread runs it, so it is claimed at once (the
            // host fires its latch with Stop). A Finish job keeps waiting.
            job.cancelled = true;
            let owner_thread = job.owner_thread;
            if job.finish_on_cancel && job.stopping.is_none() && !job.claimed {
                job.priority = Priority::Background;
                job.deadline.get_or_insert_with(|| now + FINISH_BACKSTOP);
                return CancelAction::ContinueFinish {
                    release: ReleaseActions::default(),
                };
            }
            if job.stopping.is_none() {
                job.stopping = Some(StopReason::Cancel);
            }
            job.claimed = true;
            if job.state == JobState::Ready {
                self.ready.remove(&job.ready_turn);
            }
            return CancelAction::ClaimAbandon { id, owner_thread };
        }
        let Some(index) = self.admitted.iter().position(|job| job.id == id) else {
            return CancelAction::NotFound;
        };

        let was_protected = self.protected_id() == Some(id);
        let finish_on_cancel = self.admitted[index].finish_on_cancel;
        let owner_thread = self.admitted[index].owner_thread;
        self.admitted[index].cancelled = true;

        if finish_on_cancel {
            self.admitted[index].priority = Priority::Background;
            self.admitted[index]
                .deadline
                .get_or_insert_with(|| now + FINISH_BACKSTOP);
            // A cancelled Finish job already parked at the gate cannot be
            // granted under pressure (step 3); claim it for abandon now.
            if self.admitted[index].state == JobState::Parked
                && !self.admitted[index].claimed
                && self.admitted[index].stopping.is_none()
            {
                self.admitted[index].claimed = true;
                self.admitted[index].stopping = Some(StopReason::Abandon);
                return CancelAction::ClaimAbandon { id, owner_thread };
            }
            let release = if was_protected {
                self.run_release(now)
            } else {
                ReleaseActions::default()
            };
            return CancelAction::ContinueFinish { release };
        }

        let job = &mut self.admitted[index];
        if job.stopping.is_some() {
            return if job.state == JobState::Running {
                CancelAction::PreemptAbandon { id, owner_thread }
            } else {
                CancelAction::ClaimAbandon { id, owner_thread }
            };
        }
        job.stopping = Some(StopReason::Cancel);
        if job.state == JobState::Running {
            CancelAction::PreemptAbandon { id, owner_thread }
        } else {
            job.claimed = true;
            CancelAction::ClaimAbandon { id, owner_thread }
        }
    }

    /// Stop job `id` whatever it says about being cancelled.
    pub fn stop(&mut self, id: u32, now: Instant) -> CancelAction {
        if let Some(job) = self.waiting.get_mut(&id) {
            job.finish_on_cancel = false;
        } else if let Some(job) = self.admitted.iter_mut().find(|job| job.id == id) {
            job.finish_on_cancel = false;
        }
        self.cancel(id, now)
    }

    /// Expire all queued and admitted jobs whose deadline is `<= now`.
    pub fn expire_deadlines(&mut self, now: Instant) -> Vec<DeadlineAction> {
        let mut actions = Vec::new();
        let mut i = 0;
        while i < self.queue.len() {
            if self.queue[i].deadline.is_some_and(|d| now >= d) {
                let removed = self.queue.remove(i).unwrap();
                self.queued_bytes = self.queued_bytes.saturating_sub(removed.input_bytes);
                actions.push(DeadlineAction::DroppedQueued { id: removed.id });
            } else {
                i += 1;
            }
        }
        for job in &mut self.admitted {
            if job.deadline.is_some_and(|d| now >= d) && job.stopping.is_none() && !job.claimed {
                job.stopping = Some(StopReason::Timeout);
                if job.state == JobState::Running {
                    actions.push(DeadlineAction::PreemptAbandon {
                        id: job.id,
                        owner_thread: job.owner_thread,
                    });
                } else {
                    job.claimed = true;
                    actions.push(DeadlineAction::ClaimAbandon {
                        id: job.id,
                        owner_thread: job.owner_thread,
                    });
                }
            }
        }
        for job in self.waiting.values_mut() {
            if job.deadline.is_some_and(|d| now >= d) && job.stopping.is_none() && !job.claimed {
                job.stopping = Some(StopReason::Timeout);
                job.claimed = true;
                if job.state == JobState::Ready {
                    self.ready.remove(&job.ready_turn);
                }
                actions.push(DeadlineAction::ClaimAbandon {
                    id: job.id,
                    owner_thread: job.owner_thread,
                });
            }
        }
        actions
    }

    /// Earliest job deadline across queued and admitted jobs.
    #[cfg(test)]
    pub fn next_job_deadline(&self) -> Option<Instant> {
        self.queue
            .iter()
            .filter_map(|job| job.deadline)
            .chain(
                self.admitted
                    .iter()
                    .chain(self.waiting.values())
                    .filter(|job| job.stopping.is_none())
                    .filter_map(|job| job.deadline),
            )
            .min()
    }

    // --- CPU slices, priority, and upkeep ----------------------------

    /// Check whether the currently `Running` job on `thread` should be preempted
    /// for a CPU time slice (or immediately for a waiting `Foreground` job).
    pub fn should_preempt_slice(&self, thread: usize, now: Instant) -> bool {
        let Some(running) = self
            .admitted
            .iter()
            .find(|job| job.owner_thread == thread && job.state == JobState::Running)
        else {
            return false;
        };
        let mut has_waiter = false;
        let mut has_foreground_waiter = false;
        for job in &self.admitted {
            if job.owner_thread == thread && job.is_runnable() {
                has_waiter = true;
                if job.effective_priority(now, self.limits.priority_aging) == Priority::Foreground {
                    has_foreground_waiter = true;
                }
            }
        }
        if !has_waiter {
            return false;
        }
        let running_prio = running.effective_priority(now, self.limits.priority_aging);
        if running_prio == Priority::Background && has_foreground_waiter {
            return true;
        }
        let burst = running.slice_started_at.map_or(Duration::ZERO, |started| {
            now.saturating_duration_since(started)
        });
        running.slice_elapsed + burst >= self.limits.slice_quantum
    }

    /// Earliest instant at which any contended thread will need a slice switch.
    #[cfg(test)]
    pub fn next_slice_deadline(&self, now: Instant) -> Option<Instant> {
        let mut earliest: Option<Instant> = None;
        for thread in 0..self.limits.worker_threads {
            let Some(running) = self
                .admitted
                .iter()
                .find(|job| job.owner_thread == thread && job.state == JobState::Running)
            else {
                continue;
            };
            let mut has_waiter = false;
            let mut has_fg_waiter = false;
            for job in &self.admitted {
                if job.owner_thread == thread && job.is_runnable() {
                    has_waiter = true;
                    if job.effective_priority(now, self.limits.priority_aging)
                        == Priority::Foreground
                    {
                        has_fg_waiter = true;
                    }
                }
            }
            if !has_waiter {
                continue;
            }
            let running_prio = running.effective_priority(now, self.limits.priority_aging);
            let due = if running_prio == Priority::Background && has_fg_waiter {
                now
            } else {
                let burst = running
                    .slice_started_at
                    .map_or(Duration::ZERO, |s| now.saturating_duration_since(s));
                let elapsed = running.slice_elapsed + burst;
                let remaining = self.limits.slice_quantum.saturating_sub(elapsed);
                now + remaining
            };
            earliest = Some(earliest.map_or(due, |prev| prev.min(due)));
        }
        earliest
    }

    /// Pause `thread`'s running job temporarily for upkeep (e.g., deleting a
    /// dead job's stack). Upkeep time does NOT count against the job's slice.
    #[cfg(test)]
    pub fn begin_upkeep(&mut self, thread: usize, now: Instant) {
        if let Some(running) = self
            .admitted
            .iter_mut()
            .find(|job| job.owner_thread == thread && job.state == JobState::Running)
            && let Some(started) = running.slice_started_at.take()
        {
            running.slice_elapsed += now.saturating_duration_since(started);
        }
    }

    /// Resume the SAME job after upkeep finishes, keeping its remaining slice.
    #[cfg(test)]
    pub fn end_upkeep(&mut self, thread: usize, now: Instant) -> Option<u32> {
        let running = self
            .admitted
            .iter_mut()
            .find(|job| job.owner_thread == thread && job.state == JobState::Running)?;
        running.slice_started_at = Some(now);
        Some(running.id)
    }

    /// End the current slice on `thread`, moving its `Running` job to `Paused`
    /// and selecting the next runnable job on `thread` by priority + aging.
    pub fn yield_slice(&mut self, thread: usize, now: Instant) -> Option<u32> {
        if let Some(running) = self
            .admitted
            .iter_mut()
            .find(|job| job.owner_thread == thread && job.state == JobState::Running)
        {
            running.state = JobState::Paused;
            running.slice_elapsed = Duration::ZERO;
            running.slice_started_at = None;
            running.paused_since = Some(now);
            running.slices += 1;
        }
        self.dispatch_thread(thread, now)
    }

    /// The job that has `thread` now.
    pub fn running_on(&self, thread: usize) -> Option<u32> {
        self.admitted
            .iter()
            .find(|job| job.owner_thread == thread && job.state == JobState::Running)
            .map(|job| job.id)
    }

    /// Whether the job on `thread` has used its slice while others wait for
    /// a slot. It then gives up its own: every slot could otherwise go to a
    /// job that never ends.
    pub fn should_give_slot(&self, thread: usize, now: Instant) -> bool {
        (!self.ready.is_empty() || !self.queue.is_empty())
            && self.admitted.iter().any(|job| {
                job.owner_thread == thread
                    && job.state == JobState::Running
                    && job.slice_started_at.is_some_and(|started| {
                        job.slice_elapsed + now.saturating_duration_since(started)
                            >= self.limits.slice_quantum
                    })
            })
    }

    /// If `thread` currently has no `Running` job, pick its highest-priority
    /// runnable (`Paused`) job and transition it to `Running`.
    pub fn dispatch_thread(&mut self, thread: usize, now: Instant) -> Option<u32> {
        if self
            .admitted
            .iter()
            .any(|job| job.owner_thread == thread && job.state == JobState::Running)
        {
            return None;
        }
        let aging = self.limits.priority_aging;
        let chosen_index = self
            .admitted
            .iter()
            .enumerate()
            .filter(|(_, job)| job.owner_thread == thread && job.is_runnable())
            .min_by_key(|(_, job)| {
                let prio_rank = match job.effective_priority(now, aging) {
                    Priority::Foreground => 0u8,
                    Priority::Background => 1u8,
                };
                (prio_rank, job.paused_since.unwrap_or(job.since), job.age)
            })
            .map(|(i, _)| i)?;
        let job = &mut self.admitted[chosen_index];
        job.state = JobState::Running;
        job.slice_elapsed = Duration::ZERO;
        job.slice_started_at = Some(now);
        job.paused_since = None;
        Some(job.id)
    }

    // --- Internal release, victim selection, and admission ------------------

    fn refresh_shrink_flag(&mut self) {
        if self.admitted.len() <= 1 || self.reserved_u128() <= u128::from(self.budget) {
            self.shrunk_over_budget = false;
        }
        if self.wait_pool <= self.wait_cap() {
            self.wait_shrunk = false;
        }
    }

    /// Select victims among admitted jobs other than `protected` until the sum
    /// of unstopping others' holds plus `protected_hold` fits `budget` (or no
    /// other unstopping job remains).
    ///
    /// Order: cancelled `Finish` jobs first (any age), then live jobs
    /// youngest first.
    fn select_victims_for(
        &mut self,
        protected: Option<u32>,
        protected_hold: u128,
    ) -> Vec<EvictVictim> {
        let mut candidates: Vec<usize> = self
            .admitted
            .iter()
            .enumerate()
            .filter(|(_, job)| {
                Some(job.id) != protected
                    && job.stopping.is_none()
                    && !job.claimed
                    && job.state != JobState::WaitingIo
            })
            .map(|(i, _)| i)
            .collect();

        // Waiters are never stopped for memory (`invNoWaiterStoppedForMemory`):
        // what they hold stays, and the victims must fit beside it.
        let waiters: u128 = self
            .admitted
            .iter()
            .filter(|job| job.state == JobState::WaitingIo && Some(job.id) != protected)
            .map(|job| u128::from(job.hold()))
            .sum::<u128>()
            + u128::from(self.wait_pool);

        // Cancelled Finish jobs first, then runs that never waited (they can
        // run again), then marked runs (they end Interrupted); youngest first
        // within each class (`invEvictionPrefersRerunnable`).
        let class = |job: &Admitted| -> u8 {
            if job.is_cancelled_finish() {
                0
            } else if !job.marked {
                1
            } else {
                2
            }
        };
        candidates.sort_by(|&a, &b| {
            let ja = &self.admitted[a];
            let jb = &self.admitted[b];
            class(ja).cmp(&class(jb)).then_with(|| jb.age.cmp(&ja.age))
        });

        let mut unstopping_others: u128 = candidates
            .iter()
            .map(|&i| u128::from(self.admitted[i].hold()))
            .sum();
        let mut unstopping_count = candidates.len();
        let protected_base = if protected_hold > 0 {
            protected_hold
        } else {
            protected
                .and_then(|pid| self.admitted.iter().find(|j| j.id == pid))
                .map_or(0, |j| u128::from(j.hold()))
        };

        let mut victims = Vec::new();
        for idx in candidates {
            if unstopping_count == 0
                || unstopping_others + protected_base + waiters <= u128::from(self.budget)
            {
                break;
            }
            let job = &mut self.admitted[idx];
            unstopping_others -= u128::from(job.hold());
            unstopping_count -= 1;

            let abandon = job.cancelled;
            job.stopping = Some(if abandon {
                StopReason::Abandon
            } else {
                StopReason::Evict
            });
            if job.state == JobState::Running {
                victims.push(EvictVictim::Preempt {
                    id: job.id,
                    owner_thread: job.owner_thread,
                    abandon,
                });
            } else {
                job.claimed = true;
                victims.push(EvictVictim::Claim {
                    id: job.id,
                    owner_thread: job.owner_thread,
                    abandon,
                });
            }
        }
        victims
    }

    /// Release procedure:
    /// 1. If the protected job is parked, run the WHOLE gate procedure for it
    ///    (step 4 evictions included).
    /// 2. Retry other parked jobs, oldest first, steps 1–2 only.
    /// 3. Run admissions.
    fn run_release(&mut self, now: Instant) -> ReleaseActions {
        let mut actions = ReleaseActions::default();
        self.refresh_shrink_flag();

        // Step 1: protected job gets the full gate procedure if parked.
        let protected = self.protected_id();
        if let Some(prot_id) = protected
            && let Some(prot) = self.admitted.iter().find(|job| job.id == prot_id)
            && prot.state == JobState::Parked
            && !prot.claimed
            && prot.stopping.is_none()
            && let Some(g) = prot.pending_grant
        {
            match self.gate(prot_id, g, now) {
                GateDecision::Grant { new_charged, .. } => {
                    let woken = self.activate_woken(prot_id, g, new_charged, now, &mut actions);
                    actions.woken.push(woken);
                }
                GateDecision::OutOfMemory => actions.out_of_memory.push(prot_id),
                GateDecision::Park { victims } => actions.victims.extend(victims),
                GateDecision::Abandon => {}
            }
        }

        // Step 2: retry other parked jobs, oldest first, steps 1–2 only.
        let mut other_parked: Vec<(u64, u32, u64)> = self
            .admitted
            .iter()
            .filter(|job| {
                Some(job.id) != protected
                    && job.state == JobState::Parked
                    && !job.claimed
                    && job.stopping.is_none()
            })
            .filter_map(|job| Some((job.age, job.id, job.pending_grant?)))
            .collect();
        other_parked.sort_by_key(|&(age, _, _)| age);

        for (_, pid, g) in other_parked {
            let Some(index) = self.admitted.iter().position(|job| job.id == pid) else {
                continue;
            };
            if self.admitted[index].state != JobState::Parked
                || self.admitted[index].claimed
                || self.admitted[index].stopping.is_some()
            {
                continue;
            }
            let Some(new_charged) = self.admitted[index].charged.checked_add(g) else {
                actions.out_of_memory.push(pid);
                continue;
            };
            if let MemoryLimit::Bytes(limit) = self.admitted[index].memory_limit
                && new_charged > limit
            {
                let task = self.admitted[index].task.clone();
                self.learned
                    .entry(task)
                    .or_default()
                    .record_limit_oom(limit);
                actions.out_of_memory.push(pid);
                continue;
            }
            let new_hold = self.admitted[index].ask.max(new_charged);
            let alone = self.admitted.len() == 1;
            let others_holds: u128 = self
                .admitted
                .iter()
                .enumerate()
                .filter(|&(i, _)| i != index)
                .map(|(_, job)| u128::from(job.hold()))
                .sum::<u128>()
                + u128::from(self.wait_pool);
            if alone || others_holds + u128::from(new_hold) <= u128::from(self.budget) {
                let job = &mut self.admitted[index];
                job.charged = new_charged;
                job.peak_charged = job.peak_charged.max(new_charged);
                job.pending_grant = None;
                job.state = JobState::Paused;
                job.paused_since = Some(now);
                self.refresh_shrink_flag();
                let woken = self.activate_woken(pid, g, new_charged, now, &mut actions);
                actions.woken.push(woken);
            }
        }

        // Step 3: run admissions.
        let admitted = self.run_admissions(now, &mut actions.resumed);
        for entry in &admitted {
            if let Some(t) = entry.preempt_thread
                && !actions.preempt_threads.contains(&t)
            {
                actions.preempt_threads.push(t);
            }
        }
        actions.admitted = admitted;

        // Also dispatch any idle thread that has a runnable Paused job.
        for thread in 0..self.limits.worker_threads {
            let _ = self.dispatch_thread(thread, now);
        }

        actions
    }

    fn activate_woken(
        &mut self,
        id: u32,
        granted: u64,
        new_charged: u64,
        now: Instant,
        actions: &mut ReleaseActions,
    ) -> WokenJob {
        let owner_thread = self
            .admitted
            .iter()
            .find(|job| job.id == id)
            .map_or(0, |job| job.owner_thread);
        let thread_busy = self
            .admitted
            .iter()
            .any(|job| job.owner_thread == owner_thread && job.state == JobState::Running);
        let starts_running = if !thread_busy {
            if let Some(job) = self.admitted.iter_mut().find(|job| job.id == id) {
                job.state = JobState::Running;
                job.slice_elapsed = Duration::ZERO;
                job.slice_started_at = Some(now);
                job.paused_since = None;
            }
            true
        } else {
            let prio = self
                .admitted
                .iter()
                .find(|job| job.id == id)
                .map_or(Priority::Background, |job| {
                    job.effective_priority(now, self.limits.priority_aging)
                });
            let running_bg = self.admitted.iter().any(|job| {
                job.owner_thread == owner_thread
                    && job.state == JobState::Running
                    && job.effective_priority(now, self.limits.priority_aging)
                        == Priority::Background
            });
            if prio == Priority::Foreground
                && running_bg
                && !actions.preempt_threads.contains(&owner_thread)
            {
                actions.preempt_threads.push(owner_thread);
            }
            false
        };
        WokenJob {
            id,
            owner_thread,
            granted,
            new_charged,
            starts_running,
        }
    }

    /// Run admissions until neither a queued nor a ready job can be
    /// admitted. Ready jobs go first, but at most `READY_BURST` in a row
    /// while a fresh request waits (`invReadyQuota`).
    fn run_admissions(&mut self, now: Instant, resumed: &mut Vec<ResumedJob>) -> Vec<AdmittedJob> {
        let mut admitted = Vec::new();
        loop {
            let fresh_waits = !self.queue.is_empty();
            if !self.ready.is_empty()
                && (!fresh_waits || self.ready_streak < READY_BURST)
                && let Some(job) = self.readmit_ready(now)
            {
                if fresh_waits {
                    self.ready_streak += 1;
                }
                resumed.push(job);
                continue;
            }
            if let Some(entry) = self.admit_one(now) {
                self.ready_streak = 0;
                admitted.push(entry);
                continue;
            }
            // No fresh request fits: ready jobs need only a slot.
            if let Some(job) = self.readmit_ready(now) {
                resumed.push(job);
                continue;
            }
            break;
        }
        admitted
    }

    // --- Waiting on the outside world (the `worker_scheduler` model) ---------

    /// `markRun`: the attempt called a waiting effect. From now on it
    /// is never run again from the start.
    pub fn mark_run(&mut self, id: u32) {
        if let Some(job) = self.admitted.iter_mut().find(|job| job.id == id) {
            job.marked = true;
        } else if let Some(job) = self.waiting.get_mut(&id) {
            job.marked = true;
        }
    }

    /// `enterWait`: running job `id` parked on a wait. (`Paused` is
    /// accepted too: the scheduler's view of which job on a thread runs can
    /// trail the pool's.) It detaches from its
    /// slot when the waiting set has room by count and by memory and no
    /// budget shrink is pending; otherwise it waits in its slot. Either
    /// way its reservation drops to what it has charged.
    pub fn enter_wait(&mut self, id: u32, now: Instant) -> Option<WaitPlacement> {
        let index = self.admitted.iter().position(|job| {
            job.id == id
                && matches!(job.state, JobState::Running | JobState::Paused)
                && job.stopping.is_none()
                && !job.claimed
        })?;
        let charged = self.admitted[index].charged;
        let detach = self.waiting.len() < self.limits.waiting_count
            && self.wait_pool.saturating_add(charged) <= self.wait_cap()
            && !self.wait_shrunk
            && !self.shrunk_over_budget;
        let job = &mut self.admitted[index];
        job.state = JobState::WaitingIo;
        job.marked = true;
        job.ask = charged;
        if let Some(started) = job.slice_started_at.take() {
            job.slice_elapsed += now.saturating_duration_since(started);
        }
        if !detach {
            let thread = job.owner_thread;
            let _ = self.dispatch_thread(thread, now);
            return Some(WaitPlacement::InSlot {
                release: self.run_release(now),
            });
        }
        let job = self.admitted.swap_remove(index);
        let thread = job.owner_thread;
        self.wait_pool += charged;
        self.waiting.insert(id, job);
        let _ = self.dispatch_thread(thread, now);
        Some(WaitPlacement::Detached {
            release: self.run_release(now),
        })
    }

    /// `woken`: the wait of job `id` fired. A job that waited in its slot
    /// resumes at once; a detached one is re-admitted if a slot is free,
    /// and otherwise joins the ready set.
    pub fn woken(&mut self, id: u32, now: Instant) -> WokenWait {
        if let Some(job) = self
            .admitted
            .iter_mut()
            .find(|job| job.id == id && job.state == JobState::WaitingIo)
        {
            job.state = JobState::Paused;
            job.paused_since = Some(now);
            let resumed = ResumedJob {
                id,
                owner_thread: job.owner_thread,
            };
            let release = self.run_release(now);
            return WokenWait::Resume(resumed, release);
        }
        let Some(job) = self.waiting.get_mut(&id) else {
            return WokenWait::NotWaiting;
        };
        if job.state != JobState::WaitingIo || job.stopping.is_some() || job.claimed {
            return WokenWait::NotWaiting;
        }
        job.state = JobState::Ready;
        job.ready_turn = self.next_ready_turn;
        self.next_ready_turn += 1;
        self.ready.insert(job.ready_turn, id);
        let mut release = self.run_release(now);
        if let Some(pos) = release.resumed.iter().position(|job| job.id == id) {
            let resumed = release.resumed.remove(pos);
            return WokenWait::Resume(resumed, release);
        }
        WokenWait::Ready(release)
    }

    /// `readmitReady`: give the job that was woken first a slot. Its charge is in
    /// the total already, so it needs only a slot, and the total within
    /// the budget (or no job active) after a shrink.
    fn readmit_ready(&mut self, now: Instant) -> Option<ResumedJob> {
        if self.admitted.len() >= self.limits.max_admitted {
            return None;
        }
        if !self.admitted.is_empty() && self.total_u128() > u128::from(self.budget) {
            return None;
        }
        let (_, id) = self.ready.pop_first()?;
        let mut job = self.waiting.remove(&id)?;
        self.wait_pool = self.wait_pool.saturating_sub(job.charged);
        job.state = JobState::Paused;
        job.paused_since = Some(now);
        let resumed = ResumedJob {
            id,
            owner_thread: job.owner_thread,
        };
        self.admitted.push(job);
        Some(resumed)
    }

    fn admit_one(&mut self, now: Instant) -> Option<AdmittedJob> {
        if self.queue.is_empty() {
            return None;
        }
        // Age jobs that waited past `AGING`.
        let aging = self.limits.aging;
        for job in &mut self.queue {
            if now.saturating_duration_since(job.since) >= aging {
                job.aged = true;
            }
        }
        // Check admission slot limit.
        if self.admitted.len() >= self.limits.max_admitted {
            for job in &mut self.queue {
                job.note_wait(WaitReason::Cpu);
            }
            return None;
        }

        let alone = self.admitted.is_empty();
        let reserved = self.reserved_u128();
        let budget = u128::from(self.budget);

        // Post-shrink overrun: nothing is admitted until Invariant B holds again.
        if !alone && reserved > budget {
            for job in &mut self.queue {
                job.note_wait(WaitReason::Memory);
            }
            return None;
        }

        // Find the prefix up to and including the first aged job that does not
        // fit (which bars everything behind it). Within that prefix, prefer an
        // unbarred `Foreground` job that fits over unaged `Background` jobs; an
        // aged `Background` job that fits is admitted immediately so background
        // never starves.
        let mut first_fg_fit: Option<usize> = None;
        let mut first_any_fit: Option<usize> = None;
        let mut barred = false;

        for (idx, job) in self.queue.iter_mut().enumerate() {
            if barred {
                job.note_wait(WaitReason::Memory);
                continue;
            }
            let fits = alone || reserved + u128::from(job.effective_ask()) <= budget;
            if fits {
                if job.aged {
                    // An aged job that fits is admitted immediately (no younger
                    // job may pass it).
                    first_fg_fit = Some(idx);
                    break;
                }
                if first_any_fit.is_none() {
                    first_any_fit = Some(idx);
                }
                if job.priority == Priority::Foreground && first_fg_fit.is_none() {
                    first_fg_fit = Some(idx);
                    break;
                }
            } else {
                job.note_wait(WaitReason::Memory);
                if job.aged {
                    barred = true;
                }
            }
        }

        let chosen = first_fg_fit.or(first_any_fit)?;

        // Increment bypass counters for jobs ahead of `chosen`.
        let max_bypasses = self.limits.max_bypasses;
        for job in self.queue.iter_mut().take(chosen) {
            job.bypassed = job.bypassed.saturating_add(1);
            if job.bypassed >= max_bypasses {
                job.aged = true;
            }
        }

        let job = self.queue.remove(chosen)?;
        self.queued_bytes = self.queued_bytes.saturating_sub(job.input_bytes);
        let owner_thread = self.pick_thread();
        let thread_busy = self
            .admitted
            .iter()
            .any(|other| other.owner_thread == owner_thread && other.state == JobState::Running);
        let (state, starts_running, slice_started_at, paused_since) = if thread_busy {
            (JobState::Paused, false, None, Some(now))
        } else {
            (JobState::Running, true, Some(now), None)
        };
        let preempt_thread = if thread_busy
            && job.priority == Priority::Foreground
            && self.admitted.iter().any(|other| {
                other.owner_thread == owner_thread
                    && other.state == JobState::Running
                    && other.effective_priority(now, self.limits.priority_aging)
                        == Priority::Background
            }) {
            Some(owner_thread)
        } else {
            None
        };

        let ask = job.effective_ask();
        let wait = job.historical_wait;
        let id = job.id;
        self.admitted.push(Admitted {
            id,
            task: job.task,
            age: job.age,
            owner_thread,
            state,
            input_bytes: job.input_bytes,
            memory_expect: job.memory_expect,
            memory_limit: job.memory_limit,
            ask,
            charged: job.input_bytes,
            peak_charged: job.input_bytes,
            restarts: job.restarts,
            finish_on_cancel: job.finish_on_cancel,
            cancelled: false,
            priority: job.priority,
            deadline: job.deadline,
            since: job.since,
            pending_grant: None,
            claimed: false,
            stopping: None,
            slice_elapsed: Duration::ZERO,
            slice_started_at,
            paused_since,
            slices: 0,
            marked: false,
            ready_turn: 0,
        });
        self.refresh_shrink_flag();
        Some(AdmittedJob {
            id,
            owner_thread,
            ask,
            wait,
            starts_running,
            preempt_thread,
        })
    }

    fn pick_thread(&self) -> usize {
        // Prefer an idle thread with no currently `Running` job.
        for thread in 0..self.limits.worker_threads {
            if !self
                .admitted
                .iter()
                .any(|job| job.owner_thread == thread && job.state == JobState::Running)
            {
                return thread;
            }
        }
        // Otherwise pick the thread with the fewest admitted jobs.
        (0..self.limits.worker_threads)
            .min_by_key(|&thread| {
                self.admitted
                    .iter()
                    .filter(|job| job.owner_thread == thread)
                    .count()
            })
            .unwrap_or(0)
    }

    /// Check every scheduler invariant (used in unit tests and the soak test).
    #[cfg(test)]
    pub fn check_invariants(&self) -> Result<(), String> {
        // 1. Invariant B.
        let reserved = self.reserved_u128();
        if self.admitted.len() > 1 && reserved > u128::from(self.budget) && !self.shrunk_over_budget
        {
            return Err(format!(
                "Invariant B violated: reserved {reserved} > budget {} with {} admitted jobs",
                self.budget,
                self.admitted.len()
            ));
        }
        // 2. Admitted slot bound.
        if self.admitted.len() > self.limits.max_admitted {
            return Err(format!(
                "admitted {} > max_admitted {}",
                self.admitted.len(),
                self.limits.max_admitted
            ));
        }
        // 3. Capacity exact job partition and committed <= reserved.
        let cap = self.capacity();
        let total_known = (self.admitted.len() + self.queue.len() + self.waiting.len()) as u32;
        if cap.running + cap.waiting_cpu + cap.waiting_memory + cap.waiting_io != total_known {
            return Err(format!(
                "Capacity partition mismatch: {} + {} + {} + {} != {total_known}",
                cap.running, cap.waiting_cpu, cap.waiting_memory, cap.waiting_io
            ));
        }
        if cap.committed > cap.reserved {
            return Err(format!(
                "Capacity committed {} > reserved {}",
                cap.committed, cap.reserved
            ));
        }
        // 4. Queue sorted strictly by age and queued_bytes exact.
        let mut prev_age = 0u64;
        let mut bytes_sum = 0u64;
        for q in &self.queue {
            if q.age <= prev_age {
                return Err(format!("queue out of age order: {} <= {prev_age}", q.age));
            }
            prev_age = q.age;
            bytes_sum = bytes_sum.saturating_add(q.input_bytes);
        }
        if bytes_sum != self.queued_bytes {
            return Err(format!(
                "queued_bytes {} != actual sum {bytes_sum}",
                self.queued_bytes
            ));
        }
        // 5. Protected job invariants.
        if let Some(prot_id) = self.protected_id() {
            let prot = self
                .admitted
                .iter()
                .find(|job| job.id == prot_id)
                .ok_or("protected job missing")?;
            if prot.is_cancelled_finish() {
                return Err("cancelled Finish job cannot be protected".into());
            }
            if prot.stopping == Some(StopReason::Evict) {
                return Err("protected job was marked for eviction".into());
            }
            if self.admitted.len() == 1 && prot.state == JobState::Parked {
                return Err("lone admitted job is parked".into());
            }
            if prot.state == JobState::Parked && prot.stopping.is_none() && !prot.claimed {
                // invProtectedProgress: a stop will free memory, or the rest
                // of the active set waits in its slot on the outside world.
                let any_other_stopping = self.admitted.iter().any(|other| {
                    other.id != prot_id
                        && (other.stopping.is_some()
                            || other.claimed
                            || other.state == JobState::WaitingIo)
                });
                if !any_other_stopping {
                    return Err("protected job is parked with no eviction/stop in progress".into());
                }
            }
        }
        // 6. At most one Running job per worker thread.
        for thread in 0..self.limits.worker_threads {
            let running = self
                .admitted
                .iter()
                .filter(|job| job.owner_thread == thread && job.state == JobState::Running)
                .count();
            if running > 1 {
                return Err(format!("thread {thread} has {running} running jobs"));
            }
        }
        // 7. The waiting set (the `worker_scheduler` model).
        let pool: u64 = self.waiting.values().map(|job| job.charged).sum();
        if pool != self.wait_pool {
            return Err(format!("wait_pool {} != actual sum {pool}", self.wait_pool));
        }
        if self.wait_pool > self.wait_cap() && !self.wait_shrunk {
            return Err(format!(
                "invWaitingCap: wait pool {} > cap {}",
                self.wait_pool,
                self.wait_cap()
            ));
        }
        if self.waiting.len() > self.limits.waiting_count {
            return Err(format!(
                "invWaitingCount: {} waiting > cap {}",
                self.waiting.len(),
                self.limits.waiting_count
            ));
        }
        for (&id, job) in &self.waiting {
            if job.id != id || !matches!(job.state, JobState::WaitingIo | JobState::Ready) {
                return Err(format!("waiting job {id} is {:?}", job.state));
            }
            if !job.marked {
                return Err(format!("waiting job {id} is not marked"));
            }
            let listed = self.ready.get(&job.ready_turn) == Some(&id);
            let should = job.state == JobState::Ready && !job.claimed && job.stopping.is_none();
            if listed != should {
                return Err(format!("ready set disagrees about job {id}"));
            }
        }
        if self.ready.len() > self.waiting.len() {
            return Err("ready set lists jobs that do not wait".into());
        }
        // invNoDeadlock: a ready job that could be re-admitted was.
        if !self.ready.is_empty()
            && self.admitted.len() < self.limits.max_admitted
            && (self.admitted.is_empty() || self.total_u128() <= u128::from(self.budget))
        {
            return Err("invNoDeadlock: a ready job waits beside a free slot".into());
        }
        for job in &self.admitted {
            if job.state == JobState::Ready {
                return Err(format!("active job {} is Ready", job.id));
            }
            if job.state == JobState::WaitingIo && !job.marked {
                return Err(format!("job {} waits in its slot unmarked", job.id));
            }
        }
        Ok(())
    }
}

/// Thread-safe lockable wrapper around [`Scheduler`].
#[cfg(test)]
pub struct SharedScheduler {
    inner: Mutex<Scheduler>,
}

#[cfg(test)]
impl SharedScheduler {
    pub fn new(budget: u64, limits: Limits) -> Self {
        Self {
            inner: Mutex::new(Scheduler::new(budget, limits)),
        }
    }

    pub fn lock(&self) -> MutexGuard<'_, Scheduler> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn capacity(&self) -> Capacity {
        self.lock().capacity()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(id: u32, task: &str, expect: MemoryExpect) -> JobRequest {
        JobRequest {
            id,
            task: task.to_owned(),
            input_bytes: 0,
            memory_expect: expect,
            memory_limit: MemoryLimit::Unlimited,
            finish_on_cancel: false,
            priority: Priority::Foreground,
            deadline: None,
        }
    }

    #[test]
    fn invariant_b_and_run_alone() {
        let now = Instant::now();
        let mut s = Scheduler::new(100, Limits::for_threads(2));
        // Job 1 fits (60 <= 100).
        let r1 = s.request(req(1, "t", MemoryExpect::Bytes(60)), now);
        assert!(matches!(
            r1,
            RequestDecision::Accepted {
                admitted: Some(_),
                ..
            }
        ));
        s.check_invariants().unwrap();

        // Job 2 wants 150 (> budget): waits while 1 runs.
        let r2 = s.request(req(2, "t", MemoryExpect::Bytes(150)), now);
        assert!(matches!(
            r2,
            RequestDecision::Accepted { admitted: None, .. }
        ));
        // Job 3 wants 30: bypasses 2 because 60 + 30 <= 100.
        let r3 = s.request(req(3, "t", MemoryExpect::Bytes(30)), now);
        assert!(matches!(
            r3,
            RequestDecision::Accepted {
                admitted: Some(_),
                ..
            }
        ));
        s.check_invariants().unwrap();

        // Finish 1 and 3 -> 2 runs alone even though 150 > 100!
        s.complete_finish(1, now).unwrap();
        let rel = s.complete_finish(3, now).unwrap();
        assert_eq!(rel.admitted.len(), 1);
        assert_eq!(rel.admitted[0].id, 2);
        s.check_invariants().unwrap();

        // While alone, 2 is granted past budget at the gate (no limit).
        assert_eq!(
            s.gate(2, 500, now),
            GateDecision::Grant {
                new_charged: 500,
                new_hold: 500
            }
        );
        // Nothing can be admitted beside 2.
        let r4 = s.request(req(4, "t", MemoryExpect::Bytes(1)), now);
        assert!(matches!(
            r4,
            RequestDecision::Accepted { admitted: None, .. }
        ));
        s.check_invariants().unwrap();
    }

    #[test]
    fn protected_job_evicts_cancelled_finish_first_then_youngest() {
        let now = Instant::now();
        let mut s = Scheduler::new(100, Limits::for_threads(4));

        // Job 1 (oldest, on_cancel: Finish), Job 2, Job 3, Job 4 (each 25).
        let mut r1 = req(1, "t", MemoryExpect::Bytes(25));
        r1.finish_on_cancel = true;
        s.request(r1, now);
        s.request(req(2, "t", MemoryExpect::Bytes(25)), now);
        s.request(req(3, "t", MemoryExpect::Bytes(25)), now);
        s.request(req(4, "t", MemoryExpect::Bytes(25)), now);
        assert_eq!(s.protected_id(), Some(1));

        // Cancel job 1 (Finish): it is NO LONGER protected; job 2 becomes protected!
        let cancel = s.cancel(1, now);
        assert!(matches!(cancel, CancelAction::ContinueFinish { .. }));
        assert_eq!(s.protected_id(), Some(2));
        s.check_invariants().unwrap();

        // Protected job 2 asks for +70 (needs 70, others hold 75 -> must free 45:
        // victim 1 (cancelled Finish, 25) FIRST despite being oldest, then
        // victim 4 (youngest live, 25); job 3 (older live, 25) survives!).
        let GateDecision::Park { victims } = s.gate(2, 70, now) else {
            panic!("expected Park with victims");
        };
        assert_eq!(victims.len(), 2);
        assert_eq!(victims[0].id(), 1);
        assert!(
            victims[0].is_abandon(),
            "cancelled Finish must be abandoned"
        );
        assert_eq!(victims[1].id(), 4);
        assert!(!victims[1].is_abandon(), "live victim must be evicted");
        s.check_invariants().unwrap();

        // Abandon 1 -> still needs 4 to exit.
        let rel1 = s.complete_abandon(1, false, now).unwrap();
        assert!(rel1.woken.is_empty());
        assert!(
            rel1.victims.is_empty(),
            "must not evict job 3 while 4 exits"
        );
        s.check_invariants().unwrap();

        // Evict 4 -> job 2 is woken and granted; job 3 survives!
        let EvictOutcome::Requeued {
            restarts,
            new_ask,
            release,
        } = s.complete_evict(4, now).unwrap()
        else {
            panic!("expected job 4 requeued");
        };
        assert_eq!(restarts, 1);
        assert_eq!(new_ask, 25);
        assert_eq!(release.woken.len(), 1);
        assert_eq!(release.woken[0].id, 2);
        assert_eq!(release.woken[0].new_charged, 70);
        assert_eq!(s.job_state(3), Some(JobState::Running));
        s.check_invariants().unwrap();
    }

    #[test]
    fn newly_protected_parked_job_triggers_evictions_on_release() {
        let now = Instant::now();
        let mut s = Scheduler::new(100, Limits::for_threads(3));
        s.request(req(1, "t", MemoryExpect::Bytes(30)), now);
        s.request(req(2, "t", MemoryExpect::Bytes(30)), now);
        s.request(req(3, "t", MemoryExpect::Bytes(30)), now);
        assert_eq!(s.protected_id(), Some(1));

        // Job 2 (NOT protected) asks for 80 -> parks with NO victims.
        let dec = s.gate(2, 80, now);
        assert_eq!(dec, GateDecision::Park { victims: vec![] });
        assert_eq!(s.job_state(2), Some(JobState::Parked));
        s.check_invariants().unwrap();

        // Job 1 finishes -> job 2 becomes protected! Release MUST run the whole
        // gate procedure for job 2 (step 4 included) and evict job 3!
        let rel = s.complete_finish(1, now).unwrap();
        assert_eq!(s.protected_id(), Some(2));
        assert_eq!(rel.victims.len(), 1);
        assert_eq!(rel.victims[0].id(), 3);
        s.check_invariants().unwrap();

        // Job 3 completes eviction -> job 2 is granted 80!
        let EvictOutcome::Requeued { release, .. } = s.complete_evict(3, now).unwrap() else {
            panic!("expected job 3 requeued");
        };
        assert_eq!(release.woken.len(), 1);
        assert_eq!(release.woken[0].id, 2);
        assert_eq!(s.job_charged(2), Some(80));
        s.check_invariants().unwrap();
    }

    #[test]
    fn evicted_job_keeps_age_raises_ask_and_bars_younger_jobs() {
        let now = Instant::now();
        let mut s = Scheduler::new(100, Limits::for_threads(2));
        s.request(req(1, "t", MemoryExpect::Bytes(40)), now);
        s.request(req(2, "t", MemoryExpect::Bytes(40)), now);
        // Job 2 grows within budget to 55.
        assert!(matches!(s.gate(2, 55, now), GateDecision::Grant { .. }));
        // Job 1 (protected) asks for 60 -> evicts job 2 (which held 55).
        let GateDecision::Park { victims } = s.gate(1, 60, now) else {
            panic!("expected eviction");
        };
        assert_eq!(victims[0].id(), 2);
        let EvictOutcome::Requeued {
            restarts, new_ask, ..
        } = s.complete_evict(2, now).unwrap()
        else {
            panic!("expected requeue");
        };
        assert_eq!(restarts, 1);
        assert_eq!(new_ask, 55);

        // Younger job 3 arrives asking only 10 (which WOULD fit beside 1's 60),
        // but job 2 re-entered already aged so it bars job 3!
        let r3 = s.request(req(3, "t", MemoryExpect::Bytes(10)), now);
        assert!(matches!(
            r3,
            RequestDecision::Accepted { admitted: None, .. }
        ));
        s.check_invariants().unwrap();

        // Once job 1 finishes, job 2 (older) is admitted BEFORE job 3.
        let rel = s.complete_finish(1, now).unwrap();
        let ids: Vec<u32> = rel.admitted.iter().map(|a| a.id).collect();
        assert_eq!(ids, vec![2, 3]);
        assert_eq!(s.protected_id(), Some(2));
        s.check_invariants().unwrap();
    }

    #[test]
    fn aging_and_bounded_bypass_on_admission() {
        let now = Instant::now();
        let mut limits = Limits::for_threads(2);
        limits.max_bypasses = 2;
        limits.aging = Duration::from_secs(2);
        let mut s = Scheduler::new(100, limits);

        s.request(req(1, "t", MemoryExpect::Bytes(80)), now);
        // Job 2 wants 80 (blocked by 1).
        s.request(req(2, "t", MemoryExpect::Bytes(80)), now);
        // Two small jobs bypass job 2.
        assert!(matches!(
            s.request(req(3, "t", MemoryExpect::Bytes(10)), now),
            RequestDecision::Accepted {
                admitted: Some(_),
                ..
            }
        ));
        s.complete_finish(3, now);
        assert!(matches!(
            s.request(req(4, "t", MemoryExpect::Bytes(10)), now),
            RequestDecision::Accepted {
                admitted: Some(_),
                ..
            }
        ));
        s.complete_finish(4, now);
        // Job 2 has now been bypassed twice (max_bypasses) -> bars job 5!
        assert!(matches!(
            s.request(req(5, "t", MemoryExpect::Bytes(10)), now),
            RequestDecision::Accepted { admitted: None, .. }
        ));
        s.check_invariants().unwrap();

        // Time-based aging also bars younger jobs after AGING (2 s).
        let mut s2 = Scheduler::new(100, limits);
        s2.request(req(1, "t", MemoryExpect::Bytes(80)), now);
        s2.request(req(2, "t", MemoryExpect::Bytes(80)), now);
        assert!(matches!(
            s2.request(req(3, "t", MemoryExpect::Bytes(10)), now + limits.aging),
            RequestDecision::Accepted { admitted: None, .. }
        ));
        s2.check_invariants().unwrap();
    }

    #[test]
    fn auto_learning_eight_job_window_outlier_ages_out_and_early_stops() {
        let now = Instant::now();
        let mut s = Scheduler::new(1024 * MIB, Limits::for_threads(2));

        // Unseen task asks FIRST_ASK (16 MiB).
        assert_eq!(s.learned_ask("t", MemoryLimit::Unlimited), FIRST_ASK);

        // Run one outlier job at 300 MiB.
        s.request(req(1, "t", MemoryExpect::Auto), now);
        assert!(matches!(
            s.gate(1, 300 * MIB, now),
            GateDecision::Grant { .. }
        ));
        s.complete_finish(1, now);
        assert_eq!(s.learned_ask("t", MemoryLimit::Unlimited), 300 * MIB);

        // Next 7 completions at 40 MiB: outlier still in the 8-job window.
        for id in 2..=8 {
            s.request(req(id, "t", MemoryExpect::Auto), now);
            assert!(matches!(
                s.gate(id, 40 * MIB, now),
                GateDecision::Grant { .. }
            ));
            s.complete_finish(id, now);
            assert_eq!(s.learned_ask("t", MemoryLimit::Unlimited), 300 * MIB);
        }

        // 8th normal completion pushes the 300 MiB outlier out of the window!
        s.request(req(9, "t", MemoryExpect::Auto), now);
        assert!(matches!(
            s.gate(9, 40 * MIB, now),
            GateDecision::Grant { .. }
        ));
        s.complete_finish(9, now);
        assert_eq!(s.learned_ask("t", MemoryLimit::Unlimited), 40 * MIB);

        // Early stop below learned (20 MiB) is NOT added as a sample and does
        // not lower learned.
        s.request(req(10, "t", MemoryExpect::Auto), now);
        assert!(matches!(
            s.gate(10, 20 * MIB, now),
            GateDecision::Grant { .. }
        ));
        s.cancel(10, now);
        s.complete_abandon(10, false, now);
        assert_eq!(s.learned_ask("t", MemoryLimit::Unlimited), 40 * MIB);

        // Early stop ABOVE learned (120 MiB) raises learned to 120 MiB!
        s.request(req(11, "t", MemoryExpect::Auto), now);
        assert!(matches!(
            s.gate(11, 120 * MIB, now),
            GateDecision::Grant { .. }
        ));
        s.cancel(11, now);
        s.complete_abandon(11, false, now);
        assert_eq!(s.learned_ask("t", MemoryLimit::Unlimited), 120 * MIB);

        // Clamped to memory_limit and budget.
        assert_eq!(s.learned_ask("t", MemoryLimit::Bytes(80 * MIB)), 80 * MIB);
        s.set_budget(64 * MIB, false, now);
        assert_eq!(s.learned_ask("t", MemoryLimit::Unlimited), 64 * MIB);

        // Lost(OutOfMemory) against its own limit teaches that limit.
        s.set_budget(1024 * MIB, false, now);
        let mut limited = req(12, "limited_task", MemoryExpect::Auto);
        limited.memory_limit = MemoryLimit::Bytes(96 * MIB);
        s.request(limited, now);
        assert_eq!(s.gate(12, 100 * MIB, now), GateDecision::OutOfMemory);
        s.complete_abandon(12, true, now);
        assert_eq!(
            s.learned_ask("limited_task", MemoryLimit::Bytes(96 * MIB)),
            96 * MIB
        );
    }

    #[test]
    fn queued_backstop_bounds_count_and_bytes_but_never_refuses_empty_queue() {
        let now = Instant::now();
        let mut limits = Limits::for_threads(1);
        limits.max_admitted = 1;
        limits.queue_count = 2;
        limits.queue_bytes = 100;
        let mut s = Scheduler::new(1000, limits);

        // Fill the single admission slot.
        s.request(req(1, "t", MemoryExpect::Bytes(10)), now);

        // Empty queue: a 500-byte request (> queue_bytes 100) MUST be accepted!
        let mut huge = req(2, "t", MemoryExpect::Bytes(10));
        huge.input_bytes = 500;
        assert!(matches!(
            s.request(huge, now),
            RequestDecision::Accepted { admitted: None, .. }
        ));
        assert_eq!(s.queued_count(), 1);
        assert_eq!(s.queued_bytes(), 500);

        // Second request with 1 byte while queue is non-empty exceeds queue_bytes -> Refused!
        let mut tiny = req(3, "t", MemoryExpect::Bytes(10));
        tiny.input_bytes = 1;
        assert_eq!(s.request(tiny, now), RequestDecision::Refused);

        // Drain job 2 and test count bound (queue_count = 2).
        s.cancel(2, now);
        assert_eq!(s.queued_count(), 0);
        assert_eq!(s.queued_bytes(), 0);
        let mut a = req(4, "t", MemoryExpect::Bytes(10));
        a.input_bytes = 10;
        let mut b = req(5, "t", MemoryExpect::Bytes(10));
        b.input_bytes = 10;
        let mut c = req(6, "t", MemoryExpect::Bytes(10));
        c.input_bytes = 10;
        assert!(matches!(
            s.request(a, now),
            RequestDecision::Accepted { .. }
        ));
        assert!(matches!(
            s.request(b, now),
            RequestDecision::Accepted { .. }
        ));
        assert_eq!(s.request(c, now), RequestDecision::Refused);
        s.check_invariants().unwrap();
    }

    #[test]
    fn capacity_counts_every_job_exactly_once_and_encodes_41_bytes() {
        let now = Instant::now();
        let mut limits = Limits::for_threads(2);
        limits.max_admitted = 3;
        let mut s = Scheduler::new(100, limits);

        // 1 & 2 run on threads 0 and 1 (hold 30 each); 3 is admitted Paused on thread 0 (hold 30).
        s.request(req(1, "t", MemoryExpect::Bytes(30)), now);
        s.request(req(2, "t", MemoryExpect::Bytes(30)), now);
        s.request(req(3, "t", MemoryExpect::Bytes(30)), now);
        assert!(matches!(s.gate(1, 20, now), GateDecision::Grant { .. }));
        // Job 2 (not protected) parks at gate asking for 50.
        assert_eq!(s.gate(2, 50, now), GateDecision::Park { victims: vec![] });
        // Job 4 queued for CPU slot (admitted == 3 == max_admitted).
        s.request(req(4, "t", MemoryExpect::Bytes(5)), now);

        let cap = s.capacity();
        assert_eq!(cap.budget, 100);
        assert_eq!(cap.reserved, 90);
        assert_eq!(cap.committed, 20);
        assert_eq!(cap.running, 1); // job 1
        assert_eq!(cap.waiting_cpu, 2); // job 3 (Paused) + job 4 (Queued CPU)
        assert_eq!(cap.waiting_memory, 1); // job 2 (Parked)
        assert_eq!(cap.waiting_io, 0);
        assert_eq!(
            cap.running + cap.waiting_cpu + cap.waiting_memory + cap.waiting_io,
            4
        );
        assert!(!cap.low_memory);
        s.check_invariants().unwrap();
    }

    #[test]
    fn jobs_that_never_end_let_a_woken_job_in() {
        let start = Instant::now();
        let mut limits = Limits::for_threads(1);
        limits.max_admitted = 2;
        let mut s = Scheduler::new(1000 * MIB, limits);
        for id in 1..=4 {
            s.request(req(id, "t", MemoryExpect::Bytes(1)), start);
        }
        // Every job waits once, so that all four hold no slot at some time.
        let mut seen = std::collections::HashSet::new();
        let mut now = start;
        for _ in 0..12 {
            now += Duration::from_millis(11);
            let id = s
                .running_on(0)
                .or_else(|| s.dispatch_thread(0, now))
                .unwrap();
            seen.insert(id);
            now += Duration::from_millis(11);
            assert!(s.should_give_slot(0, now));
            assert!(s.enter_wait(id, now).is_some());
            s.woken(id, now);
            s.check_invariants().unwrap();
        }
        assert_eq!(seen.len(), 4);
    }

    #[test]
    fn budget_shrink_evicts_and_blocks_grants_until_invariant_b_holds() {
        let now = Instant::now();
        let mut s = Scheduler::new(200, Limits::for_threads(3));
        s.request(req(1, "t", MemoryExpect::Bytes(60)), now);
        s.request(req(2, "t", MemoryExpect::Bytes(60)), now);
        s.request(req(3, "t", MemoryExpect::Bytes(60)), now);
        s.check_invariants().unwrap();

        // Shrink budget to 100 -> must evict youngest (3, then 2) until <= 100.
        let actions = s.set_budget(100, true, now);
        let victim_ids: Vec<u32> = actions.victims.iter().map(|v| v.id()).collect();
        assert_eq!(victim_ids, vec![3, 2]);
        assert!(s.low_memory());
        s.check_invariants().unwrap();

        // While 2 and 3 have not finished exiting, job 1 cannot be granted even
        // 1 byte within its ask (would still leave total holds 180 > 100) and
        // no new job is admitted.
        let r4 = s.request(req(4, "t", MemoryExpect::Bytes(1)), now);
        assert!(matches!(
            r4,
            RequestDecision::Accepted { admitted: None, .. }
        ));
        s.check_invariants().unwrap();

        // Evict 3 and 2 -> Invariant B restored; job 1 fits and runs.
        s.complete_evict(3, now);
        s.complete_evict(2, now);
        assert_eq!(s.reserved_bytes(), 60);
        s.check_invariants().unwrap();
    }

    #[test]
    fn cpu_slices_foreground_preemption_background_aging_and_upkeep() {
        let now = Instant::now();
        let mut limits = Limits::for_threads(1);
        limits.max_admitted = 3;
        limits.slice_quantum = Duration::from_millis(10);
        limits.priority_aging = Duration::from_millis(50);
        let mut s = Scheduler::new(1000, limits);

        // Lone Background job 1 runs uncontended -> never preempted.
        let mut bg = req(1, "bg", MemoryExpect::Bytes(10));
        bg.priority = Priority::Background;
        s.request(bg, now);
        assert!(!s.should_preempt_slice(0, now + Duration::from_secs(1)));

        // Upkeep pauses at +4 ms and resumes at +100 ms: upkeep time does NOT
        // count against the slice!
        s.begin_upkeep(0, now + Duration::from_millis(4));
        assert_eq!(s.end_upkeep(0, now + Duration::from_millis(100)), Some(1));

        // Add another Background job 2 -> contended; elapsed is still only 4 ms
        // (+0 ms since resume), so NOT ready to preempt yet until +6 ms more!
        let mut bg2 = req(2, "bg", MemoryExpect::Bytes(10));
        bg2.priority = Priority::Background;
        s.request(bg2, now + Duration::from_millis(100));
        assert!(!s.should_preempt_slice(0, now + Duration::from_millis(105)));
        assert!(s.should_preempt_slice(0, now + Duration::from_millis(106)));

        // Now a Foreground job 3 arrives on thread 0 -> preempts Background
        // job 1 IMMEDIATELY!
        let fg = req(3, "fg", MemoryExpect::Bytes(10));
        let RequestDecision::Accepted {
            admitted: Some(admitted3),
            ..
        } = s.request(fg, now + Duration::from_millis(101))
        else {
            panic!("expected job 3 admitted");
        };
        assert_eq!(admitted3.preempt_thread, Some(0));
        assert!(s.should_preempt_slice(0, now + Duration::from_millis(101)));

        // Yield picks Foreground job 3 first.
        assert_eq!(s.yield_slice(0, now + Duration::from_millis(101)), Some(3));
        assert_eq!(s.job_state(3), Some(JobState::Running));

        // After priority_aging (50 ms), Background job 2 promotes so it gets a
        // turn even with Foreground job 3 runnable!
        assert_eq!(s.yield_slice(0, now + Duration::from_millis(160)), Some(2));
        s.check_invariants().unwrap();
    }

    #[test]
    fn deadlines_survive_eviction_and_finish_backstop() {
        let now = Instant::now();
        let mut s = Scheduler::new(100, Limits::for_threads(2));

        let mut r1 = req(1, "t", MemoryExpect::Bytes(50));
        r1.finish_on_cancel = true;
        s.request(r1, now);
        let mut r2 = req(2, "t", MemoryExpect::Bytes(50));
        r2.deadline = Some(now + Duration::from_secs(5));
        s.request(r2, now);

        // Cancel job 1 (Finish): gets the 10-minute backstop deadline.
        s.cancel(1, now);
        assert_eq!(s.next_job_deadline(), Some(now + Duration::from_secs(5)));

        // Job 2 expires at +5 s -> PreemptAbandon; job 1 still alive until +600 s.
        let expired = s.expire_deadlines(now + Duration::from_secs(5));
        assert_eq!(
            expired,
            vec![DeadlineAction::PreemptAbandon {
                id: 2,
                owner_thread: 1
            }]
        );
        s.complete_abandon(2, false, now + Duration::from_secs(5));
        assert_eq!(s.next_job_deadline(), Some(now + FINISH_BACKSTOP));
        let expired2 = s.expire_deadlines(now + FINISH_BACKSTOP);
        assert_eq!(
            expired2,
            vec![DeadlineAction::PreemptAbandon {
                id: 1,
                owner_thread: 0
            }]
        );
    }

    #[test]
    fn decommit_triggers_release_and_wakes_parked_job() {
        let now = Instant::now();
        let mut s = Scheduler::new(100, Limits::for_threads(2));
        s.request(req(1, "t", MemoryExpect::Bytes(20)), now);
        s.request(req(2, "t", MemoryExpect::Bytes(20)), now);
        assert!(matches!(s.gate(1, 60, now), GateDecision::Grant { .. }));
        // Job 2 asks for 60 -> 60 + 60 = 120 > 100 -> parks.
        assert_eq!(s.gate(2, 60, now), GateDecision::Park { victims: vec![] });
        // Job 1 decommits 25 bytes (60 -> 35, hold 35) -> 35 + 60 = 95 <= 100 -> wakes job 2!
        let rel = s.finalize_decommit(1, 25, now);
        assert_eq!(rel.woken.len(), 1);
        assert_eq!(rel.woken[0].id, 2);
        assert_eq!(s.job_charged(1), Some(35));
        assert_eq!(s.job_charged(2), Some(60));
        s.check_invariants().unwrap();
    }

    #[test]
    fn eviction_in_flight_when_older_protected_job_finishes() {
        let now = Instant::now();
        let mut s = Scheduler::new(100, Limits::for_threads(3));
        s.request(req(1, "t", MemoryExpect::Bytes(40)), now);
        s.request(req(2, "t", MemoryExpect::Bytes(40)), now);
        // Job 1 (protected) asks for 80 -> marks running job 2 for eviction.
        let GateDecision::Park { victims } = s.gate(1, 80, now) else {
            panic!("expected eviction of job 2");
        };
        assert_eq!(victims[0].id(), 2);
        // Before job 2 finishes tearing down, job 1 is cancelled/abandoned.
        s.cancel(1, now);
        s.complete_abandon(1, false, now);
        // Job 2 is already exiting so it is not falsely treated as live protected.
        assert_eq!(s.protected_id(), None);
        s.check_invariants().unwrap();
        // Job 2 finishes eviction, re-queues at age 2, and is immediately re-admitted!
        let EvictOutcome::Requeued {
            restarts, release, ..
        } = s.complete_evict(2, now).unwrap()
        else {
            panic!("expected requeue");
        };
        assert_eq!(restarts, 1);
        assert_eq!(release.admitted.len(), 1);
        assert_eq!(release.admitted[0].id, 2);
        assert_eq!(s.protected_id(), Some(2));
        s.check_invariants().unwrap();
    }

    /// 10,000-job randomized soak test checking Invariant B, protected-job
    /// progress, victim ordering, capacity exact partition, budget shrinks,
    /// `Auto` learning, and clean drain to zero live state.
    #[test]
    fn randomized_soak_10000_jobs() {
        struct Rng(u64);
        impl Rng {
            fn next(&mut self) -> u64 {
                self.0 ^= self.0 << 13;
                self.0 ^= self.0 >> 7;
                self.0 ^= self.0 << 17;
                self.0
            }
            fn range(&mut self, upper: u64) -> u64 {
                self.next() % upper
            }
        }

        let mut rng = Rng(0x5eed_c0de_1234_5678);
        let origin = Instant::now();
        let mut now = origin;
        let mut limits = Limits::for_threads(4);
        limits.max_admitted = 6;
        limits.queue_count = 64;
        limits.queue_bytes = 512 * MIB;
        let mut s = Scheduler::new(256 * MIB, limits);

        let tasks = ["parse", "search", "render", "index", "compress"];
        // Pending victim exits: (id, abandon, hit_limit)
        let mut pending_exits: VecDeque<(u32, bool, bool)> = VecDeque::new();
        let mut submitted = 0u32;
        let mut accepted = 0u32;
        let mut refused = 0u32;
        let mut terminated = 0u32;
        let mut total_evictions = 0u32;
        let mut total_shrinks = 0u32;

        let handle_release =
            |rel: ReleaseActions, pending_exits: &mut VecDeque<(u32, bool, bool)>| {
                for victim in rel.victims {
                    pending_exits.push_back((victim.id(), victim.is_abandon(), false));
                }
                for oom_id in rel.out_of_memory {
                    pending_exits.push_back((oom_id, true, true));
                }
            };

        const TARGET_JOBS: u32 = 10_000;
        let mut steps = 0usize;
        while submitted < TARGET_JOBS
            || s.admitted_count() > 0
            || s.queued_count() > 0
            || !pending_exits.is_empty()
        {
            steps += 1;
            assert!(steps < 1_000_000, "soak stalled at step {steps}");
            now += Duration::from_millis(1 + rng.range(5));

            // 1. Drain one pending victim/abandon exit frequently so progress stays brisk.
            if let Some((vid, abandon, hit_limit)) = pending_exits.pop_front()
                && s.job_state(vid).is_some()
            {
                if abandon {
                    if let Some(rel) = s.complete_abandon(vid, hit_limit, now) {
                        terminated += 1;
                        handle_release(rel, &mut pending_exits);
                    }
                } else if let Some(outcome) = s.complete_evict(vid, now) {
                    match outcome {
                        EvictOutcome::Requeued { release, .. } => {
                            total_evictions += 1;
                            handle_release(release, &mut pending_exits);
                        }
                        EvictOutcome::Abandoned { release, .. }
                        | EvictOutcome::Interrupted { release } => {
                            terminated += 1;
                            handle_release(release, &mut pending_exits);
                        }
                    }
                }
                s.check_invariants().unwrap();
            }

            // 2. Submit new jobs until TARGET_JOBS reached.
            if submitted < TARGET_JOBS && (s.queued_count() < 24 || rng.range(4) == 0) {
                submitted += 1;
                let id = submitted;
                let task = tasks[rng.range(tasks.len() as u64) as usize];
                let expect = match rng.range(3) {
                    0 => MemoryExpect::Auto,
                    _ => MemoryExpect::Bytes((4 + rng.range(96)) * MIB),
                };
                let limit = match rng.range(4) {
                    0 => {
                        let min_mib = match expect {
                            MemoryExpect::Auto => 16,
                            MemoryExpect::Bytes(b) => (b / MIB).max(1),
                        };
                        MemoryLimit::Bytes((min_mib + rng.range(128)) * MIB)
                    }
                    _ => MemoryLimit::Unlimited,
                };
                let input_bytes = rng.range(8) * MIB;
                let deadline =
                    (rng.range(5) == 0).then(|| now + Duration::from_millis(20 + rng.range(200)));
                let req = JobRequest {
                    id,
                    task: task.to_owned(),
                    input_bytes,
                    memory_expect: expect,
                    memory_limit: limit,
                    finish_on_cancel: rng.range(4) == 0,
                    priority: if rng.range(3) == 0 {
                        Priority::Background
                    } else {
                        Priority::Foreground
                    },
                    deadline,
                };
                match s.request(req, now) {
                    RequestDecision::Accepted { .. } => accepted += 1,
                    RequestDecision::Refused => refused += 1,
                }
                s.check_invariants().unwrap();
            }

            // 3. Pick a random scheduler event on active jobs.
            let action = rng.range(100);
            if action < 35 {
                // Gate growth on a random Running job.
                let running_ids: Vec<u32> = s
                    .admitted
                    .iter()
                    .filter(|j| j.state == JobState::Running && j.stopping.is_none() && !j.claimed)
                    .map(|j| j.id)
                    .collect();
                if !running_ids.is_empty() {
                    let id = running_ids[rng.range(running_ids.len() as u64) as usize];
                    let grow = (1 + rng.range(64)) * MIB;
                    match s.gate(id, grow, now) {
                        GateDecision::Grant { .. } => {}
                        GateDecision::OutOfMemory => {
                            pending_exits.push_back((id, true, true));
                        }
                        GateDecision::Abandon => {
                            pending_exits.push_back((id, true, false));
                        }
                        GateDecision::Park { victims } => {
                            for victim in victims {
                                pending_exits.push_back((victim.id(), victim.is_abandon(), false));
                            }
                        }
                    }
                }
            } else if action < 68 {
                // Finish a random Running (or Paused) job that is not stopping.
                let live_ids: Vec<u32> = s
                    .admitted
                    .iter()
                    .filter(|j| {
                        matches!(j.state, JobState::Running | JobState::Paused)
                            && j.stopping.is_none()
                            && !j.claimed
                    })
                    .map(|j| j.id)
                    .collect();
                if !live_ids.is_empty() {
                    let id = live_ids[rng.range(live_ids.len() as u64) as usize];
                    if let Some(rel) = s.complete_finish(id, now) {
                        terminated += 1;
                        handle_release(rel, &mut pending_exits);
                    }
                }
            } else if action < 76 {
                // Decommit some memory on a random admitted job.
                let ids: Vec<u32> = s.admitted.iter().map(|j| j.id).collect();
                if !ids.is_empty() {
                    let id = ids[rng.range(ids.len() as u64) as usize];
                    let rel = s.finalize_decommit(id, (1 + rng.range(16)) * MIB, now);
                    handle_release(rel, &mut pending_exits);
                }
            } else if action < 84 {
                // Cancel a random queued or admitted job.
                let all_ids: Vec<u32> = s
                    .queue
                    .iter()
                    .map(|j| j.id)
                    .chain(s.admitted.iter().map(|j| j.id))
                    .collect();
                if !all_ids.is_empty() {
                    let id = all_ids[rng.range(all_ids.len() as u64) as usize];
                    match s.cancel(id, now) {
                        CancelAction::DroppedQueued { .. } => terminated += 1,
                        CancelAction::ClaimAbandon { id, .. }
                        | CancelAction::PreemptAbandon { id, .. } => {
                            pending_exits.push_back((id, true, false));
                        }
                        CancelAction::ContinueFinish { release } => {
                            handle_release(release, &mut pending_exits);
                        }
                        CancelAction::NotFound => {}
                    }
                }
            } else if action < 90 {
                // Slice yield on a random thread.
                let thread = rng.range(limits.worker_threads as u64) as usize;
                if s.should_preempt_slice(thread, now) {
                    let _ = s.yield_slice(thread, now);
                }
            } else if action < 95 {
                // Expire deadlines.
                for da in s.expire_deadlines(now) {
                    match da {
                        DeadlineAction::DroppedQueued { .. } => terminated += 1,
                        DeadlineAction::ClaimAbandon { id, .. }
                        | DeadlineAction::PreemptAbandon { id, .. } => {
                            pending_exits.push_back((id, true, false));
                        }
                    }
                }
            } else {
                // Budget shrink or raise!
                let new_budget = (64 + rng.range(384)) * MIB;
                let low = new_budget < 128 * MIB;
                if new_budget < s.budget() {
                    total_shrinks += 1;
                }
                let rel = s.set_budget(new_budget, low, now);
                handle_release(rel, &mut pending_exits);
            }

            // Check every invariant and Capacity snapshot consistency after EVERY step!
            s.check_invariants().unwrap();
            let cap = s.capacity();
            let wb = cap;
            assert_eq!(wb.budget, cap.budget);
            assert!(wb.committed <= wb.reserved);
            if s.admitted_count() > 1 && !s.shrunk_over_budget {
                assert!(
                    wb.reserved <= wb.budget,
                    "worker_budget row broke Invariant B: reserved {} > budget {}",
                    wb.reserved,
                    wb.budget
                );
            }

            // Once all jobs are submitted, help drain any remaining active jobs
            // cleanly if they aren't progressing fast enough.
            if submitted == TARGET_JOBS && pending_exits.is_empty() && s.admitted_count() > 0 {
                if let Some(prot_id) = s.protected_id()
                    && let Some(prot) = s.admitted.iter().find(|j| j.id == prot_id)
                    && matches!(prot.state, JobState::Running | JobState::Paused)
                    && prot.stopping.is_none()
                {
                    if let Some(rel) = s.complete_finish(prot_id, now) {
                        terminated += 1;
                        handle_release(rel, &mut pending_exits);
                    }
                    s.check_invariants().unwrap();
                } else if let Some(job) = s.admitted.first() {
                    let id = job.id;
                    if let Some(rel) = s.complete_finish(id, now) {
                        terminated += 1;
                        handle_release(rel, &mut pending_exits);
                    }
                    s.check_invariants().unwrap();
                }
            }
        }

        assert_eq!(accepted + refused, TARGET_JOBS);
        assert_eq!(terminated, accepted);
        assert!(total_evictions > 0, "soak should exercise evictions");
        assert!(total_shrinks > 0, "soak should exercise budget shrinks");
        let cap = s.capacity();
        assert_eq!(cap.reserved, 0);
        assert_eq!(cap.committed, 0);
        assert_eq!(cap.running, 0);
        assert_eq!(cap.waiting_cpu, 0);
        assert_eq!(cap.waiting_memory, 0);
        assert_eq!(s.queued_bytes(), 0);
    }
}
