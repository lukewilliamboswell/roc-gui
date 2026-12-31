//! Time as a number.
//!
//! The pure crates read no clock.
//! Their shell reads its monotonic clock and passes the reading in.

/// A point on the host's monotonic clock, in nanoseconds since an origin the
/// host chooses once per process. Only differences and order mean anything.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Nanos(pub u64);

/// When a wait gives up on its token and resumes the job anyway.
///
/// A wait's own deadline (for example a read timeout) is distinct from the
/// job's deadline (`Worker` `timeout`). The job's deadline stops the job; a
/// wait's deadline resumes it with [`crate::wait::WakeCause::Deadline`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Deadline(pub Nanos);
