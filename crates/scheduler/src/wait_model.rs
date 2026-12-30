//! Property test: the scheduler driven with the action names of
//! the `worker_scheduler` model. After every step
//! it checks `Scheduler::check_invariants` (which holds invBudget,
//! invWaitingCap, invSlots, invWaitingCount, invProtectedProgress,
//! invReadyFifo's set and invNoDeadlock) and, here, the invariants that
//! need the history: invMarkedNeverRequeued, invNoWaiterStoppedForMemory
//! and invEvictionPrefersRerunnable.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use proptest::prelude::*;

use crate::scheduler::*;

const MIN_BUDGET: u64 = 64 * MIB;

const JOBS: u32 = 8;
const THREADS: usize = 2;

#[derive(Clone, Debug)]
enum Action {
    Submit { j: u32, ask_mib: u32, finish: bool },
    Gate { j: u32, mib: u32 },
    MarkRun { j: u32 },
    EnterWait { j: u32 },
    Woken { j: u32 },
    Finish { j: u32 },
    Cancel { j: u32 },
    Timeout { j: u32 },
    SetBudget { mib: u32 },
    Reaped,
    Slice { thread: usize },
}

fn action() -> impl Strategy<Value = Action> {
    let j = 1..=JOBS;
    prop_oneof![
        3 => (j.clone(), prop::sample::select(vec![0u32, 4, 16, 40]), any::<bool>())
            .prop_map(|(j, ask_mib, finish)| Action::Submit { j, ask_mib, finish }),
        3 => (j.clone(), prop::sample::select(vec![4u32, 16, 48])).prop_map(|(j, mib)| Action::Gate { j, mib }),
        2 => j.clone().prop_map(|j| Action::MarkRun { j }),
        4 => j.clone().prop_map(|j| Action::EnterWait { j }),
        4 => j.clone().prop_map(|j| Action::Woken { j }),
        2 => j.clone().prop_map(|j| Action::Finish { j }),
        1 => j.clone().prop_map(|j| Action::Cancel { j }),
        1 => j.prop_map(|j| Action::Timeout { j }),
        1 => prop::sample::select(vec![64u32, 96, 128, 256]).prop_map(|mib| Action::SetBudget { mib }),
        3 => Just(Action::Reaped),
        1 => (0..THREADS).prop_map(|thread| Action::Slice { thread }),
    ]
}

struct World {
    s: Scheduler,
    now: Instant,
    /// Jobs the scheduler has asked to stop: `true` to abandon.
    stopping: HashMap<u32, bool>,
    /// Jobs that ran a waiting effect in their current attempt.
    marked: HashSet<u32>,
    submitted: HashSet<u32>,
}

const MIB: u64 = 1024 * 1024;

impl World {
    fn new() -> Self {
        let mut limits = Limits::for_threads(THREADS);
        limits.max_admitted = 3;
        limits.waiting_count = 3;
        limits.queue_count = 8;
        Self {
            s: Scheduler::new(128 * MIB, limits),
            now: Instant::now(),
            stopping: HashMap::new(),
            marked: HashSet::new(),
            submitted: HashSet::new(),
        }
    }

    fn victims(&mut self, victims: Vec<EvictVictim>) {
        for victim in victims {
            let (id, abandon) = match victim {
                EvictVictim::Claim { id, abandon, .. }
                | EvictVictim::Preempt { id, abandon, .. } => (id, abandon),
            };
            // invNoWaiterStoppedForMemory
            let state = self.s.job_state(id);
            assert!(
                !matches!(state, Some(JobState::WaitingIo | JobState::Ready)),
                "waiter {id} chosen as a memory victim"
            );
            self.stopping.insert(id, abandon);
        }
    }

    fn release(&mut self, release: ReleaseActions) {
        self.victims(release.victims);
        for id in release.out_of_memory {
            self.stopping.insert(id, true);
        }
    }

    fn state(&self, j: u32) -> Option<JobState> {
        self.s.job_state(j)
    }

    fn live(&self, j: u32) -> bool {
        !self.stopping.contains_key(&j)
    }

