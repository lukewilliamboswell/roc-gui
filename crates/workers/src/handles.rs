//! Resources of the host that Roc holds as `Box(U64)`.
//!
//! Each box is a slot in one reserved range of addresses: the reference count,
//! then the token. When Roc frees the box, its address says that it is a slot,
//! and the slot is marked. Its owner retires it once nothing can still name it,
//! and one thread then destroys the resource.

use crate::lock;
use roc_gui_handles::heap::Heap;
use roc_gui_handles::memory::{
    CommitFailed, RESERVATION_BYTES, SLOT_BYTES, SlotMemory, locate, slot_offset,
};
use roc_gui_handles::reap::ReaperSignal;
use roc_gui_handles::slot::{Destroy, KindSpec, Owner, RequestKey, Sharing};
use roc_gui_handles::table::{KindTable, Refused, SendRefused};
use roc_gui_handles::token::{Kind, Token};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex};
use std::time::{Duration, Instant};

pub use roc_gui_handles::ledger::{Ledger, OwnerLedger};
pub use roc_gui_handles::{slot, table, token};

/// The start of the range, or zero while nothing is reserved.
static BASE: AtomicUsize = AtomicUsize::new(0);

struct Reservation {
    base: usize,
}

#[cfg(unix)]
impl Reservation {
    fn reserve() -> Self {
        // SAFETY: a new private mapping changes nothing that exists. Without
        // access it takes no memory.
        let base = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                RESERVATION_BYTES,
                libc::PROT_NONE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE,
                -1,
                0,
            )
        };
        assert!(
            base != libc::MAP_FAILED,
            "the system has no addresses for handles: {}",
            std::io::Error::last_os_error()
        );
        Self {
            base: base as usize,
        }
    }

    fn open(&self, start: usize, bytes: usize) -> bool {
        // SAFETY: the range lies in our own mapping.
        unsafe { libc::mprotect(start as *mut _, bytes, libc::PROT_READ | libc::PROT_WRITE) == 0 }
    }
}

#[cfg(windows)]
impl Reservation {
    fn reserve() -> Self {
        use windows_sys::Win32::System::Memory::{MEM_RESERVE, PAGE_NOACCESS, VirtualAlloc};
        // SAFETY: reserving addresses takes no memory and changes nothing.
        let base = unsafe {
            VirtualAlloc(
                std::ptr::null(),
                RESERVATION_BYTES,
                MEM_RESERVE,
                PAGE_NOACCESS,
            )
        };
        assert!(!base.is_null(), "the system has no addresses for handles");
        Self {
            base: base as usize,
        }
    }

    fn open(&self, start: usize, bytes: usize) -> bool {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, PAGE_READWRITE, VirtualAlloc};
        // SAFETY: the range lies in our own reservation. Committing twice
        // changes nothing.
        !unsafe { VirtualAlloc(start as *const _, bytes, MEM_COMMIT, PAGE_READWRITE) }.is_null()
    }
}

/// The boxes are in the memory of the application's own module, so nothing here
/// is reserved. The module names the boxes that Roc frees by their tokens.
#[cfg(target_family = "wasm")]
impl Reservation {
    fn reserve() -> Self {
        Self { base: 0 }
    }

    fn open(&self, _: usize, _: usize) -> bool {
        true
    }
}

impl SlotMemory for Reservation {
    fn base(&self) -> usize {
        self.base
    }

    fn len(&self) -> usize {
        RESERVATION_BYTES
    }

    fn commit(&self, kind: Kind, slots: u32) -> Result<(), CommitFailed> {
        let start = self.base + slot_offset(kind, 0);
        if self.open(start, slots as usize * SLOT_BYTES) {
            Ok(())
        } else {
            Err(CommitFailed)
        }
    }
}

/// The reaper sleeps until something is retired.
#[derive(Default)]
struct Reaper {
    retired: AtomicBool,
    asleep: Mutex<()>,
    wake: Condvar,
}

impl ReaperSignal for Reaper {
    fn notify(&self) {
        self.retired.store(true, Ordering::Release);
        // Taking the lock keeps the wake from falling between the reaper's
        // look and its sleep.
        drop(lock(&self.asleep));
        self.wake.notify_one();
    }
}

struct Shell {
    heap: Arc<Heap>,
    memory: Arc<Reservation>,
}

static SHELL: LazyLock<Shell> = LazyLock::new(|| {
    let memory = Arc::new(Reservation::reserve());
    let reaper = Arc::new(Reaper::default());
    let heap = Arc::new(Heap::new(reaper.clone()));
    BASE.store(memory.base, Ordering::Release);
    // A page has no such thread, so `publish_page` reaps there.
    #[cfg(not(target_family = "wasm"))]
    reap_from_now_on(heap.clone(), reaper);
    Shell { heap, memory }
});

#[cfg(not(target_family = "wasm"))]
fn reap_from_now_on(retired: Arc<Heap>, reaper: Arc<Reaper>) {
    let started = std::thread::Builder::new()
        .name("handles".into())
        .spawn(move || {
            loop {
                let mut guard = lock(&reaper.asleep);
                while !reaper.retired.swap(false, Ordering::AcqRel) {
                    guard = reaper
                        .wake
                        .wait(guard)
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                }
                drop(guard);
                while retired.has_retirements() {
                    retired.reap();
                }
            }
        });
    if let Err(error) = started {
        panic!("the system starts no thread for handles: {error}");
    }
}

