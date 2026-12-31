//! The lock-free half of a slot's metadata: its state word and its link,
//! and the intrusive stack that links them.
//!
//! A slot's state, flags and generation share one 64-bit word, so every
//! transition is one compare-and-swap and a stale generation can never be
//! mistaken for the current one:
//!
//! | Bits  | Field      |
//! |-------|------------|
//! | 0–7   | state      |
//! | 8–15  | flags      |
//! | 32–63 | generation |
//!
//! The states refine [`SlotState`]: `RELEASED` is a moved slot whose box
//! is gone, on its way to the reaper to be freed.

use crate::slot::SlotState;
use crate::sync::{AtomicPtr, AtomicU32, AtomicU64, Ordering};
use crate::token::Kind;

pub(crate) const FREE: u8 = 0;
pub(crate) const LIVE: u8 = 1;
pub(crate) const RETIRED: u8 = 2;
pub(crate) const MOVED: u8 = 3;
pub(crate) const RELEASED: u8 = 4;

/// Roc freed the box; the slot waits for its owner to publish the drop
/// (the engine's batch rule on the page, the answer rule in a job).
pub(crate) const DROPPED: u8 = 1;
/// The slot belongs to a request: an attempt's drop of its box is not the
/// end of it, because a re-run is handed the same box.
pub(crate) const CARRIED: u8 = 2;
/// The slot belongs to the page, whose drops are published once the
/// engine's batch has been applied.
pub(crate) const PAGE: u8 = 4;

pub(crate) const fn pack(generation: u32, flags: u8, state: u8) -> u64 {
    (generation as u64) << 32 | (flags as u64) << 8 | state as u64
}

pub(crate) const fn generation(word: u64) -> u32 {
    (word >> 32) as u32
}

pub(crate) const fn flags(word: u64) -> u8 {
    (word >> 8) as u8
}

pub(crate) const fn state(word: u64) -> u8 {
    word as u8
}

/// The generation after `generation`: generations start at 1 and wrap.
pub(crate) const fn next_generation(generation: u32) -> u32 {
    match generation.wrapping_add(1) {
        0 => 1,
        next => next,
    }
}

/// The public state of a word.
pub(crate) fn public_state(word: u64) -> SlotState {
    match state(word) {
        LIVE => SlotState::Live,
        RETIRED => SlotState::Retired,
        MOVED | RELEASED => SlotState::Moved,
        _ => SlotState::Free,
    }
}

/// One slot's word and its link in whichever list holds it.
pub struct Cell {
    pub(crate) word: AtomicU64,
    pub(crate) link: AtomicU64,
}

impl Cell {
    fn new() -> Self {
        Self {
            word: AtomicU64::new(pack(1, 0, FREE)),
            link: AtomicU64::new(0),
        }
    }
}

/// Slots per chunk of cells. Small under `loom`, whose atomics are costly.
#[cfg(not(loom))]
pub(crate) const CHUNK: usize = 4096;
#[cfg(loom)]
pub(crate) const CHUNK: usize = 4;

/// Chunks per kind: enough for every slot a range holds.
#[cfg(not(loom))]
const CHUNKS: usize = crate::memory::RANGE_SLOTS_PER_KIND as usize / CHUNK;
#[cfg(loom)]
const CHUNKS: usize = 4;

/// The most slots one kind can use.
pub(crate) const MAX_SLOTS: u32 = (CHUNK * CHUNKS) as u32;

struct Chunk(Box<[Cell]>);

/// A kind's cells, allocated a chunk at a time and published through an
/// atomic pointer per chunk, so readers never lock and cells never move.
pub struct Cells {
    chunks: Box<[AtomicPtr<Chunk>]>,
    /// Cells in use from the start: published after the cell's chunk.
    used: AtomicU32,
}

impl Cells {
    pub(crate) fn new() -> Self {
        Self {
            chunks: (0..CHUNKS)
                .map(|_| AtomicPtr::new(std::ptr::null_mut()))
                .collect(),
            used: AtomicU32::new(0),
        }
    }

    /// The cell of slot `index`, if it was ever used.
    pub(crate) fn get(&self, index: u32) -> Option<&Cell> {
        if index >= self.used.load(Ordering::Acquire) {
            return None;
        }
        let chunk = self.chunks[index as usize / CHUNK].load(Ordering::Acquire);
        // SAFETY: A chunk, once published, lives as long as `self`.
        (!chunk.is_null()).then(|| unsafe { &(*chunk).0[index as usize % CHUNK] })
    }

    /// Cells in use.
    pub(crate) fn used(&self) -> u32 {
        self.used.load(Ordering::Acquire)
    }

    /// Bring one more cell into use and answer its index. Only one thread
    /// grows a kind at a time (the caller holds the kind's lock).
    pub(crate) fn grow(&self) -> Option<u32> {
        let index = self.used.load(Ordering::Relaxed);
        if index >= MAX_SLOTS {
            return None;
        }
        let at = &self.chunks[index as usize / CHUNK];
        if at.load(Ordering::Relaxed).is_null() {
            let chunk = Box::new(Chunk((0..CHUNK).map(|_| Cell::new()).collect()));
            at.store(Box::into_raw(chunk), Ordering::Release);
        }
        self.used.store(index + 1, Ordering::Release);
        Some(index)
    }
}

impl Drop for Cells {
    fn drop(&mut self) {
        for at in &*self.chunks {
            let chunk = at.load(Ordering::Relaxed);
            if !chunk.is_null() {
                // SAFETY: Made by `Box::into_raw` in `grow`, freed once here.
                drop(unsafe { Box::from_raw(chunk) });
            }
        }
    }
}

/// A slot's place in a list: its kind and index plus one, so 0 ends it.
pub(crate) const fn pack_link(kind: Kind, index: u32) -> u64 {
    (kind.0 as u64) << 32 | (index as u64 + 1)
}

pub(crate) const fn unpack_link(link: u64) -> Option<(Kind, u32)> {
    match link {
        0 => None,
        _ => Some((Kind((link >> 32) as u8), (link as u32) - 1)),
    }
}

/// A Treiber stack through the cells' link fields. Many threads push; one
/// takes the whole stack with one swap, so there is no ABA problem.
pub(crate) struct SlotStack {
    head: AtomicU64,
}

impl SlotStack {
    pub(crate) fn new() -> Self {
        Self {
            head: AtomicU64::new(0),
        }
    }

    /// Push `cell` (slot `index` of `kind`). Answers whether the stack was
    /// empty, so the caller wakes the reaper.
    pub(crate) fn push(&self, cell: &Cell, kind: Kind, index: u32) -> bool {
        let link = pack_link(kind, index);
        let mut head = self.head.load(Ordering::Relaxed);
        loop {
            cell.link.store(head, Ordering::Relaxed);
            match self
                .head
                .compare_exchange_weak(head, link, Ordering::Release, Ordering::Relaxed)
            {
                Ok(_) => return head == 0,
                Err(now) => head = now,
            }
        }
    }

    /// Take every slot on the stack, newest first, as the head of a chain
    /// through the cells' links.
    pub(crate) fn take(&self) -> u64 {
        self.head.swap(0, Ordering::Acquire)
    }

    /// Whether the stack is empty.
    pub(crate) fn is_empty(&self) -> bool {
        self.head.load(Ordering::Acquire) == 0
    }
}
