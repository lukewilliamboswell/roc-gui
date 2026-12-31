//! What the operating system says of this process and this machine. Nothing
//! here names a person, a place or one particular machine.

use sha2::{Digest, Sha256};
use std::io::Read;

/// `None` is what this system did not say.
#[derive(Clone, Copy, Debug, Default)]
pub struct Usage {
    pub resident_bytes: Option<u64>,
    pub peak_resident_bytes: Option<u64>,
    /// Processor time of every thread, in the program and in the system.
    pub cpu_ns: Option<u64>,
}

/// What a comparison needs to know of the build and the machine.
pub fn identity() -> Vec<(&'static str, String)> {
    let mut out = vec![
        ("target_os", std::env::consts::OS.into()),
        ("target_arch", std::env::consts::ARCH.into()),
        (
            "host_profile",
            if cfg!(debug_assertions) {
                "debug"
            } else {
                "release"
            }
            .into(),
        ),
    ];
    if let Ok(count) = std::thread::available_parallelism() {
        out.push(("processors", count.to_string()));
    }
    if let Some(model) = cpu_model() {
        out.push(("processor", model));
    }
    if let Some(hash) = program_hash() {
        out.push(("program_sha256", hash));
    }
    out
}

/// Tells two builds of an application apart.
fn program_hash() -> Option<String> {
    let mut file = std::fs::File::open(std::env::current_exe().ok()?).ok()?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 1 << 16];
    loop {
        match file.read(&mut buffer).ok()? {
            0 => return Some(format!("{:x}", hash.finalize())),
            count => hash.update(&buffer[..count]),
        }
    }
}

#[cfg(target_os = "linux")]
fn cpu_model() -> Option<String> {
    std::fs::read_to_string("/proc/cpuinfo")
        .ok()?
        .lines()
        .find_map(|line| line.strip_prefix("model name\t:"))
        .and_then(readable)
}

/// The processor's own brand string, which is what Linux reports.
#[cfg(all(not(target_os = "linux"), target_arch = "x86_64"))]
fn cpu_model() -> Option<String> {
    use std::arch::x86_64::__cpuid;
    if __cpuid(0x8000_0000).eax < 0x8000_0004 {
        return None;
    }
    let bytes: Vec<u8> = (0x8000_0002..=0x8000_0004)
        .map(|leaf| __cpuid(leaf))
        .flat_map(|part| [part.eax, part.ebx, part.ecx, part.edx])
        .flat_map(u32::to_le_bytes)
        .collect();
    readable(&String::from_utf8_lossy(&bytes))
}

#[cfg(all(target_os = "macos", not(target_arch = "x86_64")))]
fn cpu_model() -> Option<String> {
    let mut bytes = [0u8; 256];
    let mut length = bytes.len();
    // SAFETY: the buffer holds `length` bytes, and the kernel writes at most
    // that many and says how many it wrote.
    let result = unsafe {
        libc::sysctlbyname(
            c"machdep.cpu.brand_string".as_ptr(),
            bytes.as_mut_ptr().cast(),
            &mut length,
            std::ptr::null_mut(),
            0,
        )
    };
    (result == 0)
        .then(|| String::from_utf8_lossy(&bytes[..length]).into_owned())
        .and_then(|text| readable(&text))
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_arch = "x86_64")))]
fn cpu_model() -> Option<String> {
    None
}

fn readable(text: &str) -> Option<String> {
    let text = text.trim_matches(['\0', ' ', '\t']);
    (!text.is_empty()).then(|| text.chars().take(128).collect())
}

/// What the process uses now. A system counts the peak now and then, so it can
/// be behind what is resident.
pub fn usage() -> Usage {
    let used = measured();
    Usage {
        peak_resident_bytes: used.peak_resident_bytes.max(used.resident_bytes),
        ..used
    }
}

#[cfg(unix)]
fn measured() -> Usage {
    let mut used = std::mem::MaybeUninit::<libc::rusage>::zeroed();
    // SAFETY: the call fills the struct when it answers 0, and zeroes are a
    // valid `rusage` too.
    let used = unsafe {
        (libc::getrusage(libc::RUSAGE_SELF, used.as_mut_ptr()) == 0).then(|| used.assume_init())
    };
    let ns = |time: libc::timeval| time.tv_sec as u64 * 1_000_000_000 + time.tv_usec as u64 * 1_000;
    // Darwin counts bytes, and everyone else kibibytes.
    let unit = if cfg!(target_os = "macos") { 1 } else { 1024 };
    Usage {
        resident_bytes: resident_bytes(),
        peak_resident_bytes: used.map(|used| used.ru_maxrss as u64 * unit),
        cpu_ns: used.map(|used| ns(used.ru_utime) + ns(used.ru_stime)),
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn resident_bytes() -> Option<u64> {
    let pages: u64 = std::fs::read_to_string("/proc/self/statm")
        .ok()?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()?;
    // SAFETY: `sysconf` reads one constant.
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    Some(pages * u64::try_from(page).ok()?)
}

#[cfg(target_os = "macos")]
fn resident_bytes() -> Option<u64> {
    // SAFETY: `info` is a `mach_task_basic_info` of `count` natural words,
    // and zeroes are a valid one.
    #[allow(deprecated)]
    unsafe {
        let mut info = std::mem::zeroed::<libc::mach_task_basic_info>();
        let mut count = libc::MACH_TASK_BASIC_INFO_COUNT;
        let result = libc::task_info(
            libc::mach_task_self(),
            libc::MACH_TASK_BASIC_INFO,
            (&raw mut info).cast(),
            &mut count,
        );
        (result == libc::KERN_SUCCESS).then_some(info.resident_size)
    }
}

#[cfg(windows)]
fn measured() -> Usage {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    // SAFETY: both calls fill structs that zeroes are valid for, and answer
    // zero when they did not.
    let (memory, times) = unsafe {
        let mut memory = std::mem::zeroed::<PROCESS_MEMORY_COUNTERS>();
        memory.cb = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        let known = K32GetProcessMemoryInfo(GetCurrentProcess(), &mut memory, memory.cb) != 0;
        let mut times = std::mem::zeroed::<[FILETIME; 4]>();
        let [created, exited, kernel, user] = &mut times;
        let timed = GetProcessTimes(GetCurrentProcess(), created, exited, kernel, user) != 0;
        (known.then_some(memory), timed.then_some(times))
    };
    // Windows counts these in units of 100 nanoseconds.
    let ns = |time: FILETIME| {
        (u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime)) * 100
    };
    Usage {
        resident_bytes: memory.map(|memory| memory.WorkingSetSize as u64),
        peak_resident_bytes: memory.map(|memory| memory.PeakWorkingSetSize as u64),
        cpu_ns: times.map(|times| ns(times[2]) + ns(times[3])),
    }
}
