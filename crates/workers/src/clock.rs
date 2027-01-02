//! The clock of the waits: nanoseconds since the first look at it.

use roc_gui_reactor::time::{Deadline, Nanos};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

static ORIGIN: LazyLock<Instant> = LazyLock::new(Instant::now);

pub fn now() -> Nanos {
    at(Instant::now())
}

pub fn at(instant: Instant) -> Nanos {
    Nanos(u64::try_from(instant.saturating_duration_since(*ORIGIN).as_nanos()).unwrap_or(u64::MAX))
}

/// A deadline this far from now. A wait too long to count never ends by time.
pub fn after(wait: Duration) -> Deadline {
    let wait = u64::try_from(wait.as_nanos()).unwrap_or(u64::MAX);
    Deadline(Nanos(now().0.saturating_add(wait)))
}
