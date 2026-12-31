//! What one job holds: the list that its end retires.
//!
//! A stopped job never runs its decrefs, so it can't drop what it holds. Its
//! host keeps a list of the slots that were minted for it, each with its
//! generation, because a slot that the job dropped earlier may by now belong to
//! another.

use crate::heap::Heap;
use crate::slot::{Owner, SlotState};
use crate::token::SlotRef;
use std::sync::Arc;

/// One owner's list, over the heap that holds its slots.
pub struct Ledger {
    owner: Owner,
    heap: Arc<Heap>,
    entries: Vec<SlotRef>,
    tidy_at: usize,
}

impl Ledger {
    /// An empty list for `owner`. Slots that were freed on another way than
    /// [`Ledger::publish`] leave it when it has `tidy_at` entries.
    pub fn new(owner: Owner, heap: Arc<Heap>, tidy_at: usize) -> Self {
        Self {
            owner,
            heap,
            entries: Vec::new(),
            tidy_at: tidy_at.max(1),
        }
    }

    pub fn entries(&self) -> &[SlotRef] {
        &self.entries
    }

    /// A slot was minted for this owner.
    pub fn minted(&mut self, slot: SlotRef) {
        if self.entries.len() >= self.tidy_at {
            let heap = &self.heap;
            let is_used = |&slot: &SlotRef| heap.state(slot).is_some_and(|s| s != SlotState::Free);
            self.entries.retain(is_used);
            // A job that holds many must not look through them each time.
            self.tidy_at = self.tidy_at.max(2 * self.entries.len());
        }
        self.entries.push(slot);
    }

    /// Give up the slots whose boxes Roc has freed. Nothing may name them any
    /// more.
    pub fn publish(&mut self) {
        self.entries.retain(|&slot| !self.heap.publish(slot));
    }

    /// The owner has ended: give up every slot that is still its own.
    pub fn retire_all(&mut self) {
        for slot in std::mem::take(&mut self.entries) {
            self.heap.retire_owned(slot, self.owner);
        }
    }
}

impl Drop for Ledger {
    fn drop(&mut self) {
        self.retire_all();
    }
}
