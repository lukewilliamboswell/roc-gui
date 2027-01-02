//! Any steps in any order: the scheduler keeps what it promises after each, and
//! in the end every job has had its turn.

use crate::scheduler::*;
use proptest::prelude::*;
use std::collections::HashSet;
use std::time::{Duration, Instant};

const JOBS: u32 = 10;
const THREADS: usize = 2;

#[derive(Clone, Debug)]
enum Action {
    Request {
        id: u32,
        finishes: bool,
        times_out: bool,
    },
    EnterWait(u32),
    Woken(u32),
    Complete(u32),
    Cancel(u32),
    Stop(u32),
    /// Time passes, and what is due is stopped.
    Expire,
    /// A thread takes a stopped job apart.
    TakeApart,
    Yield(usize),
}

fn action() -> impl Strategy<Value = Action> {
    let id = 1..=JOBS;
    let request = (id.clone(), any::<bool>(), any::<bool>());
    prop_oneof![
        4 => request.prop_map(|(id, finishes, times_out)| Action::Request { id, finishes, times_out }),
        4 => id.clone().prop_map(Action::EnterWait),
        4 => id.clone().prop_map(Action::Woken),
        2 => id.clone().prop_map(Action::Complete),
        1 => id.clone().prop_map(Action::Cancel),
        1 => id.prop_map(Action::Stop),
        1 => Just(Action::Expire),
        3 => Just(Action::TakeApart),
        1 => (0..THREADS).prop_map(Action::Yield),
    ]
}

struct World {
    scheduler: Scheduler,
    now: Instant,
    known: HashSet<u32>,
    /// Those that a thread must take apart.
    stopping: HashSet<u32>,
}

impl World {
    fn new() -> Self {
        let limits = Limits {
            slots: 3,
            waiting_count: 3,
            queue_count: 3,
            ..Limits::for_threads(THREADS)
        };
        Self {
            scheduler: Scheduler::new(limits),
            now: Instant::now(),
            known: HashSet::new(),
            stopping: HashSet::new(),
        }
    }

    fn stopped(&mut self, action: StopAction) {
        let (StopAction::Dropped { id }
        | StopAction::Claim { id, .. }
        | StopAction::Interrupt { id }) = action;
        if matches!(action, StopAction::Dropped { .. }) {
            assert!(self.known.remove(&id));
        } else {
            assert!(self.stopping.insert(id), "job {id} is stopped twice");
        }
    }

    fn placed(&self, placed: &[Placed]) {
        for Placed { id, .. } in placed {
            assert!(self.known.contains(id));
            assert!(!self.stopping.contains(id), "stopped job {id} got a slot");
        }
    }

    fn step(&mut self, action: &Action) {
        self.now += Duration::from_millis(1);
        let now = self.now;
        match *action {
            Action::Request {
                id,
                finishes,
                times_out,
            } => {
                if self.known.contains(&id) {
                    return;
                }
                let request = JobRequest {
                    id,
                    input_bytes: 1,
                    finish_on_cancel: finishes,
                    deadline: times_out.then(|| now + Duration::from_millis(100)),
                };
                if let Some(placed) = self.scheduler.request(request, now) {
                    self.known.insert(id);
                    self.placed(&placed);
                }
            }
            Action::EnterWait(id) => {
                let runs = self.scheduler.runs(id);
                let placed = self.scheduler.enter_wait(id, now);
                assert_eq!(placed.is_some(), runs);
                self.placed(&placed.unwrap_or_default());
            }
            Action::Woken(id) => {
                let placed = self.scheduler.woken(id, now);
                self.placed(&placed);
            }
            Action::Complete(id) => {
                if self.scheduler.runs(id) {
                    self.end(id);
                }
            }
            Action::Cancel(id) | Action::Stop(id) => {
                let action = match action {
                    Action::Cancel(_) => self.scheduler.cancel(id, now),
                    _ => self.scheduler.stop(id, now),
                };
                match action {
                    CancelAction::Nothing => {
                        assert!(!self.known.contains(&id) || self.stopping.contains(&id));
                    }
                    CancelAction::Finishes => assert!(!self.stopping.contains(&id)),
                    CancelAction::Stops(action) => self.stopped(action),
                }
            }
            Action::Expire => {
                self.now += Duration::from_millis(60);
                for action in self.scheduler.expire_deadlines(self.now) {
                    self.stopped(action);
                }
            }
            Action::TakeApart => {
                if let Some(&id) = self.stopping.iter().min() {
                    self.end(id);
                }
            }
            Action::Yield(thread) => {
                self.scheduler.yield_slice(thread, now);
            }
        }
    }

    fn end(&mut self, id: u32) {
        self.stopping.remove(&id);
        self.known.remove(&id);
        let placed = self.scheduler.complete(id, self.now);
        self.placed(&placed);
    }

    fn check(&self) {
        self.scheduler.check();
        assert_eq!(self.scheduler.known(), self.known.len());
    }

    /// Wake and end every job that is left.
    fn drain(&mut self) {
        for id in std::mem::take(&mut self.stopping) {
            self.end(id);
            self.check();
        }
        for id in 1..=JOBS {
            self.step(&Action::Woken(id));
        }
        while !self.known.is_empty() {
            let running = (0..THREADS).find_map(|thread| self.scheduler.running_on(thread));
            self.end(running.expect("jobs are left, and none has a thread"));
            self.check();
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
    fn every_job_gets_its_turn_whatever_happens(
        actions in prop::collection::vec(action(), 1..120),
    ) {
        let mut world = World::new();
        for action in &actions {
            world.step(action);
            world.check();
        }
        world.drain();
    }
}
