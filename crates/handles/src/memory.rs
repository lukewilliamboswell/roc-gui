//! The reserved address range, behind a small trait so the core can be
//! tested over plain memory.
//!
//! One reservation holds a range per kind of 16-byte slots (a refcount word
//! and a token). `roc_dealloc` recognises a slot with one subtract and one
//! compare against the reservation, before the job-arena check and with no
//! lock, and derives the kind and index from the offset. Slots cost address
//! space only until a kind's range is committed, which happens in steps as
//! the kind's slots are first used.

use crate::token::Kind;

/// The bytes of one slot: Roc's refcount word, then the token Roc reads as
/// the payload of its `Box(U64)`.
pub const SLOT_BYTES: usize = 16;

/// Slots in one kind's range of the reservation. Every kind has a range of
/// the same size, so the kind is the offset shifted right. The token can
/// address more (`crate::token::SLOTS_PER_KIND`); a kind's global cap is at
/// most this.
pub const RANGE_SLOTS_PER_KIND: u32 = 1 << 20;

/// Bytes of address space one kind's range takes: 16 MiB.
pub const RANGE_BYTES_PER_KIND: usize = RANGE_SLOTS_PER_KIND as usize * SLOT_BYTES;

/// The whole reservation, a range for each of the 256 kind numbers: 4 GiB
/// of address space, none of it committed until used. Addresses of 32 bits
/// have no room for the last kind.
pub const RESERVATION_BYTES: usize =
    RANGE_BYTES_PER_KIND * if usize::BITS > 32 { 256 } else { 255 };

/// Committing a kind's range failed (the commit limit was reached). The
/// open that needed the slot answers the cap error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommitFailed;

/// The reserved range. Implemented over the system's address space,
/// and by tests over an ordinary allocation.
pub trait SlotMemory: Send + Sync {
    /// The address of the first byte of the reservation.
    fn base(&self) -> usize;

    /// The reservation's length in bytes.
    fn len(&self) -> usize;

    /// Whether the reservation is empty. Never true once the host reserved
    /// its range.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Make the first `slots` slots of `kind`'s range readable and
    /// writable. Idempotent; never shrinks.
    fn commit(&self, kind: Kind, slots: u32) -> Result<(), CommitFailed>;
}

/// Slots committed at a time as a kind's range grows: 64 KiB.
pub const COMMIT_STEP_SLOTS: u32 = 4096;

/// Where `index` of `kind` sits, as an offset from the reservation's base.
pub fn slot_offset(kind: Kind, index: u32) -> usize {
    debug_assert!(index < RANGE_SLOTS_PER_KIND);
    usize::from(kind.0) * RANGE_BYTES_PER_KIND + index as usize * SLOT_BYTES
}

/// The kind and index of the slot at `offset` from the reservation's base,
/// or `None` when the offset is outside the reservation, inside kind 0's
/// range, or not at the start of a slot.
pub fn locate(offset: usize) -> Option<(Kind, u32)> {
    if offset >= RESERVATION_BYTES || !offset.is_multiple_of(SLOT_BYTES) {
        return None;
    }
    let kind = (offset / RANGE_BYTES_PER_KIND) as u8;
    if kind == 0 {
        return None;
    }
    Some((
        Kind(kind),
        ((offset % RANGE_BYTES_PER_KIND) / SLOT_BYTES) as u32,
    ))
}

/// The slots to commit so that slot `index` is usable: the step that holds
/// it, rounded up.
pub fn commit_slots_for(index: u32) -> u32 {
    (index / COMMIT_STEP_SLOTS + 1)
        .saturating_mul(COMMIT_STEP_SLOTS)
        .min(RANGE_SLOTS_PER_KIND)
}

/// Memory that commits nothing, for tests of the core and for the model's
/// property test: the core never reads or writes slot bytes itself.
#[derive(Debug, Default)]
pub struct NoMemory;

impl SlotMemory for NoMemory {
    fn base(&self) -> usize {
        0
    }

    fn len(&self) -> usize {
        RESERVATION_BYTES
    }

    fn commit(&self, _kind: Kind, _slots: u32) -> Result<(), CommitFailed> {
        Ok(())
    }
}

#[cfg(all(test, not(loom)))]
mod tests {
    use super::*;

    #[test]
    fn offsets_locate_their_slot() {
        for (kind, index) in [
            (1u8, 0u32),
            (1, 4095),
            (2, 4096),
            (255, RANGE_SLOTS_PER_KIND - 1),
        ] {
            let offset = slot_offset(Kind(kind), index);
            assert_eq!(locate(offset), Some((Kind(kind), index)));
        }
        assert_eq!(locate(0), None);
        assert_eq!(locate(slot_offset(Kind(1), 3) + 8), None);
        assert_eq!(locate(RESERVATION_BYTES), None);
        assert_eq!(commit_slots_for(0), COMMIT_STEP_SLOTS);
        assert_eq!(commit_slots_for(4096), 2 * COMMIT_STEP_SLOTS);
    }
}
