//! Property test: the latch and the deadline heap, driven with the action
//! names of the `host_reactor` model and checked against its invariants.
//! The job side the model reduces to phases
//! (`Running`, `Yielded`, `Waiting`, `Ready`, `Stopped`) is played here.

#![cfg(not(loom))]

use proptest::prelude::*;
use roc_gui_reactor::deadline::{DeadlineHeap, Due};
use roc_gui_reactor::latch::{Fire, Latch, ParkCas};
use roc_gui_reactor::time::{Deadline, Nanos};
use roc_gui_reactor::wait::{AttemptKey, FireCause, LatchState, WaitToken, WakeCause};

const ATTEMPTS: usize = 2;
const SEQ_MAX: u32 = 3;
const CLOCK_MAX: u64 = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum JobPhase {
    Running,
    Yielded,
    Waiting,
    Ready,
    Stopped,
}

#[derive(Clone, Debug)]
enum Action {
    Register { a: usize, deadline: Option<u64> },
    ParkYield { a: usize },
    ParkCas { a: usize },
    Wake { a: usize, seq: u32 },
    HandOff { a: usize },
    Resume { a: usize },
    Tick,
    DeadlineFire,
    Stop { a: usize },
}

fn action() -> impl Strategy<Value = Action> {
    let a = 0..ATTEMPTS;
    prop_oneof![
        (a.clone(), prop::option::of(1u64..3))
            .prop_map(|(a, deadline)| Action::Register { a, deadline }),
        a.clone().prop_map(|a| Action::ParkYield { a }),
        a.clone().prop_map(|a| Action::ParkCas { a }),
        (a.clone(), 1..=SEQ_MAX).prop_map(|(a, seq)| Action::Wake { a, seq }),
        a.clone().prop_map(|a| Action::HandOff { a }),
        a.clone().prop_map(|a| Action::Resume { a }),
        Just(Action::Tick),
        Just(Action::DeadlineFire),
        a.prop_map(|a| Action::Stop { a }),
    ]
}

struct World {
    latch: Vec<Latch>,
    phase: Vec<JobPhase>,
    seq: Vec<u32>,
    has_deadline: Vec<bool>,
    fires: Vec<u32>,
    hand_off_owed: Vec<bool>,
    resumed_with: Vec<Option<FireCause>>,
    heap: DeadlineHeap,
    clock: u64,
}

fn token(a: usize, seq: u32) -> WaitToken {
    WaitToken {
        attempt: AttemptKey(a as u64),
        seq,
    }
}

impl World {
    fn new() -> Self {
        Self {
            latch: (0..ATTEMPTS).map(|_| Latch::new()).collect(),
            phase: vec![JobPhase::Running; ATTEMPTS],
            seq: vec![0; ATTEMPTS],
            has_deadline: vec![false; ATTEMPTS],
            fires: vec![0; ATTEMPTS],
            hand_off_owed: vec![false; ATTEMPTS],
            resumed_with: vec![None; ATTEMPTS],
            heap: DeadlineHeap::new(),
            clock: 0,
        }
    }

    fn outstanding(&self, a: usize) -> bool {
        matches!(
            self.latch[a].state().1,
            Some(LatchState::Armed | LatchState::Parked)
        )
    }

    /// A fire from a waker: the outcome must agree with the model's `wake`
    /// and `deadlineFire`.
    fn fired(&mut self, a: usize, seq: u32, outcome: Fire) {
        match outcome {
            Fire::Delivered { was_parked } => {
                assert_eq!(seq, self.seq[a], "a stale token fired a latch");
                self.fires[a] += 1;
                if was_parked {
                    assert_eq!(self.phase[a], JobPhase::Waiting);
                    self.hand_off_owed[a] = true;
                }
            }
            Fire::AlreadyFired | Fire::Stale => {}
        }
    }

