//! The heap: the registered kinds, the lock-free drop, publication, the
//! retire stack and the reaper's side of it.
//!
//! A slot's life, in the cell's word ([`crate::cell`]):
//!
//! ```text
//! Free --mint--> Live --box freed--> Live+dropped --publish--> Retired --reap--> Free (generation + 1)
//!                Live --stop of its owner (ledger)-----------> Retired
//!                Live --send (exclusive)--> Moved --box freed, publish--> Released --reap--> Free (generation + 1)
//! ```
//!
//! Dropping is one compare-and-swap on the word, with no lock: `roc_dealloc`
//! marks the slot dropped and nothing else. The drop is *published*, which
//! retires the slot and pushes it on the retire stack, by whoever owns the
//! slot, once nothing can still name it:
//!
//! - **the page**, once the engine's batch has been applied (the batch rule):
//!   [`Heap::publish_page`];
//! - **a job attempt**, at its next hosted effect and when its answer has
//!   been read (the answer rule: an answer's tokens stay valid while the
//!   host reads them, because Roc frees a returned handle's box before the
//!   host sees the answer): [`crate::ledger::Ledger::publish`];
//! - **a stop**, which retires everything its owner's ledger still holds.
//!
//! Because the drop is one atomic step, no abandon can leave a slot half
//! retired.

use crate::cell::{
    self, CARRIED, DROPPED, LIVE, MOVED, PAGE, RELEASED, RETIRED, SlotStack, pack, unpack_link,
};
use crate::guard::Dropped;
use crate::ledger::StopRetire;
use crate::reap::ReaperSignal;
use crate::slot::{Owner, SlotState};
use crate::sync::{AtomicI64, Ordering};
use crate::table::{Counts, KindOps};
use crate::token::{Kind, SlotRef};
use std::sync::{Arc, OnceLock};

/// A `roc_dealloc` of a slot that cannot be freed: its box was already
/// freed, or the slot is not in use. The host panics: Roc freed a box
/// twice, which is a bug.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DoubleFree {
    /// The slot's state when the free arrived.
    pub state: SlotState,
}

/// The typed heap: every registered kind, and the one retire stack.
pub struct Heap {
    kinds: Box<[OnceLock<Arc<dyn KindOps>>]>,
    retire: SlotStack,
    /// Drops of page slots not yet published.
    page_dropped: AtomicI64,
    /// Drops of job slots not yet published.
    job_dropped: AtomicI64,
    signal: Arc<dyn ReaperSignal>,
}

impl Heap {
    /// An empty heap that tells the reaper through `signal`.
    pub fn new(signal: Arc<dyn ReaperSignal>) -> Self {
        Self {
            kinds: (0..256).map(|_| OnceLock::new()).collect(),
            retire: SlotStack::new(),
            page_dropped: AtomicI64::new(0),
            job_dropped: AtomicI64::new(0),
            signal,
        }
    }

    /// Declare a kind. Each kind is registered once, by the feature that
    /// owns it; a second registration of a number is a bug.
    pub fn register(&self, table: Arc<dyn KindOps>) {
        let kind = table.spec().kind;
        assert!(kind.0 != 0, "kind 0 is never a kind");
        if self.kinds[usize::from(kind.0)].set(table).is_err() {
            panic!("handle kind {} is registered twice", kind.0);
        }
    }

    /// The registered table of `kind`.
    pub fn kind(&self, kind: Kind) -> Option<&dyn KindOps> {
        self.kinds[usize::from(kind.0)].get().map(|t| &**t)
    }

    /// `roc_dealloc` of slot `index` of `kind`: mark it dropped, in one
    /// compare-and-swap, with no lock. A request's slot ([`Dropped::Kept`])
    /// is not dropped by an attempt's free: a re-run is handed the box
    /// again.
    pub fn drop_box(&self, kind: Kind, index: u32) -> Result<Dropped, DoubleFree> {
        let table = self.kind(kind).ok_or(DoubleFree {
            state: SlotState::Free,
        })?;
        let cell = table.cells().get(index).ok_or(DoubleFree {
            state: SlotState::Free,
        })?;
        let mut word = cell.word.load(Ordering::Acquire);
        loop {
            let flags = cell::flags(word);
            let dropped = match cell::state(word) {
                LIVE if flags & DROPPED == 0 && flags & CARRIED != 0 => return Ok(Dropped::Kept),
                LIVE if flags & DROPPED == 0 => Dropped::Deferred,
                MOVED if flags & DROPPED == 0 => Dropped::SlotOnly,
                _ => {
                    return Err(DoubleFree {
                        state: cell::public_state(word),
                    });
                }
            };
            match cell.word.compare_exchange_weak(
                word,
                word | u64::from(DROPPED) << 8,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => {
                    self.dropped_counter(flags).fetch_add(1, Ordering::AcqRel);
                    return Ok(dropped);
                }
                Err(now) => word = now,
            }
        }
    }

    fn dropped_counter(&self, flags: u8) -> &AtomicI64 {
        if flags & PAGE != 0 {
            &self.page_dropped
        } else {
            &self.job_dropped
        }
    }

