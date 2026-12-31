//! The per-attempt list of a job's handles: what a stop releases.
//!
//! Abandoned Roc code never runs its decrefs, so a stopped job cannot drop
//! what it holds. Each owner keeps a list of the slots minted for it, as
//! [`SlotRef`]s (slot and generation). On a stop the reaper walks the list
//! and retires each slot that is still live and still the owner's own. The
//! generation matters: a slot the job dropped earlier may by now belong to
//! another job.
//!
//! There are two lists per request, because an evicted, unmarked attempt
//! runs again with the same request:
//!
//! - the request's list ([`crate::slot::Owner::Request`]): the handles the
//!   request carried, transferred at submission. Retired when the request
//!   ends, not when an attempt does.
//! - the attempt's list ([`crate::slot::Owner::Attempt`]): the handles the
//!   attempt minted. Retired when the attempt ends, unless returned in the
//!   answer, which transfers them to the page.
//!
//! Who touches a list: only the job's own coroutine while it runs (inside a
//! host call), and only the reaper after the attempt is claimed. The two
//! never overlap, so a list needs no lock.

use crate::heap::Heap;
use crate::slot::Owner;
use crate::token::SlotRef;
use std::sync::Arc;

/// One owner's list of minted slots. Each job's
/// record keeps one, outside the job's own heap.
pub trait OwnerLedger {
    /// The owner this list belongs to.
    fn owner(&self) -> Owner;

    /// Record a slot minted for this owner. May compact entries whose slot
    /// has since been freed, so the list stays within twice the kind's
    /// per-owner cap however many handles a long job opens and drops. Must
    /// not allocate from the job's arena.
    fn minted(&mut self, slot: SlotRef);

    /// Forget a slot that left this owner by transfer (sent in an answer).
    fn transferred(&mut self, slot: SlotRef);

    /// Every slot recorded, for the reaper to retire those that are still
    /// live and still this owner's. Empties the list.
    fn drain(&mut self) -> Vec<SlotRef>;
}

/// One owner's list, over the heap that holds its slots.
///
/// Compacted when it reaches `compact_at` entries (twice the largest
/// per-owner cap): entries whose slot was since freed go, so a job that
/// opens and drops 10,000 handles keeps a short list.
pub struct Ledger {
    owner: Owner,
    heap: Arc<Heap>,
    entries: Vec<SlotRef>,
    compact_at: usize,
}

impl Ledger {
    /// An empty list for `owner`.
    pub fn new(owner: Owner, heap: Arc<Heap>, compact_at: usize) -> Self {
        Self {
            owner,
            heap,
            entries: Vec::new(),
            compact_at: compact_at.max(1),
        }
    }

    /// The slots recorded.
    pub fn entries(&self) -> &[SlotRef] {
        &self.entries
    }

    /// Publish the drops of this owner's slots whose boxes Roc has freed
    /// (the answer rule: an attempt publishes at its next hosted effect
    /// and once its answer has been read). Answers how many were retired.
    pub fn publish(&mut self) -> usize {
        let mut published = 0;
        for &slot in &self.entries {
            if self.heap.publish(slot) {
                published += 1;
            }
        }
        published
    }

    /// The owner has ended (stop, finish, eviction, a request that ends):
    /// retire every slot still live and still its own, release every slot
    /// that moved out. Empties the list. Answers how many were retired.
    pub fn retire_all(&mut self) -> usize {
        let owner = self.owner;
        self.drain()
            .into_iter()
            .filter(|&slot| self.heap.retire_owned(slot, owner) == StopRetire::Retired)
            .count()
    }

    fn compact(&mut self) {
        let heap = &self.heap;
        self.entries.retain(|&slot| {
            heap.state(slot)
                .is_some_and(|state| state != crate::slot::SlotState::Free)
        });
    }
}

impl OwnerLedger for Ledger {
    fn owner(&self) -> Owner {
        self.owner
    }

    fn minted(&mut self, slot: SlotRef) {
        if self.entries.len() >= self.compact_at {
            self.compact();
        }
        self.entries.push(slot);
    }

    fn transferred(&mut self, slot: SlotRef) {
        self.entries.retain(|&held| held != slot);
    }

    fn drain(&mut self) -> Vec<SlotRef> {
        std::mem::take(&mut self.entries)
    }
}

impl Drop for Ledger {
    /// An owner's list that goes away retires what it still holds: an
    /// attempt's run part or a request is dropped when it ends, on every
    /// path.
    fn drop(&mut self) {
        self.retire_all();
    }
}

/// The result of retiring one recorded slot on a stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopRetire {
    /// The slot was live and this owner's: it is now retired.
    Retired,
    /// The generation no longer matches: the slot was freed and perhaps
    /// reused. Nothing changed.
    Stale,
    /// Already retired, or moved: nothing to do.
    NotLive,
}