    fn step(&mut self, action: &Action) {
        self.now += Duration::from_millis(1);
        let now = self.now;
        match *action {
            Action::Submit { j, ask_mib, finish } => {
                if self.submitted.contains(&j) {
                    return;
                }
                let req = JobRequest {
                    id: j,
                    task: format!("t{}", j % 3),
                    input_bytes: MIB,
                    memory_expect: MemoryExpect::from_mib(ask_mib),
                    memory_limit: MemoryLimit::Unlimited,
                    finish_on_cancel: finish,
                    priority: Priority::Foreground,
                    deadline: Some(now + Duration::from_millis(200)),
                };
                if let RequestDecision::Accepted { .. } = self.s.request(req, now) {
                    self.submitted.insert(j);
                }
            }
            Action::Gate { j, mib } => {
                if self.state(j) != Some(JobState::Running) || !self.live(j) {
                    return;
                }
                match self.s.gate(j, u64::from(mib) * MIB, now) {
                    GateDecision::Park { victims } => self.victims(victims),
                    GateDecision::OutOfMemory | GateDecision::Abandon => {
                        self.stopping.insert(j, true);
                    }
                    GateDecision::Grant { .. } => {}
                }
            }
            Action::MarkRun { j } => {
                if self.state(j) == Some(JobState::Running) && self.live(j) {
                    self.s.mark_run(j);
                    self.marked.insert(j);
                }
            }
            Action::EnterWait { j } => {
                if self.state(j) != Some(JobState::Running) || !self.live(j) {
                    return;
                }
                self.s.mark_run(j);
                self.marked.insert(j);
                if let Some(
                    WaitPlacement::Detached { release } | WaitPlacement::InSlot { release },
                ) = self.s.enter_wait(j, now)
                {
                    self.release(release);
                }
            }
            Action::Woken { j } => match self.s.woken(j, now) {
                WokenWait::Resume(_, release) | WokenWait::Ready(release) => self.release(release),
                WokenWait::NotWaiting => {}
            },
            Action::Finish { j } => {
                if self.state(j) != Some(JobState::Running) || !self.live(j) {
                    return;
                }
                if let Some(release) = self.s.complete_finish(j, now) {
                    self.release(release);
                }
                self.submitted.remove(&j);
                self.marked.remove(&j);
            }
            Action::Cancel { j } => match self.s.cancel(j, now) {
                CancelAction::ClaimAbandon { id, .. } | CancelAction::PreemptAbandon { id, .. } => {
                    self.stopping.insert(id, true);
                }
                CancelAction::DroppedQueued { id } => {
                    self.submitted.remove(&id);
                }
                CancelAction::ContinueFinish { release } => self.release(release),
                CancelAction::NotFound => {}
            },
            Action::Timeout { j } => {
                let _ = j;
                self.now += Duration::from_millis(50);
                for action in self.s.expire_deadlines(self.now) {
                    match action {
                        DeadlineAction::DroppedQueued { id } => {
                            self.submitted.remove(&id);
                        }
                        DeadlineAction::ClaimAbandon { id, .. }
                        | DeadlineAction::PreemptAbandon { id, .. } => {
                            self.stopping.insert(id, true);
                        }
                    }
                }
            }
            Action::SetBudget { mib } => {
                let release = self.s.set_budget(u64::from(mib) * MIB, false, now);
                self.release(release);
            }
            Action::Reaped => {
                let Some((&id, &abandon)) = self.stopping.iter().min_by_key(|(id, _)| **id) else {
                    return;
                };
                self.stopping.remove(&id);
                if abandon {
                    if let Some(release) = self.s.complete_abandon(id, false, now) {
                        self.release(release);
                    }
                    self.submitted.remove(&id);
                    self.marked.remove(&id);
                    return;
                }
                let marked = self.marked.remove(&id);
                match self.s.complete_evict(id, now) {
                    Some(EvictOutcome::Requeued { release, .. }) => {
                        // invMarkedNeverRequeued
                        assert!(!marked, "marked job {id} requeued");
                        self.release(release);
                    }
                    Some(EvictOutcome::Interrupted { release }) => {
                        assert!(marked, "unmarked job {id} interrupted");
                        self.submitted.remove(&id);
                        self.release(release);
                    }
                    Some(EvictOutcome::Abandoned { release, .. }) => {
                        self.submitted.remove(&id);
                        self.release(release);
                    }
                    None => {}
                }
            }
            Action::Slice { thread } => {
                let _ = self.s.yield_slice(thread, now);
            }
        }
    }