    /// Retire a slot whose word is `word`: live to retired, moved to
    /// released, flags cleared; push it and wake the reaper if the stack
    /// was empty. False when the word changed first.
    fn retire_word(&self, kind: Kind, index: u32, word: u64) -> bool {
        let table = self.kind(kind).expect("a registered kind");
        let cell = table.cells().get(index).expect("a slot in use");
        let next = match cell::state(word) {
            LIVE => RETIRED,
            MOVED => RELEASED,
            _ => return false,
        };
        if cell
            .word
            .compare_exchange(
                word,
                pack(cell::generation(word), 0, next),
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_err()
        {
            return false;
        }
        if cell::flags(word) & DROPPED != 0 {
            self.dropped_counter(cell::flags(word))
                .fetch_sub(1, Ordering::AcqRel);
        }
        if self.retire.push(cell, kind, index) {
            self.signal.notify();
        }
        true
    }

    /// Publish one slot's drop, if its box was dropped and it is still at
    /// `slot`'s generation. Answers whether it was retired.
    pub fn publish(&self, slot: SlotRef) -> bool {
        let Some(table) = self.kind(slot.kind) else {
            return false;
        };
        let Some(cell) = table.cells().get(slot.index) else {
            return false;
        };
        loop {
            let word = cell.word.load(Ordering::Acquire);
            if cell::generation(word) != slot.generation || cell::flags(word) & DROPPED == 0 {
                return false;
            }
            if self.retire_word(slot.kind, slot.index, word) {
                return true;
            }
        }
    }

    /// Whether any job attempt has a dropped box it has not yet published.
    pub fn job_drops_pending(&self) -> bool {
        self.job_dropped.load(Ordering::Acquire) > 0
    }

    /// The engine's batch has been applied: publish every page drop since
    /// the last call. Called on the thread that applies batches. Answers
    /// how many slots were retired or released.
    pub fn publish_page(&self) -> usize {
        if self.page_dropped.load(Ordering::Acquire) <= 0 {
            return 0;
        }
        let mut published = 0;
        for table in self.kinds.iter().filter_map(OnceLock::get) {
            let kind = table.spec().kind;
            let cells = table.cells();
            for index in 0..cells.used() {
                let cell = cells.get(index).expect("a slot in use");
                loop {
                    let word = cell.word.load(Ordering::Acquire);
                    let flags = cell::flags(word);
                    if flags & (PAGE | DROPPED) != PAGE | DROPPED {
                        break;
                    }
                    if self.retire_word(kind, index, word) {
                        published += 1;
                        break;
                    }
                }
            }
        }
        published
    }

    /// Retire `slot` for its owner `owner` ending (a stop, a finish, an
    /// eviction, a request that ends): a live slot still `owner`'s at that
    /// generation is retired, a moved one released. Generations keep a
    /// slot the owner dropped earlier, since reused by another, alive.
    pub fn retire_owned(&self, slot: SlotRef, owner: Owner) -> StopRetire {
        let Some(table) = self.kind(slot.kind) else {
            return StopRetire::Stale;
        };
        let Some(cell) = table.cells().get(slot.index) else {
            return StopRetire::Stale;
        };
        loop {
            let word = cell.word.load(Ordering::Acquire);
            if cell::generation(word) != slot.generation {
                return StopRetire::Stale;
            }
            match cell::state(word) {
                LIVE | MOVED => {}
                _ => return StopRetire::NotLive,
            }
            if table.owner_of(slot.index) != owner {
                return StopRetire::Stale;
            }
            let was_live = cell::state(word) == LIVE;
            if self.retire_word(slot.kind, slot.index, word) {
                return if was_live {
                    StopRetire::Retired
                } else {
                    StopRetire::NotLive
                };
            }
        }
    }

    /// The reaper's step: take the whole retire stack and, for each slot,
    /// run its kind's destructor (none for a released slot) and free it.
    /// Answers the kinds that freed slots, for waking jobs waiting at a
    /// cap. Only the reaper calls this.
    pub fn reap(&self) -> Vec<Kind> {
        let mut freed = Vec::new();
        let mut link = self.retire.take();
        while let Some((kind, index)) = unpack_link(link) {
            let table = self.kind(kind).expect("a registered kind");
            link = table
                .cells()
                .get(index)
                .expect("a slot in use")
                .link
                .load(Ordering::Relaxed);
            table.reap(index);
            if !freed.contains(&kind) {
                freed.push(kind);
            }
        }
        freed
    }

    /// Whether the retire stack holds work for the reaper.
    pub fn has_retirements(&self) -> bool {
        !self.retire.is_empty()
    }

    /// The state of `slot`, or `None` when it has since been freed or
    /// reused.
    pub fn state(&self, slot: SlotRef) -> Option<SlotState> {
        let cell = self.kind(slot.kind)?.cells().get(slot.index)?;
        let word = cell.word.load(Ordering::Acquire);
        (cell::generation(word) == slot.generation).then(|| cell::public_state(word))
    }

    /// Every kind's counts, for the live-resource report.
    pub fn report(&self) -> Vec<(Kind, Counts)> {
        self.kinds
            .iter()
            .filter_map(OnceLock::get)
            .map(|table| (table.spec().kind, table.counts()))
            .collect()
    }
}
