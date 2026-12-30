//! The reactor's deadline heap.
//!
//! A min-heap of `(deadline, token)`. The reactor thread takes its wait
//! timeout from [`DeadlineHeap::next`] and, each time it wakes, fires every
//! due token with [`crate::wait::WakeCause::Deadline`]. Entries are not
//! removed when a registration fires early: a popped entry whose latch has
//! already fired, or that names an earlier registration, is stale and its
//! fire changes nothing (one fire per registration makes that safe;
//! the `host_reactor` model, `deadlineFire`). The reaper does remove
//! a stopped attempt's entry ([`DeadlineHeap::cancel`], the model's
//! `deadlineCancel`), so a cancel-heavy load does not hold entries until
//! they fall due. Removal is lazy: a cancelled entry is skipped when it
//! reaches the top, and the heap is rebuilt without them once they are
//! half of it, so it holds at most about twice its live entries.
//!
//! Besides wait deadlines the heap carries timers of the host's own (job
//! deadlines and the budget refresh), so neither depends on the UI pump.

use crate::time::Deadline;
use crate::wait::WaitToken;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashSet};

/// What a deadline entry is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Due {
    /// A wait's own deadline: fire the token's latch.
    Wait(WaitToken),
    /// A timer of the host's (`id` is the host's own number).
    Timer(u64),
}

impl PartialOrd for WaitToken {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for WaitToken {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (self.attempt.0, self.seq).cmp(&(other.attempt.0, other.seq))
    }
}

/// The deadline heap.
#[derive(Debug, Default)]
pub struct DeadlineHeap {
    heap: BinaryHeap<Reverse<(Deadline, Due)>>,
    /// Entries cancelled but still in `heap`.
    cancelled: HashSet<Due>,
}

impl DeadlineHeap {
    /// An empty heap.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add an entry. Returns whether it is now the earliest, so the shell
    /// knows to shorten the reactor's current wait. `due` must not be in
    /// the heap already.
    pub fn push(&mut self, at: Deadline, due: Due) -> bool {
        let earliest = self.next().is_none_or(|next| at < next);
        self.heap.push(Reverse((at, due)));
        earliest
    }

    /// Remove the entry for `due`, which the caller knows is in the heap
    /// and has not been popped: a stopped attempt's wait, whose latch has
    /// fired. Amortised `O(log n)`.
    pub fn cancel(&mut self, due: Due) {
        self.cancelled.insert(due);
        self.drop_cancelled_top();
        if self.cancelled.len() * 2 > self.heap.len() {
            let cancelled = std::mem::take(&mut self.cancelled);
            self.heap
                .retain(|Reverse((_, due))| !cancelled.contains(due));
        }
    }

    /// Pop cancelled entries off the top, so [`DeadlineHeap::next`] is a
    /// live deadline.
    fn drop_cancelled_top(&mut self) {
        while let Some(Reverse((_, due))) = self.heap.peek() {
            if !self.cancelled.remove(due) {
                break;
            }
            self.heap.pop();
        }
    }

    /// The earliest deadline, for the reactor's wait timeout.
    pub fn next(&self) -> Option<Deadline> {
        self.heap.peek().map(|Reverse((at, _))| *at)
    }

    /// Pop every entry due at `now`, earliest first.
    pub fn pop_due(&mut self, now: Deadline) -> Vec<Due> {
        let mut due = Vec::new();
        while let Some(Reverse((at, _))) = self.heap.peek() {
            if *at > now {
                break;
            }
            let Some(Reverse((_, entry))) = self.heap.pop() else {
                break;
            };
            if !self.cancelled.remove(&entry) {
                due.push(entry);
            }
        }
        self.drop_cancelled_top();
        due
    }

    /// Entries held: stale ones included, cancelled ones not.
    pub fn len(&self) -> usize {
        self.heap.len().saturating_sub(self.cancelled.len())
    }

    /// Entries held in memory, cancelled ones not yet dropped included.
    pub fn held(&self) -> usize {
        self.heap.len()
    }

    /// Whether the heap holds no entry.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::Nanos;
    use crate::wait::AttemptKey;

    fn at(ns: u64) -> Deadline {
        Deadline(Nanos(ns))
    }

    fn token(a: u64, seq: u32) -> Due {
        Due::Wait(WaitToken {
            attempt: AttemptKey(a),
            seq,
        })
    }

    #[test]
    fn pops_due_entries_in_order_and_reports_the_earliest() {
        let mut heap = DeadlineHeap::new();
        assert!(heap.push(at(30), token(1, 1)));
        assert!(heap.push(at(10), token(2, 1)));
        assert!(!heap.push(at(20), Due::Timer(7)));
        assert_eq!(heap.next(), Some(at(10)));
        assert_eq!(heap.pop_due(at(5)), vec![]);
        assert_eq!(heap.pop_due(at(20)), vec![token(2, 1), Due::Timer(7)]);
        assert_eq!(heap.next(), Some(at(30)));
        assert_eq!(heap.pop_due(at(100)), vec![token(1, 1)]);
        assert!(heap.is_empty());
    }

    #[test]
    fn a_cancelled_entry_never_pops_and_the_earliest_stays_live() {
        let mut heap = DeadlineHeap::new();
        heap.push(at(10), token(1, 1));
        heap.push(at(20), token(2, 1));
        heap.push(at(30), token(3, 1));
        heap.cancel(token(1, 1));
        assert_eq!(heap.next(), Some(at(20)), "the cancelled top is gone");
        heap.cancel(token(3, 1));
        assert_eq!(heap.len(), 1);
        assert_eq!(heap.pop_due(at(100)), vec![token(2, 1)]);
        assert!(heap.is_empty());
        assert_eq!(heap.held(), 0);
    }

    #[test]
    fn cancelling_most_entries_keeps_the_heap_near_its_live_size() {
        let mut heap = DeadlineHeap::new();
        // One sleeper that stays, behind ten thousand that are stopped.
        heap.push(at(1), Due::Timer(0));
        for a in 1..=10_000 {
            heap.push(at(1_000 + a), token(a, 1));
        }
        for a in 1..=10_000 {
            heap.cancel(token(a, 1));
            assert!(
                heap.held() <= 2 * heap.len() + 1,
                "{} held for {}",
                heap.held(),
                heap.len()
            );
        }
        assert_eq!(heap.len(), 1);
        assert_eq!(heap.pop_due(at(u64::MAX)), vec![Due::Timer(0)]);
    }

    #[test]
    fn pop_due_drops_cancelled_entries_exposed_at_the_top() {
        let mut heap = DeadlineHeap::new();
        heap.push(at(10), token(1, 1));
        heap.push(at(20), token(2, 1));
        heap.push(at(30), token(3, 1));
        // Cancelling a non-top entry leaves it lazily in the heap.
        heap.cancel(token(2, 1));
        assert_eq!(heap.next(), Some(at(10)));
        // Popping the entry before it must also clear the now-exposed
        // cancelled top so `next()` reports the next live deadline.
        assert_eq!(heap.pop_due(at(15)), vec![token(1, 1)]);
        assert_eq!(heap.next(), Some(at(30)));
        assert_eq!(heap.len(), 1);
        assert_eq!(heap.held(), 1);
    }
}
