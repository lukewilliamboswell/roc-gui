//! The register-against-wake latch behind [`crate::wait`].
//!
//! One latch per job attempt, on the host heap (never in the job's arena or
//! on its stack, which a stop frees). Its
//! whole state is one 64-bit word, the registration's sequence number and
//! its [`LatchState`], so every transition is a single compare-and-swap:
//!
//! - [`Latch::arm`]: `Idle -> Armed(seq)`, by the job in `register`.
//! - [`Latch::try_park`]: `Armed(seq) -> Parked(seq)`, by the worker
//!   thread's loop after the job switched out. It fails if the
//!   latch already fired; the job then resumes at once and keeps its slot.
//! - [`Latch::fire`] and [`Latch::fire_stop`]: `Armed | Parked -> Fired`, by
//!   any thread. Only the first fire of a registration wins, and a fire
//!   naming an earlier registration is [`Fire::Stale`].
//! - [`Latch::consume`]: `Fired(seq) -> Idle`, by the job when it resumes.
//!
//! The `host_reactor` model names the actions (`register`, `parkCas`, `wake`,
//! `deadlineFire`, `stop`, `resume`); the property test in `tests` drives
//! these methods with those action names, and `loom` checks the races under
//! `--cfg loom`.

use crate::sync::{AtomicU64, Ordering};
use crate::wait::{FireCause, LatchState, WaitRefused, WakeCause};

const IDLE: u64 = 0;
const ARMED: u64 = 1;
const PARKED: u64 = 2;
const FIRED_READY: u64 = 3;
const FIRED_DEADLINE: u64 = 4;
const FIRED_STOP: u64 = 5;
const STATE_BITS: u32 = 8;
const STATE_MASK: u64 = (1 << STATE_BITS) - 1;

const fn word(seq: u32, state: u64) -> u64 {
    ((seq as u64) << STATE_BITS) | state
}

const fn seq_of(word: u64) -> u32 {
    (word >> STATE_BITS) as u32
}

const fn fired_code(cause: FireCause) -> u64 {
    match cause {
        FireCause::Wake(WakeCause::Ready) => FIRED_READY,
        FireCause::Wake(WakeCause::Deadline) => FIRED_DEADLINE,
        FireCause::Stop => FIRED_STOP,
    }
}

fn decode(word: u64) -> Option<LatchState> {
    match word & STATE_MASK {
        ARMED => Some(LatchState::Armed),
        PARKED => Some(LatchState::Parked),
        FIRED_READY => Some(LatchState::Fired(FireCause::Wake(WakeCause::Ready))),
        FIRED_DEADLINE => Some(LatchState::Fired(FireCause::Wake(WakeCause::Deadline))),
        FIRED_STOP => Some(LatchState::Fired(FireCause::Stop)),
        _ => None,
    }
}

/// The result of a fire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fire {
    /// This call fired the latch. If `was_parked`, the job had already
    /// left its thread, and the caller owes the scheduler the hand-off of
    /// the job as ready.
    Delivered { was_parked: bool },
    /// The registration had already fired. Nothing changed.
    AlreadyFired,
    /// No outstanding registration has this sequence number. Nothing
    /// changed.
    Stale,
}

/// The result of the thread loop's compare-and-swap after the switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParkCas {
    /// The latch is now `Parked`: the job waits and holds no thread.
    Parked,
    /// The latch fired before the switch completed. With a wake cause the
    /// job resumes at once; with [`FireCause::Stop`] it is claimed.
    AlreadyFired(FireCause),
}

/// One attempt's latch.
#[derive(Debug)]
pub struct Latch {
    word: AtomicU64,
}

impl Default for Latch {
    fn default() -> Self {
        Self::new()
    }
}

impl Latch {
    /// An idle latch: no registration outstanding.
    pub fn new() -> Self {
        Self {
            word: AtomicU64::new(IDLE),
        }
    }

