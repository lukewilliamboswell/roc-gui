//! The stacks that jobs run on.
//!
//! A stack is address space. It takes memory only for the pages that its job
//! has touched, and gives them back when the job ends.

use crate::counters::COUNTERS;
use crate::lock;
use std::io;
use std::sync::Mutex;

/// Room for a job's own recursion: a value may nest 128 levels, and the code
/// that a development build makes for one level uses several kilobytes.
pub const STACK_BYTES: usize = 64 << 20;

/// Stacks that wait for the next job. More are given back to the system.
const SPARE: usize = 64;

static SPARES: Mutex<Vec<Stack>> = Mutex::new(Vec::new());

/// A stack, new or used before.
pub fn take() -> io::Result<Stack> {
    if let Some(stack) = lock(&SPARES).pop() {
        return Ok(stack);
    }
    let stack = Stack::reserve(STACK_BYTES)?;
    COUNTERS.stacks.add(1);
    Ok(stack)
}

/// The job on `stack` has ended.
pub fn give_back(stack: Stack) {
    stack.forget_contents();
    let mut spares = lock(&SPARES);
    if spares.len() < SPARE {
        spares.push(stack);
    }
}

#[cfg(unix)]
pub use unix::Stack;

#[cfg(unix)]
mod unix {
    use corosensei::stack::StackPointer;
    use std::io;
    use std::ptr::null_mut;

    /// An unreadable page below the stack ends the process when a job runs
    /// past the end, so it never writes on what lies there.
    #[derive(Debug)]
    pub struct Stack {
        start: usize,
        bytes: usize,
    }

    impl Stack {
        pub fn reserve(bytes: usize) -> io::Result<Self> {
            // SAFETY: a new private mapping changes nothing that exists.
            let start = unsafe {
                libc::mmap(
                    null_mut(),
                    bytes,
                    libc::PROT_READ | libc::PROT_WRITE,
                    libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE,
                    -1,
                    0,
                )
            };
            if start == libc::MAP_FAILED {
                return Err(io::Error::last_os_error());
            }
            let stack = Self {
                start: start as usize,
                bytes,
            };
            // SAFETY: both calls change only the new mapping.
            unsafe {
                if libc::mprotect(start, page(), libc::PROT_NONE) != 0 {
                    return Err(io::Error::last_os_error());
                }
                // One touched byte would otherwise take 2 MiB where huge
                // pages are always on. A system without them refuses this.
                #[cfg(target_os = "linux")]
                libc::madvise(start, bytes, libc::MADV_NOHUGEPAGE);
            }
            Ok(stack)
        }

        /// Give back the memory of the pages that were touched, but for the
        /// first, which every job uses.
        pub fn forget_contents(&self) {
            let keep = 4 * page();
            // SAFETY: nothing runs on the stack, and the range is ours. The
            // pages read as zero, or as before, when they are used again.
            unsafe {
                libc::madvise(
                    (self.start + page()) as *mut _,
                    self.bytes - page() - keep,
                    #[cfg(target_os = "linux")]
                    libc::MADV_DONTNEED,
                    #[cfg(not(target_os = "linux"))]
                    libc::MADV_FREE,
                );
            }
        }
    }

    impl Drop for Stack {
        fn drop(&mut self) {
            // SAFETY: the mapping is ours and nothing runs on it.
            unsafe { libc::munmap(self.start as *mut _, self.bytes) };
        }
    }

    // SAFETY: the mapping has a guard page at its low end and far more than
    // the smallest stack above it.
    unsafe impl corosensei::stack::Stack for Stack {
        fn base(&self) -> StackPointer {
            StackPointer::new(self.start + self.bytes).expect("a mapping is not at zero")
        }

        fn limit(&self) -> StackPointer {
            StackPointer::new(self.start).expect("a mapping is not at zero")
        }
    }

    fn page() -> usize {
        // SAFETY: a question about a constant of the system.
        usize::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).unwrap_or(4096)
    }
}

#[cfg(windows)]
pub use windows::Stack;

/// Windows grows a stack page by page itself, and its guard moves along.
#[cfg(windows)]
mod windows {
    use corosensei::stack::{DefaultStack, StackPointer, StackTebFields};
    use std::io;

    pub struct Stack(DefaultStack);

    impl Stack {
        pub fn reserve(bytes: usize) -> io::Result<Self> {
            DefaultStack::new(bytes).map(Self)
        }

        pub fn forget_contents(&self) {}
    }

    // SAFETY: every answer is the default stack's own.
    unsafe impl corosensei::stack::Stack for Stack {
        fn base(&self) -> StackPointer {
            self.0.base()
        }

        fn limit(&self) -> StackPointer {
            self.0.limit()
        }

        fn teb_fields(&self) -> StackTebFields {
            self.0.teb_fields()
        }

        fn update_teb_fields(&mut self, stack_limit: usize, guaranteed_stack_bytes: usize) {
            self.0
                .update_teb_fields(stack_limit, guaranteed_stack_bytes);
        }
    }
}