    fn step(&mut self, action: &Action) {
        match *action {
            Action::Register { a, deadline } => {
                if self.phase[a] != JobPhase::Running || self.latch[a].state().1.is_some() {
                    return;
                }
                if self.seq[a] >= SEQ_MAX {
                    return;
                }
                let seq = self.seq[a] + 1;
                self.latch[a].arm(seq).expect("an idle latch arms");
                self.seq[a] = seq;
                self.fires[a] = 0;
                self.has_deadline[a] = deadline.is_some();
                if let Some(delta) = deadline {
                    self.heap.push(
                        Deadline(Nanos(self.clock + delta)),
                        Due::Wait(token(a, seq)),
                    );
                }
            }
            Action::ParkYield { a } => {
                if self.phase[a] == JobPhase::Running && self.latch[a].state().1.is_some() {
                    self.phase[a] = JobPhase::Yielded;
                }
            }
            Action::ParkCas { a } => {
                if self.phase[a] != JobPhase::Yielded {
                    return;
                }
                match self.latch[a].try_park(self.seq[a]) {
                    ParkCas::Parked => self.phase[a] = JobPhase::Waiting,
                    ParkCas::AlreadyFired(FireCause::Stop) => self.phase[a] = JobPhase::Stopped,
                    ParkCas::AlreadyFired(cause) => {
                        assert_eq!(self.latch[a].consume(self.seq[a]), Some(cause));
                        self.resumed_with[a] = Some(cause);
                        self.phase[a] = JobPhase::Running;
                    }
                }
            }
            Action::Wake { a, seq } => {
                let outcome = self.latch[a].fire(seq, FireCause::Wake(WakeCause::Ready));
                self.fired(a, seq, outcome);
            }
            Action::HandOff { a } => {
                if !self.hand_off_owed[a] {
                    return;
                }
                self.hand_off_owed[a] = false;
                if self.phase[a] == JobPhase::Waiting {
                    self.phase[a] = JobPhase::Ready;
                }
            }
            Action::Resume { a } => {
                if self.phase[a] != JobPhase::Ready {
                    return;
                }
                let cause = self.latch[a]
                    .consume(self.seq[a])
                    .expect("a ready job resumes only with a fire (invNoLostWake)");
                assert_ne!(cause, FireCause::Stop);
                self.resumed_with[a] = Some(cause);
                self.phase[a] = JobPhase::Running;
            }
            Action::Tick => {
                if self.clock < CLOCK_MAX {
                    self.clock += 1;
                }
            }
            Action::DeadlineFire => {
                for due in self.heap.pop_due(Deadline(Nanos(self.clock))) {
                    let Due::Wait(t) = due else { continue };
                    let a = t.attempt.0 as usize;
                    let outcome = self.latch[a].fire(t.seq, FireCause::Wake(WakeCause::Deadline));
                    self.fired(a, t.seq, outcome);
                }
            }
            Action::Stop { a } => {
                if self.phase[a] == JobPhase::Stopped {
                    return;
                }
                let outcome = self.latch[a].fire_stop();
                if let Fire::Delivered { .. } = outcome {
                    self.fires[a] += 1;
                }
                let fired = matches!(outcome, Fire::Delivered { .. });
                if !(self.phase[a] == JobPhase::Yielded && fired) {
                    self.phase[a] = JobPhase::Stopped;
                }
            }
        }
    }

    /// The model's invariants.
    fn check(&self) {
        for a in 0..ATTEMPTS {
            let (_, state) = self.latch[a].state();
            // invNoLostWake
            if self.phase[a] == JobPhase::Waiting {
                assert!(
                    state == Some(LatchState::Parked)
                        || (self.hand_off_owed[a]
                            && state != Some(LatchState::Fired(FireCause::Stop))),
                    "attempt {a} waits with latch {state:?} and no hand-off owed"
                );
            }
            if state == Some(LatchState::Parked) {
                assert_eq!(self.phase[a], JobPhase::Waiting);
            }
            if self.phase[a] == JobPhase::Ready {
                assert!(matches!(state, Some(LatchState::Fired(FireCause::Wake(_)))));
            }
            // invOneFirePerRegistration
            assert!(self.fires[a] <= 1, "attempt {a} fired twice");
            if self.outstanding(a) {
                assert_eq!(self.fires[a], 0);
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 512,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn the_latch_holds_the_models_invariants(actions in prop::collection::vec(action(), 1..80)) {
        let mut world = World::new();
        for action in &actions {
            world.step(action);
            world.check();
        }
        // invDeadlineHeapConsistent: an outstanding registration with a
        // deadline still has its entry, so it can always fire.
        let due = world.heap.pop_due(Deadline(Nanos(u64::MAX)));
        for a in 0..ATTEMPTS {
            if world.outstanding(a) && world.has_deadline[a] {
                prop_assert!(due.contains(&Due::Wait(token(a, world.seq[a]))));
            }
        }
    }
}
