//! The Roc side of the boundary: allocation, faults and the engine calls.

use crate::roc_platform_abi::{self as glue, RocBox, RocList, RocListWith};
use roc_gui_wire::session::Program;
use roc_gui_workers::handles::token::Token;
use roc_gui_workers::requests::Entries;
use roc_gui_workers::{calls, handles, job};
use std::alloc::{Layout, alloc, dealloc, handle_alloc_error, realloc};
use std::ffi::c_void;
use std::ptr::{NonNull, copy_nonoverlapping};
use std::sync::atomic::{AtomicU64, Ordering};

pub type Bytes = RocListWith<u8, false>;
type Handles = RocList<*mut u64>;
type Step = glue::AnonStruct7c0e3d2acda9b15f;

const WORD: usize = size_of::<usize>();

/// Allocator calls of the page's code since the process started. Jobs count
/// their own.
pub static ALLOCATIONS: AtomicU64 = AtomicU64::new(0);
pub static FREES: AtomicU64 = AtomicU64::new(0);

/// The words before every Roc allocation. Roc frees by address alone.
#[derive(Clone, Copy)]
#[repr(C)]
struct Header {
    size: usize,
    alignment: usize,
}

fn layout(size: usize, alignment: usize) -> (Layout, usize) {
    let alignment = alignment.max(align_of::<Header>());
    let front = size_of::<Header>().next_multiple_of(alignment);
    let layout = size
        .max(1)
        .checked_add(front)
        .and_then(|total| Layout::from_size_align(total, alignment).ok());
    (
        layout.expect("Roc asked for an impossible allocation"),
        front,
    )
}

