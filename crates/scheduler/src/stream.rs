//! A streaming task's delivery queue.
//!
//! A streaming job emits updates one at a time from its coroutine; the
//! page reads them one Roc turn each. The engine has no acknowledgement, so
//! the bound is the host's own: a small buffer of updates the job emitted
//! and the page has not read yet. An update is *queued* from the job's
//! `emit` until the page's pump *takes* it, and *unread* from then until
//! the pump's next `take`, which the pump makes only once it has run every
//! turn it was handed. When the buffer is full, `emit` keeps the update as
//! the producer's *held* update and the job waits; the `take` that makes room moves the
//! held update into the queue and says that the producer is to be woken.
//!
//! No lost wake: the producer arms its latch with nothing held, then
//! [`Delivery::arm`] under the same lock as `take` either records it as
//! parked (a later `take` wakes it) or finds that a `take` already moved its
//! update (the producer fires its own latch and does not sleep).
//!
//! The model is the `stream_delivery` model; its actions are this type's
//! methods (`emit`, `arm`, `take`, `close`), and `stream_model.rs` drives
//! this code with them.

use std::collections::VecDeque;

/// The buffer's bounds, counting queued and unread updates together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Updates queued or unread at once.
    pub updates: usize,
    /// Bytes queued or unread at once. One update larger than this is
    /// refused ([`Emit::TooLarge`]); a smaller one always fits an empty
    /// buffer.
    pub bytes: usize,
}

/// What [`Delivery::emit`] did with an update.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Emit {
    /// Queued for the page.
    Queued,
    /// The buffer is full: the update is held, and the producer must arm
    /// its latch and call [`Delivery::arm`].
    Held,
    /// Larger than [`Limits::bytes`]; nothing changed.
    TooLarge,
    /// The stream was closed (its site disposed); the update was dropped.
    Closed,
}

/// What [`Delivery::arm`] tells the producer, which has armed its latch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arm {
    /// Park: a later [`Delivery::take`] wakes it.
    Sleep,
    /// A `take` already queued the held update: fire your own latch.
    Wake,
}

/// The producer, as the queue sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Producer {
    /// Not waiting.
    Running,
    /// Holds an update and has not yet armed its latch.
    Blocked,
    /// Holds an update and is parked, or about to park, on its latch.
    Parked,
}

/// What [`Delivery::take`] hands the page, in order, and whether the
/// producer's latch must be fired.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Taken {
    pub updates: Vec<Vec<u8>>,
    pub wake: bool,
}

/// One stream's delivery queue. The host keeps it behind a lock shared by
/// the producer's hosted call and the page's pump.
#[derive(Debug)]
pub struct Delivery {
    limits: Limits,
    queued: VecDeque<Vec<u8>>,
    queued_bytes: usize,
    unread: usize,
    unread_bytes: usize,
    held: Option<Vec<u8>>,
    producer: Producer,
    closed: bool,
}

impl Delivery {
    pub fn new(limits: Limits) -> Self {
        assert!(limits.updates >= 1, "a stream buffers at least one update");
        Self {
            limits,
            queued: VecDeque::new(),
            queued_bytes: 0,
            unread: 0,
            unread_bytes: 0,
            held: None,
            producer: Producer::Running,
            closed: false,
        }
    }

    /// The job emits `update`.
    pub fn emit(&mut self, update: Vec<u8>) -> Emit {
        assert_eq!(
            self.producer,
            Producer::Running,
            "a stream's producer emits only while it is not waiting"
        );
        if self.closed {
            return Emit::Closed;
        }
        if update.len() > self.limits.bytes {
            return Emit::TooLarge;
        }
        if self.has_room(update.len()) {
            self.push(update);
            return Emit::Queued;
        }
        self.held = Some(update);
        self.producer = Producer::Blocked;
        Emit::Held
    }

    /// The producer, holding an update, has armed its latch.
    pub fn arm(&mut self) -> Arm {
        match self.producer {
            Producer::Blocked => {
                self.producer = Producer::Parked;
                Arm::Sleep
            }
            // A `take` queued the held update, or a close dropped it, before
            // the latch was armed.
            Producer::Running => Arm::Wake,
            Producer::Parked => panic!("a stream's producer armed twice"),
        }
    }

    /// The page's pump has run every turn it was handed: what it took last
    /// time is read. Take what is queued now, after letting a held update
    /// in if it fits.
    pub fn take(&mut self) -> Taken {
        self.unread = 0;
        self.unread_bytes = 0;
        let mut wake = false;
        if let Some(len) = self.held.as_ref().map(Vec::len)
            && self.has_room(len)
        {
            let held = self.held.take().expect("held");
            self.push(held);
            wake = self.producer == Producer::Parked;
            self.producer = Producer::Running;
        }
        let updates: Vec<Vec<u8>> = self.queued.drain(..).collect();
        self.unread = updates.len();
        self.unread_bytes = self.queued_bytes;
        self.queued_bytes = 0;
        Taken { updates, wake }
    }

