//! Counts of what the workers did, each made where the work happens.

use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug, Default)]
pub struct Counter(AtomicU64);

impl Counter {
    pub const fn new() -> Self {
        Self(AtomicU64::new(0))
    }

    pub fn add(&self, count: u64) {
        self.0.fetch_add(count, Ordering::Relaxed);
    }

    pub fn get(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }

    pub(crate) fn at_least(&self, value: u64) {
        self.0.fetch_max(value, Ordering::Relaxed);
    }
}

macro_rules! counters {
    ($($(#[$doc:meta])* $name:ident,)*) => {
        #[derive(Debug, Default)]
        pub struct Counters {
            $($(#[$doc])* pub $name: Counter,)*
        }

        impl Counters {
            const fn new() -> Self {
                Self { $($name: Counter::new(),)* }
            }

            /// Every counter with its name.
            pub fn all(&self) -> Vec<(&'static str, u64)> {
                vec![$((stringify!($name), self.$name.get()),)*]
            }
        }
    };
}

counters! {
    /// Jobs that were asked for.
    asked,
    /// Jobs that were given a stack.
    started,
    /// Jobs whose Roc code returned.
    returned,
    /// Jobs that ended with a fault.
    faulted,
    /// Jobs that a cancel, a timeout or a quit ended.
    stopped,
    /// Times that a job left its thread to wait.
    parked,
    /// The most jobs that waited at once.
    most_parked,
    /// Times that a job gave way because its slice was over.
    slices,
    /// Those of `slices` in the middle of Roc's code.
    preempted,
    /// Threads that run jobs, wait for them or do their blocking calls.
    threads,
    /// Stacks that were reserved. Ended jobs leave theirs to later ones.
    stacks,
    /// Allocations and frees of jobs. A free counts whoever made it.
    allocations,
    frees,
    /// Those of `frees` that a job left behind, freed when it ended.
    swept,
}

impl Counters {
    /// Jobs that were asked for and have not ended.
    pub fn open(&self) -> u64 {
        // The ends are read first, so that a job which ends meanwhile counts.
        let ended = self.returned.get() + self.faulted.get() + self.stopped.get();
        self.asked.get() - ended
    }

    /// Allocations of jobs that nobody has freed.
    pub fn allocations_open(&self) -> u64 {
        let frees = self.frees.get();
        self.allocations.get() - frees
    }
}

/// The process's own counts.
pub static COUNTERS: Counters = Counters::new();
