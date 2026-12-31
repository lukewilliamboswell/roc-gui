//! The page's instance of the application runs no worker job, so all of its
//! memory is the page's.

use std::ptr::NonNull;

pub fn alloc(_: usize, _: usize) -> Option<NonNull<u8>> {
    None
}

/// # Safety
/// Nothing is asked of the caller.
pub unsafe fn free(_: NonNull<u8>) -> bool {
    false
}

/// # Safety
/// Nothing is asked of the caller.
pub unsafe fn realloc(_: NonNull<u8>, _: usize, _: usize) -> Option<NonNull<u8>> {
    None
}

pub fn crashed(_: &[u8]) {}

pub fn expect_failed(_: &[u8]) {}

/// A box is a reference count and then its value.
pub fn boxed(token: u64) -> *mut u64 {
    const WORD: usize = size_of::<usize>();
    // SAFETY: the room has eight bytes for the count and eight for the token.
    unsafe {
        let room = crate::abi::roc_alloc(2 * size_of::<u64>(), align_of::<u64>()).cast::<u64>();
        room.cast::<u8>()
            .add(size_of::<u64>() - WORD)
            .cast::<usize>()
            .write(1);
        room.add(1).write(token);
        room.add(1)
    }
}
