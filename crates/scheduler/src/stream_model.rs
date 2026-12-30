//! Property test: a stream's delivery queue driven with the action names of
//! the `stream_delivery` model. The producer side
//! is a job that emits numbered updates and waits when told; the page side
//! takes. After every step it checks `Delivery::check_invariants` (which
//! holds invBounded) and, here, the invariants that need the history:
//! invInOrder, invNoneLost (with `Keep::All`), invNoLostWake and
//! invNothingAfterClose.

use proptest::prelude::*;

use crate::stream::*;

#[derive(Clone, Debug)]
enum Action {
    /// The job emits its next update, of `len` bytes.
    Emit { len: usize },
    /// The job, holding an update, arms its latch.
    Arm,
    /// The page's pump takes.
    Take,
    /// The job's latch fires: it resumes.
    Fire,
    /// The page disposes the site.
    Close,
}

fn action() -> impl Strategy<Value = Action> {
    prop_oneof![
        4 => (1usize..=6).prop_map(|len| Action::Emit { len }),
        2 => Just(Action::Arm),
        3 => Just(Action::Take),
        2 => Just(Action::Fire),
        1 => Just(Action::Close),
    ]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Job {
    Running,
    /// Its update is held; it has not armed yet.
    Holding,
    /// Parked on its latch.
    Sleeping,
    /// Its latch fired before it slept, or while it slept.
    Woken,
    /// Stopped by the page's close.
    Stopped,
}

struct World {
    d: Delivery,
    keep: Keep,
    job: Job,
    next: u8,
    /// The latch has a fire owed: `take` said wake, or `arm` said wake.
    fire_owed: bool,
    delivered: Vec<u8>,
    closed: bool,
}

impl World {
    fn new(keep: Keep) -> Self {
        Self {
            d: Delivery::new(
                keep,
                Limits {
                    updates: 3,
                    bytes: 10,
                },
            ),
            keep,
            job: Job::Running,
            next: 0,
            fire_owed: false,
            delivered: Vec::new(),
            closed: false,
        }
    }

    fn step(&mut self, action: &Action) {
        match *action {
            Action::Emit { len } if self.job == Job::Running && !self.closed => {
                let mut update = vec![self.next; len];
                update[0] = self.next;
                match self.d.emit(update) {
                    Emit::Queued | Emit::Replaced => self.next += 1,
                    Emit::Held => {
                        self.next += 1;
                        self.job = Job::Holding;
                    }
                    Emit::TooLarge | Emit::Closed => panic!("unexpected refusal"),
                }
            }
            Action::Arm if self.job == Job::Holding => match self.d.arm() {
                Arm::Sleep => self.job = Job::Sleeping,
                Arm::Wake => {
                    self.fire_owed = true;
                    self.job = Job::Sleeping;
                }
            },
            Action::Fire if self.job == Job::Sleeping && self.fire_owed => {
                self.fire_owed = false;
                self.job = Job::Woken;
            }
            Action::Take if !self.closed => {
                let taken = self.d.take();
                if taken.wake {
                    assert!(!self.fire_owed, "invOneWakePerWait: a second wake");
                    self.fire_owed = true;
                }
                self.delivered
                    .extend(taken.updates.iter().map(|update| update[0]));
            }
            Action::Close if !self.closed => {
                self.d.close();
                self.closed = true;
                self.job = Job::Stopped;
            }
            _ => {}
        }
        if self.job == Job::Woken {
            self.job = Job::Running;
        }
    }

    fn check(&self) {
        self.d.check_invariants().unwrap();
        // invInOrder: updates reach the page in the order they were emitted.
        assert!(
            self.delivered.windows(2).all(|w| w[0] < w[1]),
            "out of order: {:?}",
            self.delivered
        );
        // invNoneLost: keeping every update, none is skipped.
        if self.keep == Keep::All {
            assert!(
                self.delivered
                    .iter()
                    .copied()
                    .eq(0..self.delivered.len() as u8),
                "lost an update: {:?}",
                self.delivered
            );
        }
        // invNoLostWake: a sleeping job whose update was let in has a fire owed.
        if self.job == Job::Sleeping && self.d.producer() == Producer::Running {
            assert!(self.fire_owed, "lost wake");
        }
        // invNothingAfterClose.
        if self.closed {
            assert!(self.d.quiet());
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn every_update_arrives_in_order_and_no_wake_is_lost(
        keep in prop_oneof![Just(Keep::All), Just(Keep::Latest)],
        actions in prop::collection::vec(action(), 1..80),
    ) {
        let mut world = World::new(keep);
        for action in &actions {
            world.step(action);
            world.check();
        }
    }
}

/// The model's `pacedUpdatesThenEndTest`: three updates, each taken alone,
/// arrive in order.
#[test]
fn paced_updates_then_end() {
    let mut world = World::new(Keep::All);
    for _ in 0..3 {
        world.step(&Action::Emit { len: 1 });
        world.step(&Action::Take);
        world.check();
    }
    assert_eq!(world.delivered, vec![0, 1, 2]);
    world.step(&Action::Take);
    assert!(world.d.quiet());
}

/// The model's `slowPageMakesProducerWaitTest`.
#[test]
fn a_slow_page_makes_the_producer_wait() {
    let mut world = World::new(Keep::All);
    for _ in 0..4 {
        world.step(&Action::Emit { len: 1 });
    }
    assert_eq!(world.job, Job::Holding);
    world.step(&Action::Arm);
    assert_eq!(world.job, Job::Sleeping);
    world.step(&Action::Take);
    assert!(!world.fire_owed);
    world.step(&Action::Take);
    assert!(world.fire_owed);
    world.step(&Action::Fire);
    assert_eq!(world.job, Job::Running);
    world.check();
}