    fn check(&self) {
        self.s.check_invariants().unwrap();
        for &j in &self.marked {
            assert_ne!(
                self.state(j),
                Some(JobState::Queued),
                "marked job {j} queued"
            );
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 768,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn the_scheduler_holds_the_models_invariants(actions in prop::collection::vec(action(), 1..120)) {
        let mut world = World::new();
        for action in &actions {
            world.step(action);
            world.check();
        }
    }
}

/// W5 trace 1 (`smallWaitersAtMinimumBudgetTest`): at the minimum budget,
/// waiters fill the waiting cap, a further waiter waits in its slot, and a
/// fresh 16 MiB job is still admitted.
#[test]
fn small_waiters_at_minimum_budget() {
    let now = Instant::now();
    let mut limits = Limits::for_threads(4);
    limits.max_admitted = 4;
    let mut s = Scheduler::new(MIN_BUDGET, limits);
    let request = |id: u32| JobRequest {
        id,
        task: "w".into(),
        input_bytes: MIB,
        memory_expect: MemoryExpect::from_mib(16),
        memory_limit: MemoryLimit::Unlimited,
        finish_on_cancel: false,
        priority: Priority::Foreground,
        deadline: None,
    };
    for id in 1..=3 {
        assert!(matches!(
            s.request(request(id), now),
            RequestDecision::Accepted {
                admitted: Some(_),
                ..
            }
        ));
        if let GateDecision::Park { .. } = s.gate(id, 15 * MIB, now) {
            panic!("job {id} parked");
        }
        s.mark_run(id);
    }
    // Two 16 MiB waiters fill the 32 MiB waiting cap; the third waits in
    // its slot.
    assert!(matches!(
        s.enter_wait(1, now),
        Some(WaitPlacement::Detached { .. })
    ));
    assert!(matches!(
        s.enter_wait(2, now),
        Some(WaitPlacement::Detached { .. })
    ));
    assert!(matches!(
        s.enter_wait(3, now),
        Some(WaitPlacement::InSlot { .. })
    ));
    s.check_invariants().unwrap();
    // 32 MiB waiting and 16 MiB in a slot leave room for a fresh 16 MiB.
    let RequestDecision::Accepted { admitted, .. } = s.request(request(4), now) else {
        panic!("refused");
    };
    assert!(
        admitted.is_some(),
        "the fresh job was not admitted beside the waiters"
    );
    s.check_invariants().unwrap();
    // The in-slot waiter wakes and resumes on its own thread.
    let WokenWait::Resume(job, _) = s.woken(3, now) else {
        panic!("in-slot waiter did not resume");
    };
    assert_eq!(job.id, 3);
    s.check_invariants().unwrap();
}

/// W5 trace 2 (`largeCpuJobBesideWaitersTest`): a large CPU job runs alone
/// beside waiters, and a woken waiter is not re-admitted while the overrun
/// lasts; it is once the large job finishes.
#[test]
fn large_cpu_job_beside_waiters() {
    let now = Instant::now();
    let mut s = Scheduler::new(MIN_BUDGET, Limits::for_threads(2));
    let request = |id: u32, mib: u32| JobRequest {
        id,
        task: format!("t{id}"),
        input_bytes: MIB,
        memory_expect: MemoryExpect::from_mib(mib),
        memory_limit: MemoryLimit::Unlimited,
        finish_on_cancel: false,
        priority: Priority::Foreground,
        deadline: None,
    };
    s.request(request(1, 16), now);
    s.request(request(2, 16), now);
    for id in [1, 2] {
        let _ = s.gate(id, 8 * MIB, now);
        s.mark_run(id);
        assert!(matches!(
            s.enter_wait(id, now),
            Some(WaitPlacement::Detached { .. })
        ));
    }
    // A 60 MiB job: only waiters exist, so it is admitted alone.
    let RequestDecision::Accepted {
        admitted: Some(_), ..
    } = s.request(request(3, 60), now)
    else {
        panic!("the large job did not run alone");
    };
    s.check_invariants().unwrap();
    assert!(matches!(s.woken(1, now), WokenWait::Ready(_)));
    s.check_invariants().unwrap();
    let release = s.complete_finish(3, now).unwrap();
    assert_eq!(
        release.resumed.iter().map(|r| r.id).collect::<Vec<_>>(),
        vec![1]
    );
    s.check_invariants().unwrap();
}

/// A marked victim ends `Interrupted`; an unmarked one is requeued, and is
/// chosen first.
#[test]
fn eviction_prefers_the_rerunnable() {
    let now = Instant::now();
    let mut limits = Limits::for_threads(4);
    limits.max_admitted = 4;
    let mut s = Scheduler::new(MIN_BUDGET, limits);
    let request = |id: u32| JobRequest {
        id,
        task: format!("t{id}"),
        input_bytes: MIB,
        memory_expect: MemoryExpect::from_mib(16),
        memory_limit: MemoryLimit::Unlimited,
        finish_on_cancel: false,
        priority: Priority::Foreground,
        deadline: None,
    };
    for id in 1..=3 {
        s.request(request(id), now);
    }
    // Job 3, the youngest, has waited; job 2 has not. Job 1 is protected and
    // needs 40 MiB more, so one victim is enough: job 2, which can run again.
    s.mark_run(3);
    let GateDecision::Park { victims } = s.gate(1, 40 * MIB, now) else {
        panic!("no park");
    };
    let ids: Vec<u32> = victims
        .iter()
        .map(|v| match *v {
            EvictVictim::Claim { id, .. } | EvictVictim::Preempt { id, .. } => id,
        })
        .collect();
    assert_eq!(ids, vec![2]);
    assert!(matches!(
        s.complete_evict(2, now),
        Some(EvictOutcome::Requeued { .. })
    ));
    s.check_invariants().unwrap();
    // Asking for more still, the marked job goes too, and ends Interrupted.
    let GateDecision::Park { victims } = s.gate(1, 48 * MIB, now) else {
        panic!("no park");
    };
    assert!(matches!(
        victims.as_slice(),
        [EvictVictim::Preempt { id: 3, .. }]
    ));
    assert!(matches!(
        s.complete_evict(3, now),
        Some(EvictOutcome::Interrupted { .. })
    ));
    s.check_invariants().unwrap();
}
