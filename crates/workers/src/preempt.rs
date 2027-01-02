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
//! On Linux and macOS the signal is `SIGURG`, which does nothing by default and
//! which nothing else here uses. On Windows it is a special user APC. That runs
//! at any instruction too, gets the registers, and has them put back when it
//! returns. Windows 10 has none, so there a job gives way only where it
//! allocates or calls the host.

#[cfg(any(
    all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ),
    all(target_os = "macos", target_arch = "aarch64")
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
            self.0.store(thread as u64, Ordering::Release);
        }

        /// The pool joins its threads after its last tick, so the thread lives.
        pub(crate) fn interrupt(&self) {
            let thread = self.0.load(Ordering::Acquire);
            if thread != 0 {
                // SAFETY: a live thread, and a signal that has a handler.
                unsafe { libc::pthread_kill(thread as libc::pthread_t, SIGNAL) };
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
        #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
        let at = machine.pc as usize;
        // SAFETY: here the context has a pointer to the registers.
        #[cfg(target_os = "macos")]
        let at = unsafe { (**machine).__ss.__pc } as usize;
        // The threads began after the list was made.
        let is_own = CODE
            .get()
            .is_some_and(|code| code.iter().any(|range| range.contains(&at)));
        if !is_own {
            return;
        }
        // SAFETY: each thread has a number of its own for the last error.
        let error = unsafe { *last_error() };
        job::interrupted();
        // SAFETY: as above. A job stays on its thread.
        unsafe { *last_error() = error };
    }

    #[cfg(target_os = "linux")]
    use libc::__errno_location as last_error;
    #[cfg(target_os = "macos")]
    use libc::__error as last_error;

    /// The executable segments of the program. Roc's code has one of its own
    /// beside `__TEXT`. The loader lists the libraries too.
    #[cfg(target_os = "macos")]
    fn code() -> Vec<Range<usize>> {
        const EXECUTABLE: u32 = 2;
        const SEGMENT: u32 = 0x19;
        const RUNS: u32 = 4;
        unsafe extern "C" {
            fn _dyld_image_count() -> u32;
            fn _dyld_get_image_header(index: u32) -> *const u8;
            fn _dyld_get_image_vmaddr_slide(index: u32) -> isize;
        }
        let mut out = Vec::new();
        // SAFETY: the loader keeps the header of the program, and the fields
        // are at the places that the file format gives them.
        unsafe {
            let word = |at: *const u8| at.cast::<u32>().read_unaligned();
            let long = |at: *const u8| at.cast::<u64>().read_unaligned() as usize;
            for image in 0.._dyld_image_count() {
                let header = _dyld_get_image_header(image);
                if header.is_null() || word(header.add(12)) != EXECUTABLE {
                    continue;
                }
                let mut command = header.add(32);
                for _ in 0..word(header.add(16)) {
                    // The protection that the segment begins with.
                    if word(command) == SEGMENT && word(command.add(60)) & RUNS != 0 {
                        let start = long(command.add(24))
                            .wrapping_add_signed(_dyld_get_image_vmaddr_slide(image));
                        out.push(start..start + long(command.add(32)));
                    }
                    command = command.add(word(command.add(4)) as usize);
                }
            }
        }
        out
    }

    /// The executable segments of the program, which the loader lists first.
    #[cfg(target_os = "linux")]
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

#[cfg(any(
    all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ),
    all(target_os = "macos", target_arch = "aarch64")
))]
pub(crate) use signal::Clock;