    /// The page stopped reading (its site was disposed): drop everything.
    /// The job is being stopped, so a parked producer is not woken (the
    /// stop fires its latch); one that emits before the stop lands is told
    /// [`Emit::Closed`].
    pub fn close(&mut self) {
        self.closed = true;
        self.queued.clear();
        self.queued_bytes = 0;
        self.unread = 0;
        self.unread_bytes = 0;
        self.held = None;
        // A parked producer is woken by its job's stop, never resumed here.
        self.producer = Producer::Running;
    }

    /// Nothing is queued, unread or held: the pump has nothing to do for
    /// this stream.
    pub fn quiet(&self) -> bool {
        self.queued.is_empty() && self.unread == 0 && self.held.is_none()
    }

    #[cfg(test)]
    pub fn producer(&self) -> Producer {
        self.producer
    }

    /// Updates and bytes queued or unread.
    fn in_flight(&self) -> (usize, usize) {
        (
            self.queued.len() + self.unread,
            self.queued_bytes + self.unread_bytes,
        )
    }

    /// The buffer's bounds hold, and an update is held only by a producer that
    /// waits.
    #[cfg(test)]
    pub fn check_invariants(&self) -> Result<(), String> {
        let (count, bytes) = self.in_flight();
        if count > self.limits.updates || bytes > self.limits.bytes {
            return Err(format!("{count} updates with {bytes} bytes in flight"));
        }
        if self.held.is_some() != (self.producer != Producer::Running) {
            return Err(format!(
                "held {:?} with producer {:?}",
                self.held.is_some(),
                self.producer
            ));
        }
        if self.closed && !(self.queued.is_empty() && self.held.is_none()) {
            return Err("a closed stream keeps updates".into());
        }
        Ok(())
    }

    fn has_room(&self, len: usize) -> bool {
        let (count, bytes) = self.in_flight();
        count < self.limits.updates && (count == 0 || bytes + len <= self.limits.bytes)
    }

    fn push(&mut self, update: Vec<u8>) {
        self.queued_bytes += update.len();
        self.queued.push_back(update);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn small() -> Limits {
        Limits {
            updates: 2,
            bytes: 8,
        }
    }

    #[test]
    fn a_full_buffer_holds_the_update_until_the_page_reads() {
        let mut d = Delivery::new(small());
        assert_eq!(d.emit(vec![1]), Emit::Queued);
        assert_eq!(d.emit(vec![2]), Emit::Queued);
        assert_eq!(d.emit(vec![3]), Emit::Held);
        assert_eq!(d.arm(), Arm::Sleep);
        // The pump takes both; they are unread until its next take.
        let first = d.take();
        assert_eq!(first.updates, vec![vec![1], vec![2]]);
        assert!(!first.wake);
        // The next take finds them read, lets the held update in, and
        // wakes the producer.
        let second = d.take();
        assert_eq!(second.updates, vec![vec![3]]);
        assert!(second.wake);
        assert_eq!(d.producer(), Producer::Running);
        d.check_invariants().unwrap();
    }

    #[test]
    fn a_take_before_the_latch_is_armed_is_not_a_lost_wake() {
        let mut d = Delivery::new(small());
        d.emit(vec![1]);
        d.emit(vec![2]);
        d.take();
        assert_eq!(d.emit(vec![3]), Emit::Held);
        // The page reads before the producer arms: no wake is owed yet...
        let taken = d.take();
        assert_eq!(taken.updates, vec![vec![3]]);
        assert!(!taken.wake);
        // ...and arming tells the producer to fire its own latch.
        assert_eq!(d.arm(), Arm::Wake);
    }

    #[test]
    fn bytes_bound_the_buffer_and_one_large_update_fits_alone() {
        let mut d = Delivery::new(small());
        assert_eq!(d.emit(vec![0; 9]), Emit::TooLarge);
        assert_eq!(d.emit(vec![0; 8]), Emit::Queued);
        assert_eq!(d.emit(vec![0; 1]), Emit::Held);
        d.check_invariants().unwrap();
    }

    #[test]
    fn a_closed_stream_drops_everything() {
        let mut d = Delivery::new(small());
        d.emit(vec![1]);
        d.emit(vec![2]);
        d.emit(vec![3]);
        d.close();
        assert!(d.quiet());
        assert_eq!(d.arm(), Arm::Wake);
        assert_eq!(d.emit(vec![4]), Emit::Closed);
        assert!(d.take().updates.is_empty());
    }
}