pub fn heap() -> &'static Arc<Heap> {
    &SHELL.heap
}

/// A new kind of resource. Call it once for each kind number.
pub fn register<T: Destroy + 'static>(spec: KindSpec) -> Arc<KindTable<T>> {
    let table = Arc::new(KindTable::new(spec, SHELL.memory.clone()));
    SHELL.heap.register(table.clone());
    table
}

/// The box of a new handle, as Roc holds it.
pub fn boxed(token: Token) -> *mut u64 {
    let slot = SHELL.memory.base + slot_offset(token.kind(), token.index());
    // SAFETY: the table opened the slot's memory before it gave the token, and
    // nobody else has the slot.
    unsafe {
        let slot = slot as *mut u64;
        slot.cast::<usize>().write(1);
        slot.add(1).write(token.0);
        slot.add(1)
    }
}

/// Whether Roc allocates this address as a handle's box.
pub fn is_box(address: usize) -> bool {
    let base = BASE.load(Ordering::Relaxed);
    base != 0 && address.wrapping_sub(base) < RESERVATION_BYTES
}

/// Roc has freed the box at `address`.
pub fn drop_box(address: usize) {
    let offset = address.wrapping_sub(BASE.load(Ordering::Relaxed));
    let slot = locate(offset).expect("Roc frees a handle at its start");
    match heap().drop_box(slot.0, slot.1) {
        #[cfg(not(target_family = "wasm"))]
        Ok(_) => crate::job::dropped_handle(),
        #[cfg(target_family = "wasm")]
        Ok(_) => {}
        Err(error) => panic!(
            "Roc freed a handle of kind {} twice: it is {:?}",
            slot.0.0, error.state
        ),
    }
}

/// Roc has freed the box of `token`, in a module with memory of its own.
#[cfg(target_family = "wasm")]
pub fn drop_token(token: Token) -> Result<(), String> {
    match heap().drop_box(token.kind(), token.index()) {
        Ok(_) => Ok(()),
        Err(error) => Err(format!("a freed handle is {:?}", error.state)),
    }
}

/// The page's effects are done, so nothing names the handles that it dropped.
#[cfg(target_family = "wasm")]
pub fn publish_page() {
    heap().publish_page();
    while heap().has_retirements() {
        heap().reap();
    }
}

/// The page's effects are done, so nothing names the handles that it dropped.
#[cfg(not(target_family = "wasm"))]
pub fn publish_page() {
    if BASE.load(Ordering::Relaxed) != 0 {
        heap().publish_page();
    }
}

/// Handles that the page will get. They are closed if it never does.
#[derive(Debug, Default)]
pub struct PageHandles(Vec<Token>);

impl PageHandles {
    /// Pass a handle of `from` on to the page.
    pub fn pass(&mut self, token: Token, from: Owner) -> Result<(), SendRefused> {
        let kind = heap()
            .kind(token.kind())
            .ok_or(SendRefused::Unusable(table::Unusable::WrongKind))?;
        self.0
            .push(kind.pass_to(token, &|owner| owner == from, Owner::Page)?);
        Ok(())
    }

    /// Open a handle for the page.
    pub fn mint<T: Destroy + 'static>(
        &mut self,
        table: &KindTable<T>,
        resource: T,
    ) -> Result<(), Refused<T>> {
        self.0.push(table.mint(Owner::Page, resource)?);
        Ok(())
    }

    pub fn tokens(&self) -> &[Token] {
        &self.0
    }

    /// The tokens, which the page's boxes hold from now on.
    pub fn give(mut self) -> Vec<u64> {
        self.0.drain(..).map(|token| token.0).collect()
    }
}

impl Drop for PageHandles {
    fn drop(&mut self) {
        for token in &self.0 {
            heap().retire_owned(token.slot_ref(), Owner::Page);
        }
    }
}

/// An owner of its own for what a job opens.
pub fn new_owner() -> Owner {
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    Owner::Attempt(slot::AttemptKey {
        request: RequestKey(0),
        generation: NEXT.fetch_add(1, Ordering::Relaxed) as u64,
    })
}

/// How a kind behaves that only one holder can use.
pub fn exclusive(kind: u8, most: u32, most_for_one: u32) -> KindSpec {
    KindSpec {
        kind: Kind(kind),
        global_cap: most,
        per_owner_cap: most_for_one,
        sharing: Sharing::Exclusive,
    }
}

/// Resources that are open: for each kind that has any, its number and how
/// many.
pub fn open() -> Vec<(u8, u32)> {
    // A page's module reserves no addresses, so its base is always 0.
    if cfg!(not(target_family = "wasm")) && BASE.load(Ordering::Relaxed) == 0 {
        return Vec::new();
    }
    heap()
        .report()
        .into_iter()
        .filter(|(_, counts)| counts.resources > 0)
        .map(|(kind, counts)| (kind.0, counts.resources))
        .collect()
}

/// Let the resources that were given up be destroyed, for at most `patience`.
/// Answers what is still open.
pub fn settle(patience: Duration) -> Vec<(u8, u32)> {
    let until = Instant::now() + patience;
    loop {
        publish_page();
        let left = open();
        if left.is_empty() || Instant::now() >= until {
            return left;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}