#[cfg(all(windows, target_arch = "x86_64"))]
mod apc {
    use crate::job;
    use std::ffi::c_void;
    use std::ops::Range;
    use std::ptr::null;
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use windows_sys::Win32::Foundation::{
        CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, GetLastError, HANDLE, SetLastError,
    };
    use windows_sys::Win32::System::Diagnostics::Debug::CONTEXT;
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentThread};

    /// `QUEUE_USER_APC_FLAGS_SPECIAL_USER_APC`, which waits for no alertable
    /// wait, and `QUEUE_USER_APC_CALLBACK_DATA_CONTEXT`.
    const FLAGS: u32 = 0x0000_0001 | 0x0001_0000;

    /// `APC_CALLBACK_DATA` of `processthreadsapi.h`.
    #[repr(C)]
    struct Interrupted {
        parameter: usize,
        context: *const CONTEXT,
        reserved: [usize; 2],
    }

    type Queue =
        unsafe extern "system" fn(unsafe extern "system" fn(usize), HANDLE, usize, u32) -> i32;

    /// What an interruption needs: how to ask for one, and where the program's
    /// own instructions are. Windows 10 has no way to ask.
    static SYSTEM: OnceLock<Option<(Queue, Range<usize>)>> = OnceLock::new();

    /// One thread that can be interrupted.
    #[derive(Debug, Default)]
    pub(crate) struct Clock {
        thread: AtomicUsize,
        /// An interruption that has not run yet. Asking again would queue a
        /// second one.
        asked: AtomicBool,
    }

    impl Clock {
        /// The calling thread is the one to interrupt.
        pub(crate) fn begin(&self) {
            if SYSTEM.get_or_init(system).is_none() {
                return;
            }
            let mut thread: HANDLE = std::ptr::null_mut();
            // SAFETY: it makes a handle of the calling thread, which `drop` closes.
            let made = unsafe {
                let process = GetCurrentProcess();
                let own = GetCurrentThread();
                DuplicateHandle(
                    process,
                    own,
                    process,
                    &raw mut thread,
                    0,
                    0,
                    DUPLICATE_SAME_ACCESS,
                )
            };
            if made != 0 {
                self.thread.store(thread as usize, Ordering::Release);
            }
        }

        /// The pool joins its threads after its last tick, so the thread lives,
        /// and the clock lives longer than what it asks for.
        pub(crate) fn interrupt(&self) {
            let thread = self.thread.load(Ordering::Acquire);
            let Some(Some((queue, _))) = SYSTEM.get() else {
                return;
            };
            if thread == 0 || self.asked.swap(true, Ordering::AcqRel) {
                return;
            }
            let own = (&raw const self.asked) as usize;
            // SAFETY: a live thread, and a routine of the right type.
            if unsafe { queue(handle, thread as HANDLE, own, FLAGS) } == 0 {
                self.asked.store(false, Ordering::Release);
            }
        }
    }

    impl Drop for Clock {
        fn drop(&mut self) {
            let thread = *self.thread.get_mut();
            if thread != 0 {
                // SAFETY: `begin` made it, and nobody else closes it.
                unsafe { CloseHandle(thread as HANDLE) };
            }
        }
    }

    unsafe extern "system" fn handle(data: usize) {
        // SAFETY: Windows gives the data and the context of the interrupted
        // code, and the clock outlives its thread.
        let (asked, at) = unsafe {
            let data = &*(data as *const Interrupted);
            let at = data.context.as_ref().map(|context| context.Rip as usize);
            (&*(data.parameter as *const AtomicBool), at)
        };
        // The job may never come back from here.
        asked.store(false, Ordering::Release);
        let is_own =
            matches!((SYSTEM.get(), at), (Some(Some((_, code))), Some(at)) if code.contains(&at));
        if !is_own {
            return;
        }
        // SAFETY: each thread has a number of its own for the last error, and a
        // job stays on its thread.
        let error = unsafe { GetLastError() };
        job::interrupted();
        // SAFETY: as above.
        unsafe { SetLastError(error) };
    }

    fn system() -> Option<(Queue, Range<usize>)> {
        // SAFETY: both modules stay loaded. The function has the type that its
        // documentation gives. The header of the program says where its size is.
        unsafe {
            let kernel = GetModuleHandleW(windows_sys::core::w!("kernel32.dll"));
            let queue = GetProcAddress(kernel, c"QueueUserAPC2".as_ptr().cast())?;
            let queue = std::mem::transmute::<unsafe extern "system" fn() -> isize, Queue>(queue);
            let start = GetModuleHandleW(null()).cast::<c_void>() as usize;
            let word = |at: usize| (at as *const u32).read_unaligned() as usize;
            let header = start + word(start + 0x3c);
            Some((queue, start..start + word(header + 0x50)))
        }
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
pub(crate) use apc::Clock;

/// Here a job gives way only where it allocates or calls the host.
#[cfg(not(any(
    all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ),
    all(target_os = "macos", target_arch = "aarch64"),
    all(windows, target_arch = "x86_64")
)))]
#[derive(Debug, Default)]
pub(crate) struct Clock;

#[cfg(not(any(
    all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ),
    all(target_os = "macos", target_arch = "aarch64"),
    all(windows, target_arch = "x86_64")
)))]
impl Clock {
    pub(crate) fn begin(&self) {}

    pub(crate) fn interrupt(&self) {}
}