#[unsafe(no_mangle)]
extern "C" fn roc_alloc(size: usize, alignment: usize) -> *mut c_void {
    if let Some(address) = job::alloc(size, alignment) {
        return address.as_ptr().cast();
    }
    ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
    let (layout, front) = layout(size, alignment);
    // SAFETY: the layout has a size above zero, and `front` leaves room for
    // the header just before an address with the asked alignment.
    unsafe {
        let base = alloc(layout);
        if base.is_null() {
            handle_alloc_error(layout);
        }
        let result = base.add(front);
        result
            .cast::<Header>()
            .sub(1)
            .write(Header { size, alignment });
        result.cast()
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn roc_dealloc(ptr: *mut c_void, _alignment: usize) {
    let Some(address) = NonNull::new(ptr.cast::<u8>()) else {
        return;
    };
    if handles::is_box(ptr.addr()) {
        return handles::drop_box(ptr.addr());
    }
    // SAFETY: Roc frees in a job what the job allocated.
    if unsafe { job::free(address) } {
        return;
    }
    FREES.fetch_add(1, Ordering::Relaxed);
    // SAFETY: Roc passes an address that `roc_alloc` or `roc_realloc` gave.
    unsafe {
        let header = ptr.cast::<Header>().sub(1).read();
        let (layout, front) = layout(header.size, header.alignment);
        dealloc(ptr.cast::<u8>().sub(front), layout);
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn roc_realloc(ptr: *mut c_void, size: usize, alignment: usize) -> *mut c_void {
    let Some(address) = NonNull::new(ptr.cast::<u8>()) else {
        return roc_alloc(size, alignment);
    };
    // SAFETY: as for `roc_dealloc`.
    if let Some(address) = unsafe { job::realloc(address, size, alignment) } {
        return address.as_ptr().cast();
    }
    // SAFETY: as for `roc_dealloc`. An unchanged alignment keeps the header
    // at the same offset, so the bytes can move as one block.
    unsafe {
        let header = ptr.cast::<Header>().sub(1).read();
        if header.alignment != alignment {
            let next = roc_alloc(size, alignment);
            copy_nonoverlapping(ptr.cast::<u8>(), next.cast(), header.size.min(size));
            roc_dealloc(ptr, header.alignment);
            return next;
        }
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        FREES.fetch_add(1, Ordering::Relaxed);
        let (old, front) = layout(header.size, alignment);
        let (new, _) = layout(size, alignment);
        let base = realloc(ptr.cast::<u8>().sub(front), old, new.size());
        if base.is_null() {
            handle_alloc_error(new);
        }
        let result = base.add(front);
        result
            .cast::<Header>()
            .sub(1)
            .write(Header { size, alignment });
        result.cast()
    }
}

/// Borrowed, because a job that ends here drops nothing.
///
/// # Safety
/// `ptr` and `len` name bytes that live as long as the answer is used.
unsafe fn message<'a>(ptr: *const u8, len: usize) -> &'a str {
    if len == 0 || ptr.is_null() {
        return "";
    }
    // SAFETY: the caller's promise.
    std::str::from_utf8(unsafe { std::slice::from_raw_parts(ptr, len) })
        .unwrap_or("a message that is not UTF-8")
}

#[unsafe(no_mangle)]
unsafe extern "C" fn roc_dbg(ptr: *const u8, len: usize) {
    // SAFETY: Roc passes a buffer that lives for this call.
    eprintln!("[dbg] {}", unsafe { message(ptr, len) });
}

#[unsafe(no_mangle)]
unsafe extern "C" fn roc_expect_failed(ptr: *const u8, len: usize) {
    // SAFETY: as for `roc_dbg`.
    let message = unsafe { message(ptr, len) };
    calls::expect_failed(message);
    eprintln!("[expect failed] {message}");
}

#[unsafe(no_mangle)]
unsafe extern "C" fn roc_crashed(ptr: *const u8, len: usize) -> ! {
    // SAFETY: as for `roc_dbg`.
    let message = unsafe { message(ptr, len) };
    // A crash in a job ends that job alone.
    calls::crash(message);
    eprintln!("Roc crashed: {message}");
    // Roc's frames can't be unwound, so the process ends here.
    std::process::exit(crate::EXIT_FAULT)
}

fn empty<T, const COUNTED: bool>() -> RocListWith<T, COUNTED> {
    RocListWith {
        elements: std::ptr::null_mut(),
        length: 0,
        capacity_or_alloc_ptr: 0,
    }
}

/// A fresh list that the callee owns.
pub fn list(bytes: &[u8]) -> Bytes {
    if bytes.is_empty() {
        return empty();
    }
    // SAFETY: a list of plain elements is one word of reference count and
    // then the elements.
    unsafe {
        let base = roc_alloc(WORD + bytes.len(), WORD).cast::<u8>();
        base.cast::<usize>().write(1);
        let elements = base.add(WORD);
        copy_nonoverlapping(bytes.as_ptr(), elements, bytes.len());
        RocListWith {
            elements,
            length: bytes.len(),
            capacity_or_alloc_ptr: bytes.len() << 1,
        }
    }
}

/// A list of `Box(U64)` tokens that the callee owns.
fn tokens(held: &[u64]) -> Handles {
    if held.is_empty() {
        return empty();
    }
    // SAFETY: a list of counted elements stores its length and reference
    // count before them. The host opened each handle and
    // gives its box to one list only.
    unsafe {
        let base = roc_alloc((2 + held.len()) * WORD, WORD).cast::<usize>();
        base.write(held.len());
        base.add(1).write(1);
        let elements = base.add(2).cast::<*mut u64>();
        for (index, &token) in held.iter().enumerate() {
            elements.add(index).write(handles::boxed(Token(token)));
        }
        RocListWith {
            elements,
            length: held.len(),
            capacity_or_alloc_ptr: held.len() << 1,
        }
    }
}

pub fn bytes(list: &Bytes) -> &[u8] {
    if list.length == 0 {
        return &[];
    }
    // SAFETY: a list that the host holds stays live and unshared until the
    // host gives it away.
    unsafe { std::slice::from_raw_parts(list.elements, list.length) }
}

/// Copy an owned list out and release it.
pub fn take(list: Bytes) -> Vec<u8> {
    let out = bytes(&list).to_vec();
    release(list);
    out
}

/// Give up one reference to a list of plain elements.
pub fn release(list: Bytes) {
    let elements = if list.capacity_or_alloc_ptr & 1 == 0 {
        list.elements
    } else {
        // A slice of another list names that list's allocation.
        std::ptr::with_exposed_provenance_mut(list.capacity_or_alloc_ptr & !1)
    };
    if elements.is_null() {
        return;
    }
    // SAFETY: the count is the word before the elements. A count of zero or
    // less is static data. No other thread holds a page list.
    unsafe {
        let count = elements.cast::<isize>().sub(1);
        match count.read() {
            shared if shared > 1 => count.write(shared - 1),
            1 => roc_dealloc(count.cast(), WORD),
            _ => {}
        }
    }
}

pub fn version() -> u32 {
    // SAFETY: the entry takes nothing and needs no mounted state.
    unsafe { glue::roc_engine_version() }
}

/// The program's declaration sections.
pub fn declarations() -> Vec<u8> {
    // SAFETY: as for `version`. The answer is ours.
    take(unsafe { glue::roc_engine_keys() })
}

/// The sealed grants, or the sentence that says why they can't be sealed.
pub fn grants() -> Result<Vec<u8>, String> {
    // SAFETY: as for `declarations`.
    let sealed = take(unsafe { glue::roc_engine_grants() });
    match sealed.split_first() {
        Some((0, table)) => Ok(table.to_vec()),
        Some((1, problem)) => Err(String::from_utf8_lossy(problem).into_owned()),
        _ => Err("the program answered malformed grants".into()),
    }
}

/// Run the registration of every granted service.
pub fn register_grants() {
    // SAFETY: called once, on the main thread, before mount.
    unsafe { glue::roc_engine_register_grants() }
}

/// The program's code for jobs.
pub struct Jobs;

fn tokens_of(handles: &[Token]) -> Handles {
    // A job that ends here must drop nothing, so this makes no vector.
    // SAFETY: a token is a transparent number.
    tokens(unsafe { std::slice::from_raw_parts(handles.as_ptr().cast::<u64>(), handles.len()) })
}

impl Entries for Jobs {
    fn work(&self, payload: &[u8], handles: &[Token]) -> Vec<u8> {
        // SAFETY: both lists are fresh and move into Roc. The answer is ours.
        take(unsafe { glue::roc_engine_work(list(payload), tokens_of(handles)) })
    }

    fn prepare(&self, payload: &[u8], handles: &[Token]) -> (bool, *mut c_void) {
        // SAFETY: as for `work`.
        let made = unsafe { glue::roc_engine_prepare(list(payload), tokens_of(handles)) };
        (made.failed, made.held.cast())
    }

    unsafe fn ask(
        &self,
        state: *mut c_void,
        payload: &[u8],
        handles: &[Token],
    ) -> (*mut c_void, Vec<u8>) {
        // SAFETY: as for `work`. The caller gives the state, which moves in
        // and out again.
        let answered =
            unsafe { glue::roc_engine_ask(state.cast(), list(payload), tokens_of(handles)) };
        (answered.held.cast(), take(answered.out))
    }
}

/// The mounted program. Roc owns what is inside `state`; the host lends the
/// two buffers back on each call so that a settled application allocates
/// none.
#[derive(Default)]
pub struct Engine {
    held: Option<Held>,
}

struct Held {
    state: RocBox,
    cmds: Bytes,
    work: Bytes,
}

impl Engine {
    fn take(&mut self) -> Held {
        self.held
            .take()
            .expect("the engine is called after mount and never from inside itself")
    }

    fn keep(&mut self, step: Step) -> Vec<u8> {
        let batch = bytes(&step.cmds).to_vec();
        self.held = Some(Held {
            state: step.state,
            cmds: step.cmds,
            work: step.work,
        });
        batch
    }
}

impl Program for Engine {
    fn mount(&mut self, boot: &[u8]) -> Vec<u8> {
        assert!(self.held.is_none(), "a program mounts once");
        // SAFETY: the boot list is fresh and moves into Roc.
        let step = unsafe { glue::roc_engine_init(list(boot)) };
        self.keep(step)
    }

    fn event(&mut self, node: u32, handler: u32, payload: &[u8]) -> Vec<u8> {
        let Held { state, cmds, work } = self.take();
        // SAFETY: the last call gave us the state and both buffers, and they
        // move back into Roc here.
        let step =
            unsafe { glue::roc_engine_event(state, cmds, work, node, handler, list(payload)) };
        self.keep(step)
    }

    fn handles(&mut self, node: u32, handler: u32, record: &[u8], handles: &[u64]) -> Vec<u8> {
        let Held { state, cmds, work } = self.take();
        // SAFETY: as for `event`. The boxes move in too.
        let step = unsafe {
            glue::roc_engine_handles(
                state,
                cmds,
                work,
                node,
                handler,
                list(record),
                tokens(handles),
            )
        };
        self.keep(step)
    }

    fn collect(&mut self, id: u64, record: &[u8], handles: &[u64]) {
        let held = self.take();
        // SAFETY: only the state moves in and back out.
        let state =
            unsafe { glue::roc_engine_collect(held.state, id, list(record), tokens(handles)) };
        self.held = Some(Held { state, ..held });
    }

    fn settle(&mut self) -> Vec<u8> {
        let Held { state, cmds, work } = self.take();
        // SAFETY: as for `event`.
        let step = unsafe { glue::roc_engine_settle(state, cmds, work) };
        self.keep(step)
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        if let Some(Held { state, cmds, work }) = self.held.take() {
            // SAFETY: teardown consumes what we still own.
            unsafe { glue::roc_engine_drop(state, cmds, work) };
        }
    }
}
