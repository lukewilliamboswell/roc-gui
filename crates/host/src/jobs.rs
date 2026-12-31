//! What Roc's code needs from the host while it runs in a worker job, and the
//! program's own entries for jobs.

use crate::abi::{Handles, list, take, tokens};
use crate::roc_platform_abi as glue;
use roc_gui_workers::handles::token::Token;
use roc_gui_workers::requests::Entries;
use roc_gui_workers::{calls, handles, job};
use std::ffi::c_void;
use std::ptr::NonNull;

/// Room in the memory of the running job, if one runs here.
pub fn alloc(size: usize, alignment: usize) -> Option<NonNull<u8>> {
    job::alloc(size, alignment)
}

/// Whether this freed the box of a handle, or room of the running job.
///
/// # Safety
/// Roc frees `address`, which it got here or from the page's allocator.
pub unsafe fn free(address: NonNull<u8>) -> bool {
    let number = address.addr().get();
    if handles::is_box(number) {
        job::whole(|| handles::drop_box(number));
        return true;
    }
    // SAFETY: Roc frees in a job what the job allocated.
    unsafe { job::free(address) }
}

/// # Safety
/// As for [`free`].
pub unsafe fn realloc(address: NonNull<u8>, size: usize, alignment: usize) -> Option<NonNull<u8>> {
    // SAFETY: as for `free`.
    unsafe { job::realloc(address, size, alignment) }
}

fn sentence(message: &[u8]) -> &str {
    std::str::from_utf8(message).unwrap_or("a message that is not UTF-8")
}

/// End the running job, if one runs here.
pub fn crashed(reason: &[u8]) {
    calls::crash(sentence(reason));
}

/// End the running job, if one runs here.
pub fn expect_failed(message: &[u8]) {
    calls::expect_failed(sentence(message));
}

/// The box that Roc holds for a handle.
pub fn boxed(token: u64) -> *mut u64 {
    handles::boxed(Token(token))
}

/// The program's code for jobs.
pub struct Entry;

fn tokens_of(handles: &[Token]) -> Handles {
    // A job that ends here must drop nothing, so this makes no vector.
    // SAFETY: a token is a transparent number.
    tokens(unsafe { std::slice::from_raw_parts(handles.as_ptr().cast::<u64>(), handles.len()) })
}

impl Entries for Entry {
    fn work(&self, payload: &[u8], handles: &[Token]) -> Vec<u8> {
        let (payload, handles) = (list(payload), tokens_of(handles));
        // SAFETY: both lists are fresh and move into Roc. The answer is ours.
        take(job::in_roc(|| unsafe {
            glue::roc_engine_work(payload, handles)
        }))
    }

    fn prepare(&self, payload: &[u8], handles: &[Token]) -> (bool, *mut c_void) {
        let (payload, handles) = (list(payload), tokens_of(handles));
        // SAFETY: as for `work`.
        let made = job::in_roc(|| unsafe { glue::roc_engine_prepare(payload, handles) });
        (made.failed, made.held.cast())
    }

    unsafe fn ask(
        &self,
        state: *mut c_void,
        payload: &[u8],
        handles: &[Token],
    ) -> (*mut c_void, Vec<u8>) {
        let (payload, handles) = (list(payload), tokens_of(handles));
        // SAFETY: as for `work`. The caller gives the state, which moves in
        // and out again.
        let answered =
            job::in_roc(|| unsafe { glue::roc_engine_ask(state.cast(), payload, handles) });
        (answered.held.cast(), take(answered.out))
    }
}
