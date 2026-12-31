//! Tokens: `generation | kind | index`, checked on every use.
//!
//! Roc passes tokens by value, in batches and to hosted calls, so a token
//! can outlive its slot. A stale token fails the generation check; a token
//! of another kind fails the kind check.
//!
//! The layout keeps the kind in bits 16 to 23, where it is today
//! (`files.rs`, `next_token`), so `FileInternal.handle_kind` and the
//! engine's view of a token do not change:
//!
//! | Bits  | Field                       |
//! |-------|-----------------------------|
//! | 0–15  | slot index, low 16 bits     |
//! | 16–23 | kind                        |
//! | 24–31 | slot index, high 8 bits     |
//! | 32–63 | generation                  |
//!
//! The index is 24 bits wide (16,777,216 slots per kind). Kind 0 is never
//! a kind, so no valid token is 0. Generations start at 1 and wrap after
//! 2^32 reuses of one slot.

/// A kind of host-owned resource: a byte, from the allocation table's
/// handle kind numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Kind(pub u8);

/// A handle token as Roc holds it inside its `Box(U64)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct Token(pub u64);

/// Bits of the slot index below the kind field.
pub const INDEX_LOW_BITS: u32 = 16;
/// Where the kind field starts.
pub const KIND_SHIFT: u32 = 16;
/// Bits of the slot index above the kind field.
pub const INDEX_HIGH_BITS: u32 = 8;
/// Where the high bits of the slot index start.
pub const INDEX_HIGH_SHIFT: u32 = 24;
/// Where the generation starts.
pub const GENERATION_SHIFT: u32 = 32;
/// The number of slots a kind can address.
pub const SLOTS_PER_KIND: u32 = 1 << (INDEX_LOW_BITS + INDEX_HIGH_BITS);

/// One slot, as the per-attempt list and the retire path name it: enough
/// to tell whether the slot still holds the same resource.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SlotRef {
    /// The slot's kind.
    pub kind: Kind,
    /// The slot's index within its kind, below [`SLOTS_PER_KIND`].
    pub index: u32,
    /// The generation the slot had when this reference was taken.
    pub generation: u32,
}

/// Mask of the slot index's low bits.
const INDEX_LOW_MASK: u64 = (1 << INDEX_LOW_BITS) - 1;
/// Mask of the slot index's high bits, before shifting.
const INDEX_HIGH_MASK: u64 = (1 << INDEX_HIGH_BITS) - 1;

impl Token {
    /// The token naming `index` of `kind` at `generation`.
    pub fn new(kind: Kind, index: u32, generation: u32) -> Self {
        debug_assert!(kind.0 != 0, "kind 0 is never a kind");
        debug_assert!(index < SLOTS_PER_KIND);
        let index = u64::from(index);
        Self(
            (u64::from(generation) << GENERATION_SHIFT)
                | ((index >> INDEX_LOW_BITS) & INDEX_HIGH_MASK) << INDEX_HIGH_SHIFT
                | u64::from(kind.0) << KIND_SHIFT
                | (index & INDEX_LOW_MASK),
        )
    }

    /// The kind field.
    pub fn kind(self) -> Kind {
        Kind((self.0 >> KIND_SHIFT) as u8)
    }

    /// The slot index, from its two parts.
    pub fn index(self) -> u32 {
        let low = self.0 & INDEX_LOW_MASK;
        let high = (self.0 >> INDEX_HIGH_SHIFT) & INDEX_HIGH_MASK;
        (low | high << INDEX_LOW_BITS) as u32
    }

    /// The generation field.
    pub fn generation(self) -> u32 {
        (self.0 >> GENERATION_SHIFT) as u32
    }

    /// The slot and generation this token names.
    pub fn slot_ref(self) -> SlotRef {
        SlotRef {
            kind: self.kind(),
            index: self.index(),
            generation: self.generation(),
        }
    }
}

impl SlotRef {
    /// The token Roc holds for this slot at this generation.
    pub fn token(self) -> Token {
        Token::new(self.kind, self.index, self.generation)
    }
}

#[cfg(all(test, not(loom)))]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn the_kind_stays_in_bits_16_to_23() {
        let token = Token::new(Kind(1), 0x12_3456, 7);
        assert_eq!((token.0 >> 16) & 0xff, 1);
        assert_eq!(token.0 & 0xffff, 0x3456);
        assert_eq!((token.0 >> 24) & 0xff, 0x12);
        assert_eq!(token.0 >> 32, 7);
        assert_ne!(Token::new(Kind(1), 0, 0).0, 0);
    }

    proptest! {
        #[test]
        fn tokens_round_trip(kind in 1u8.., index in 0..SLOTS_PER_KIND, generation: u32) {
            let token = Token::new(Kind(kind), index, generation);
            prop_assert_eq!(token.kind(), Kind(kind));
            prop_assert_eq!(token.index(), index);
            prop_assert_eq!(token.generation(), generation);
            prop_assert_eq!(token.slot_ref().token(), token);
        }

        #[test]
        fn tokens_are_unique_across_kinds(a in 1u8.., b in 1u8.., index in 0..SLOTS_PER_KIND, generation: u32) {
            prop_assume!(a != b);
            prop_assert_ne!(Token::new(Kind(a), index, generation), Token::new(Kind(b), index, generation));
        }
    }
}