    /// The registration number and state, or `None` when idle.
    pub fn state(&self) -> (u32, Option<LatchState>) {
        let w = self.word.load(Ordering::Acquire);
        (seq_of(w), decode(w))
    }

    /// `register`: arm registration `seq`. Only the job itself calls
    /// it. Refused while an earlier registration is outstanding or its
    /// fire has not been consumed: a job waits on one thing at a time.
    pub fn arm(&self, seq: u32) -> Result<(), WaitRefused> {
        let current = self.word.load(Ordering::Acquire);
        if current & STATE_MASK != IDLE {
            return Err(WaitRefused::AlreadyRegistered);
        }
        self.word
            .compare_exchange(
                current,
                word(seq, ARMED),
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .map(|_| ())
            .map_err(|_| WaitRefused::AlreadyRegistered)
    }

    /// `parkCas`: move `Armed(seq) -> Parked(seq)`.
    pub fn try_park(&self, seq: u32) -> ParkCas {
        match self.word.compare_exchange(
            word(seq, ARMED),
            word(seq, PARKED),
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => ParkCas::Parked,
            Err(actual) => match decode(actual) {
                Some(LatchState::Fired(cause)) if seq_of(actual) == seq => {
                    ParkCas::AlreadyFired(cause)
                }
                // Not reachable while only the job arms its own latch: the
                // registration it parks on is still outstanding or fired.
                _ => ParkCas::AlreadyFired(FireCause::Stop),
            },
        }
    }

    /// `wake` and `deadlineFire`: fire registration `seq` with `cause`.
    pub fn fire(&self, seq: u32, cause: FireCause) -> Fire {
        let mut current = self.word.load(Ordering::Acquire);
        loop {
            if seq_of(current) != seq {
                return Fire::Stale;
            }
            let was_parked = match current & STATE_MASK {
                ARMED => false,
                PARKED => true,
                IDLE => return Fire::Stale,
                _ => return Fire::AlreadyFired,
            };
            match self.word.compare_exchange_weak(
                current,
                word(seq, fired_code(cause)),
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return Fire::Delivered { was_parked },
                Err(actual) => current = actual,
            }
        }
    }

    /// `stop`: fire whatever registration is outstanding with
    /// [`FireCause::Stop`]. A stop does not know the sequence number; an
    /// idle latch is left alone (the stop flag stops a running job).
    pub fn fire_stop(&self) -> Fire {
        let mut current = self.word.load(Ordering::Acquire);
        loop {
            let was_parked = match current & STATE_MASK {
                ARMED => false,
                PARKED => true,
                IDLE => return Fire::Stale,
                _ => return Fire::AlreadyFired,
            };
            match self.word.compare_exchange_weak(
                current,
                word(seq_of(current), FIRED_STOP),
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return Fire::Delivered { was_parked },
                Err(actual) => current = actual,
            }
        }
    }

    /// `resume`: the job takes its fire cause and the latch goes idle, so
    /// it may register again. `None` if registration `seq` has not fired.
    pub fn consume(&self, seq: u32) -> Option<FireCause> {
        let current = self.word.load(Ordering::Acquire);
        if seq_of(current) != seq {
            return None;
        }
        let Some(LatchState::Fired(cause)) = decode(current) else {
            return None;
        };
        // Only fired → idle here; nothing else moves a fired latch.
        self.word
            .compare_exchange(
                current,
                word(seq, IDLE),
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .ok()
            .map(|_| cause)
    }
}

#[cfg(all(test, not(loom)))]
mod tests {
    use super::*;

    const READY: FireCause = FireCause::Wake(WakeCause::Ready);
    const DEADLINE: FireCause = FireCause::Wake(WakeCause::Deadline);

    #[test]
    fn early_wake_latches_and_resumes() {
        let latch = Latch::new();
        latch.arm(1).unwrap();
        assert_eq!(latch.fire(1, READY), Fire::Delivered { was_parked: false });
        assert_eq!(latch.try_park(1), ParkCas::AlreadyFired(READY));
        assert_eq!(latch.consume(1), Some(READY));
        assert_eq!(latch.state(), (1, None));
    }

    #[test]
    fn wake_versus_deadline_fires_once() {
        let latch = Latch::new();
        latch.arm(1).unwrap();
        assert_eq!(latch.try_park(1), ParkCas::Parked);
        assert_eq!(
            latch.fire(1, DEADLINE),
            Fire::Delivered { was_parked: true }
        );
        assert_eq!(latch.fire(1, READY), Fire::AlreadyFired);
        assert_eq!(latch.fire_stop(), Fire::AlreadyFired);
        assert_eq!(latch.consume(1), Some(DEADLINE));
    }

    #[test]
    fn stale_token_changes_nothing() {
        let latch = Latch::new();
        latch.arm(1).unwrap();
        latch.fire(1, READY);
        latch.consume(1);
        latch.arm(2).unwrap();
        assert_eq!(latch.fire(1, READY), Fire::Stale);
        assert_eq!(latch.state(), (2, Some(LatchState::Armed)));
    }

    #[test]
    fn one_registration_at_a_time() {
        let latch = Latch::new();
        latch.arm(1).unwrap();
        assert_eq!(latch.arm(2), Err(WaitRefused::AlreadyRegistered));
        latch.fire(1, READY);
        assert_eq!(latch.arm(2), Err(WaitRefused::AlreadyRegistered));
        latch.consume(1);
        assert_eq!(latch.arm(2), Ok(()));
    }

    #[test]
    fn stop_of_an_idle_latch_is_left_to_the_stop_flag() {
        let latch = Latch::new();
        assert_eq!(latch.fire_stop(), Fire::Stale);
        latch.arm(1).unwrap();
        assert_eq!(latch.fire_stop(), Fire::Delivered { was_parked: false });
        assert_eq!(latch.try_park(1), ParkCas::AlreadyFired(FireCause::Stop));
    }
}

#[cfg(all(test, loom))]
mod loom_tests {
    use super::*;
    use loom::sync::Arc;
    use loom::thread;

    const READY: FireCause = FireCause::Wake(WakeCause::Ready);

    /// Register against wake: whatever the interleaving of the thread
    /// loop's compare-and-swap and a waker on another thread, exactly one
    /// of them sees the other, so the job either resumes at once or the
    /// waker owes the hand-off. Never both, never neither.
    #[test]
    fn register_against_wake_never_loses_a_wake() {
        loom::model(|| {
            let latch = Arc::new(Latch::new());
            latch.arm(1).unwrap();
            let waker = {
                let latch = Arc::clone(&latch);
                thread::spawn(move || latch.fire(1, READY))
            };
            let parked = latch.try_park(1);
            let fired = waker.join().unwrap();
            match (parked, fired) {
                (ParkCas::Parked, Fire::Delivered { was_parked: true }) => {}
                (ParkCas::AlreadyFired(cause), Fire::Delivered { was_parked: false }) => {
                    assert_eq!(cause, READY);
                }
                other => panic!("lost or doubled wake: {other:?}"),
            }
            assert_eq!(latch.consume(1), Some(READY));
        });
    }

    /// Two fires race (a completion and a deadline, or a wake and a stop):
    /// exactly one is delivered.
    #[test]
    fn racing_fires_deliver_once() {
        loom::model(|| {
            let latch = Arc::new(Latch::new());
            latch.arm(1).unwrap();
            assert_eq!(latch.try_park(1), ParkCas::Parked);
            let other = {
                let latch = Arc::clone(&latch);
                thread::spawn(move || latch.fire_stop())
            };
            let mine = latch.fire(1, READY);
            let theirs = other.join().unwrap();
            let delivered = [mine, theirs]
                .iter()
                .filter(|f| matches!(f, Fire::Delivered { .. }))
                .count();
            assert_eq!(delivered, 1);
        });
    }
}
