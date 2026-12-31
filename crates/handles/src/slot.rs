//! Slot states, owners, and the declaration of a kind.

use crate::token::Kind;

/// The life of one slot. A slot's 16 bytes (a refcount word and a token)
/// sit in the reserved range; its state, generation, owner and resource sit
/// beside it in the kind's metadata.
///
/// ```text
/// Free --mint--> Live --drop or stop--> Retired --destructor done--> Free (generation + 1)
///                Live --send--> Moved --box freed--> Free (generation + 1)
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotState {
    /// Unused; on the kind's free list.
    Free,
    /// Holds a resource that an owner may use.
    Live,
    /// The resource moved to another slot when it was sent. Any use
    /// answers a typed error. When the box is freed only the slot is
    /// released, never the resource.
    Moved,
    /// Dropped or stopped: on the retire stack, waiting for the reaper to
    /// run its destructor. Counts against its kind's cap until then.
    Retired,
}

/// Who a live slot belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Owner {
    /// The page, on the engine thread.
    Page,
    /// A worker request: handles the request carried. They outlive an
    /// attempt that is evicted and run again.
    Request(RequestKey),
    /// One attempt of a worker request: handles the attempt opened or
    /// received in an answer from a hosted call.
    Attempt(AttemptKey),
}

/// A worker request: a number the host gives it, unique among requests
/// that may still own slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RequestKey(pub u32);

/// One attempt of a worker request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AttemptKey {
    /// The request.
    pub request: RequestKey,
    /// The attempt's generation, from 0.
    pub generation: u64,
}

/// Whether a resource may be used by more than one holder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sharing {
    /// Sending copies access: the sender keeps its slot and the receiver
    /// gets a slot of its own on the same resource. Files.
    Shared,
    /// Sending moves the resource to a fresh slot and kills the sender's
    /// slot for good. Connections and processes.
    Exclusive,
}

/// The declaration of one kind. One per kind, made by the feature's
/// registration entry point, so a kind the app does not register links no
/// code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KindSpec {
    /// The kind's number.
    pub kind: Kind,
    /// Live plus retired resources of this kind, process-wide.
    pub global_cap: u32,
    /// Live plus retired resources of this kind owned by one attempt or
    /// request.
    pub per_owner_cap: u32,
    /// Shared or exclusive.
    pub sharing: Sharing,
}

/// What the reaper calls to destroy one resource. It must not block: a
/// destructor that needs the operating system to finish something requests
/// it and lets an in-flight operation's reference carry the rest.
pub trait Destroy: Send {
    /// Destroy the resource. Runs on the reaper thread only.
    fn destroy(self: Box<Self>);

    /// Another holder of the same resource. Every resource of a
    /// [`Sharing::Shared`] kind has one.
    fn share(&self) -> Option<Self>
    where
        Self: Sized,
    {
        None
    }
}
