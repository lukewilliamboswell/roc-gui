//! The part of an application's own wasm module that is not Roc. Bytes go in
//! through `reserve`, come out through `output`, and a sentence about a defect
//! waits in `fault` when a call traps.
//!
//! The page has one instance of the module. Each worker job has another one,
//! which only runs [`jobs`]. The module imports what a job needs of its web
//! worker, and nothing else.
//!
//! JavaScript calls one export at a time, so one slot holds each of these.

#[path = "../../../host/src/abi.rs"]
mod abi;
mod hosted;
mod jobs;
#[allow(clippy::all, dead_code, unused_imports, non_snake_case, unsafe_op_in_unsafe_fn)]
#[rustfmt::skip]
#[path = "../../../host/src/roc_platform_abi.rs"]
mod roc_platform_abi;

use abi::Engine;
use roc_gui_wire::session::Program;
use std::cell::RefCell;

#[derive(Default)]
struct Page {
    engine: Engine,
    /// What the next call reads.
    input: Vec<u8>,
    /// What the last call answered.
    output: Vec<u8>,
}

thread_local! {
    static PAGE: RefCell<Page> = RefCell::default();
    /// Sentences for a developer, apart from `PAGE` because Roc reports them
    /// in the middle of a call.
    static LOG: RefCell<String> = const { RefCell::new(String::new()) };
    static FAULT: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Tell a developer something that does not end the program.
fn report(kind: &str, text: &str) {
    LOG.with_borrow_mut(|log| {
        log.push_str(&format!("[{kind}] {text}"));
        log.push('\n');
    });
}

/// Keep the reason where the page can read it, and trap.
fn stop(reason: &str) -> ! {
    FAULT.with_borrow_mut(|fault| {
        if fault.is_empty() {
            fault.push_str(reason);
        }
    });
    std::process::abort()
}

/// The grant table, which the host decodes and enforces.
#[unsafe(no_mangle)]
extern "C" fn app_grant_table() {
    answer(|_, _| abi::grants().unwrap_or_default());
}

/// The tokens of eight bytes each of handles that the program let go of.
#[unsafe(no_mangle)]
extern "C" fn app_freed() {
    let freed = jobs::freed();
    let bytes = freed.iter().flat_map(|token| token.to_le_bytes()).collect();
    PAGE.with_borrow_mut(|page| page.output = bytes);
}

/// Run the one job of this instance, which the input describes.
#[unsafe(no_mangle)]
extern "C" fn app_work() {
    // The job may wait, and nothing may be borrowed then.
    let order = PAGE.with_borrow_mut(|page| std::mem::take(&mut page.input));
    let output = jobs::run(&order);
    PAGE.with_borrow_mut(|page| page.output = output);
}

/// Why a job trapped, as the page's code numbers it, or 0.
#[unsafe(no_mangle)]
extern "C" fn app_failure() -> u32 {
    jobs::failure()
}

fn answer(turn: impl FnOnce(&mut Page, &[u8]) -> Vec<u8>) {
    PAGE.with_borrow_mut(|page| {
        let input = std::mem::take(&mut page.input);
        page.output = turn(page, &input);
        page.input = input;
    });
}

/// Room for `length` bytes that the next call reads. The address holds until
/// the next call into this module.
#[unsafe(no_mangle)]
extern "C" fn app_reserve(length: usize) -> *mut u8 {
    PAGE.with_borrow_mut(|page| {
        page.input.clear();
        page.input.resize(length, 0);
        page.input.as_mut_ptr()
    })
}

#[unsafe(no_mangle)]
extern "C" fn app_output() -> *const u8 {
    PAGE.with_borrow(|page| page.output.as_ptr())
}

#[unsafe(no_mangle)]
extern "C" fn app_output_length() -> usize {
    PAGE.with_borrow(|page| page.output.len())
}

/// Move the waiting sentences to the output.
#[unsafe(no_mangle)]
extern "C" fn app_take_log() {
    let log = LOG.take();
    PAGE.with_borrow_mut(|page| page.output = log.into_bytes());
}

/// Why a call trapped. These two answer after a trap; nothing else does.
#[unsafe(no_mangle)]
extern "C" fn app_fault() -> *const u8 {
    FAULT.with_borrow(|fault| fault.as_ptr())
}

#[unsafe(no_mangle)]
extern "C" fn app_fault_length() -> usize {
    FAULT.with_borrow(|fault| fault.len())
}

/// Before anything else, so that a panic in this module names itself.
#[unsafe(no_mangle)]
extern "C" fn app_version() -> u32 {
    std::panic::set_hook(Box::new(|panic| {
        let reason = panic.to_string();
        FAULT.with_borrow_mut(|fault| {
            if fault.is_empty() {
                fault.push_str(&reason);
            }
        });
    }));
    abi::version()
}

#[unsafe(no_mangle)]
extern "C" fn app_declarations() {
    answer(|_, _| abi::declarations());
}

/// Seal and register the grants. The output is empty, or it is the sentence
/// that says why they can't be sealed.
#[unsafe(no_mangle)]
extern "C" fn app_grants() {
    answer(|_, _| match abi::grants() {
        Ok(_) => {
            abi::register_grants();
            Vec::new()
        }
        Err(reason) => reason.into_bytes(),
    });
}

#[unsafe(no_mangle)]
extern "C" fn app_mount() {
    answer(|page, boot| page.engine.mount(boot));
}

#[unsafe(no_mangle)]
extern "C" fn app_event(node: u32, handler: u32) {
    answer(|page, payload| page.engine.event(node, handler, payload));
}

/// The input starts with `count` handle tokens of eight bytes each, and the
/// record follows them.
fn split(input: &[u8], count: usize) -> (Vec<u64>, &[u8]) {
    let (tokens, record) = input.split_at(count * size_of::<u64>());
    let (tokens, _) = tokens.as_chunks::<{ size_of::<u64>() }>();
    let tokens = tokens.iter().map(|&token| u64::from_le_bytes(token));
    (tokens.collect(), record)
}

#[unsafe(no_mangle)]
extern "C" fn app_handles(node: u32, handler: u32, count: usize) {
    answer(|page, input| {
        let (handles, record) = split(input, count);
        page.engine.handles(node, handler, record, &handles)
    });
}

#[unsafe(no_mangle)]
extern "C" fn app_collect(id: u64, count: usize) {
    answer(|page, input| {
        let (handles, record) = split(input, count);
        page.engine.collect(id, record, &handles);
        Vec::new()
    });
}

#[unsafe(no_mangle)]
extern "C" fn app_settle() {
    answer(|page, _| page.engine.settle());
}
