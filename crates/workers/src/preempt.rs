//! How a job that never calls the host gives way.
//!
//! The thread that ends waits sends a signal to a thread whose job has run too
//! long. The kernel puts every register of the job onto the job's own stack and
//! calls the handler there. The handler leaves the thread as a hosted call
//! does. When the job gets the thread back, the handler returns and the kernel
//! puts the registers back.
//!
//! A job can lose its thread in the middle of an instruction stream only when
//! nothing is half done. So the handler does nothing unless both are true:
//!
//! - The job is not in the host's code. Every way from Roc into the host counts
//!   itself in the job's frame first, which is what [`job::interrupted`] reads.
//! - The instruction belongs to the program itself, not to a shared library.
//!   Roc calls some functions of the C library directly, such as `memcpy`, and
//!   the first call of each runs the loader, which has locks.
//!
//! The signal is `SIGURG`, which does nothing by default and which nothing else
//! here uses.

#[cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
mod signal {
    use crate::job;
    use std::ffi::{c_int, c_void};
    use std::ops::Range;
    use std::ptr::null_mut;
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU64, Ordering};

    const SIGNAL: c_int = libc::SIGURG;

    /// Where the program's own instructions are.
    static CODE: OnceLock<Vec<Range<usize>>> = OnceLock::new();

    /// One thread that can be interrupted.
    #[derive(Debug, Default)]
    pub(crate) struct Clock(AtomicU64);

    impl Clock {
        /// The calling thread is the one to interrupt.
        pub(crate) fn begin(&self) {
            CODE.get_or_init(code);
            static HANDLER: OnceLock<()> = OnceLock::new();
            HANDLER.get_or_init(install);
            // SAFETY: it only names the calling thread.
            let thread = unsafe { libc::pthread_self() };
            self.0.store(thread, Ordering::Release);
        }

        /// The pool joins its threads after its last tick, so the thread lives.
        pub(crate) fn interrupt(&self) {
            let thread = self.0.load(Ordering::Acquire);
            if thread != 0 {
                // SAFETY: a live thread, and a signal that has a handler.
                unsafe { libc::pthread_kill(thread, SIGNAL) };
            }
        }
    }

    fn install() {
        // SAFETY: the action is whole, and the handler has the type that
        // `SA_SIGINFO` asks for.
        let result = unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = handle as *const () as usize;
            // The handler runs on the job's stack, because it stays there while
            // other jobs run. The mask stays as it is for the same reason: it
            // belongs to the thread.
            action.sa_flags = libc::SA_SIGINFO | libc::SA_RESTART | libc::SA_NODEFER;
            libc::sigemptyset(&raw mut action.sa_mask);
            libc::sigaction(SIGNAL, &raw const action, null_mut())
        };
        assert_eq!(result, 0, "the system takes no handler for a signal");
    }

    unsafe extern "C" fn handle(_: c_int, _: *mut libc::siginfo_t, context: *mut c_void) {
        // SAFETY: the kernel gives the context of the interrupted code.
        let machine = unsafe { &(*context.cast::<libc::ucontext_t>()).uc_mcontext };
        #[cfg(target_arch = "x86_64")]
        let at = machine.gregs[libc::REG_RIP as usize] as usize;
        #[cfg(target_arch = "aarch64")]
        let at = machine.pc as usize;
        // The threads began after the list was made.
        let is_own = CODE
            .get()
            .is_some_and(|code| code.iter().any(|range| range.contains(&at)));
        if !is_own {
            return;
        }
        // SAFETY: each thread has a number of its own for the last error.
        let error = unsafe { *libc::__errno_location() };
        job::interrupted();
        // SAFETY: as above. A job stays on its thread.
        unsafe { *libc::__errno_location() = error };
    }

    /// The executable segments of the program, which the loader lists first.
    fn code() -> Vec<Range<usize>> {
        unsafe extern "C" fn first(
            info: *mut libc::dl_phdr_info,
            _: usize,
            out: *mut c_void,
        ) -> c_int {
            // SAFETY: the loader gives a whole entry, and `out` is the vector
            // below.
            unsafe {
                let info = &*info;
                let headers =
                    std::slice::from_raw_parts(info.dlpi_phdr, usize::from(info.dlpi_phnum));
                let out = &mut *out.cast::<Vec<Range<usize>>>();
                for header in headers {
                    if header.p_type == libc::PT_LOAD && header.p_flags & libc::PF_X != 0 {
                        let start = info.dlpi_addr as usize + header.p_vaddr as usize;
                        out.push(start..start + header.p_memsz as usize);
                    }
                }
            }
            1
        }
        let mut out = Vec::new();
        // SAFETY: `first` has the right type, and `out` outlives the call.
        unsafe { libc::dl_iterate_phdr(Some(first), (&raw mut out).cast()) };
        out
    }
}

#[cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
pub(crate) use signal::Clock;

/// Here a job gives way only where it allocates or calls the host.
#[cfg(not(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
)))]
#[derive(Debug, Default)]
pub(crate) struct Clock;

#[cfg(not(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
)))]
impl Clock {
    pub(crate) fn begin(&self) {}

    pub(crate) fn interrupt(&self) {}
}
