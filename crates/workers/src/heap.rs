//! What one job, or one prepared state, has allocated.
//!
//! A stopped job never runs its reference counting to the end. So each of its
//! allocations is linked into a list, and what is left is freed at once.

use crate::counters::COUNTERS;
use std::alloc::{Layout, alloc, dealloc, realloc};
use std::cell::Cell;
use std::ptr::{NonNull, null_mut};

/// The words before every allocation of a job. Roc frees by address alone.
#[repr(C)]
struct Link {
    previous: *mut Link,
    next: *mut Link,
    size: usize,
    alignment: usize,
}

/// One job at a time uses a heap, on the thread that runs the job.
#[derive(Debug, Default)]
pub struct Heap {
    first: Cell<*mut Link>,
    live: Cell<usize>,
    most: Cell<usize>,
    limit: Cell<usize>,
    over: Cell<bool>,
}

// SAFETY: what a heap points to is owned by it alone. Only the job that has it
// calls the safe functions of this crate that change it, and the callers of the
// unsafe ones promise that no job does.
unsafe impl Send for Heap {}
// SAFETY: as above.
unsafe impl Sync for Heap {}

fn layout(size: usize, alignment: usize) -> Option<(Layout, usize)> {
    let alignment = alignment.max(align_of::<Link>());
    let front = size_of::<Link>().next_multiple_of(alignment);
    let total = size.checked_add(front)?;
    Some((Layout::from_size_align(total, alignment).ok()?, front))
}

impl Heap {
    /// Room for `size` bytes, or `None` when the system has none.
    pub(crate) fn alloc(&self, size: usize, alignment: usize) -> Option<NonNull<u8>> {
        let (layout, front) = layout(size, alignment)?;
        // SAFETY: the layout has the size of a link at least.
        let base = NonNull::new(unsafe { alloc(layout) })?;
        // SAFETY: `front` leaves room for the link just before the result.
        unsafe {
            let result = base.add(front);
            let link = result.cast::<Link>().sub(1).as_ptr();
            let next = self.first.get();
            link.write(Link {
                previous: null_mut(),
                next,
                size,
                alignment,
            });
            if let Some(next) = next.as_mut() {
                next.previous = link;
            }
            self.first.set(link);
            COUNTERS.allocations.add(1);
            self.grow(size);
            Some(result)
        }
    }

    /// # Safety
    /// `address` came from this heap and is freed once.
    pub(crate) unsafe fn free(&self, address: NonNull<u8>) {
        // SAFETY: the caller's promise; the link lies before the address.
        unsafe {
            let link = address.cast::<Link>().sub(1).as_ptr();
            let Link {
                previous,
                next,
                size,
                alignment,
            } = link.read();
            match previous.as_mut() {
                Some(previous) => previous.next = next,
                None => self.first.set(next),
            }
            if let Some(next) = next.as_mut() {
                next.previous = previous;
            }
            self.live.set(self.live.get() - size);
            release(address, size, alignment);
        }
    }

    /// Room for `size` bytes that starts with those at `address`.
    ///
    /// # Safety
    /// As for [`Heap::free`], unless the answer is `None`.
    pub(crate) unsafe fn grow_to(
        &self,
        address: NonNull<u8>,
        size: usize,
        alignment: usize,
    ) -> Option<NonNull<u8>> {
        // SAFETY: the caller's promise.
        unsafe {
            let link = address.cast::<Link>().sub(1).as_ptr();
            let old = (*link).size;
            if (*link).alignment != alignment {
                let moved = self.alloc(size, alignment)?;
                moved.copy_from_nonoverlapping(address, old.min(size));
                self.free(address);
                return Some(moved);
            }
            let (before, front) = layout(old, alignment)?;
            let (after, _) = layout(size, alignment)?;
            let base = realloc(address.as_ptr().sub(front), before, after.size());
            let result = NonNull::new(base)?.add(front);
            let link = result.cast::<Link>().sub(1).as_ptr();
            (*link).size = size;
            match (*link).previous.as_mut() {
                Some(previous) => previous.next = link,
                None => self.first.set(link),
            }
            if let Some(next) = (*link).next.as_mut() {
                next.previous = link;
            }
            COUNTERS.allocations.add(1);
            COUNTERS.frees.add(1);
            self.live.set(self.live.get() - old);
            self.grow(size);
            Some(result)
        }
    }

    fn grow(&self, size: usize) {
        let live = self.live.get().saturating_add(size);
        self.live.set(live);
        if live > self.most.get() {
            self.most.set(live);
            if live > self.limit.get() && self.limit.get() != 0 {
                self.over.set(true);
            }
        }
    }

    /// Let a job have at most `bytes` beside what is live now, or any number
    /// when there is no limit.
    ///
    /// # Safety
    /// No other thread uses the heap meanwhile.
    pub unsafe fn begin(&self, bytes: Option<usize>) {
        self.limit
            .set(bytes.map_or(0, |bytes| self.live.get().saturating_add(bytes).max(1)));
        self.most.set(self.live.get());
        self.over.set(false);
    }

    /// Whether the job has passed its limit.
    pub(crate) fn is_over(&self) -> bool {
        self.over.get()
    }

    #[cfg(test)]
    fn live_bytes(&self) -> usize {
        self.live.get()
    }

    /// Free everything that is left.
    ///
    /// # Safety
    /// Nothing in the heap is used again, and no other thread uses the heap
    /// meanwhile.
    pub unsafe fn sweep(&self) {
        let mut next = self.first.replace(null_mut());
        while let Some(link) = NonNull::new(next) {
            // SAFETY: the list has each live allocation once, and nothing
            // uses them any more.
            unsafe {
                let Link {
                    next: after,
                    size,
                    alignment,
                    ..
                } = link.read();
                next = after;
                COUNTERS.swept.add(1);
                release(link.add(1).cast(), size, alignment);
            }
        }
        self.live.set(0);
    }
}

/// # Safety
/// `address` is a live allocation of this size and alignment, off every list.
unsafe fn release(address: NonNull<u8>, size: usize, alignment: usize) {
    let (layout, front) = layout(size, alignment).expect("a live allocation has a layout");
    // SAFETY: the caller's promise.
    unsafe { dealloc(address.as_ptr().sub(front), layout) };
    COUNTERS.frees.add(1);
}

impl Drop for Heap {
    fn drop(&mut self) {
        // SAFETY: nobody else has the heap any more.
        unsafe { self.sweep() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_heap_frees_what_a_stopped_job_left() {
        let heap = Heap::default();
        let mut held = Vec::new();
        for round in 1..200_usize {
            let alignment = [8, 16, 64][round % 3];
            let address = heap.alloc(round, alignment).unwrap();
            assert!(address.addr().get().is_multiple_of(alignment));
            // SAFETY: the room is ours, and each address is freed or grown once.
            unsafe {
                address.write_bytes(round as u8, round);
                if round % 4 == 0 {
                    heap.free(held.remove(round / 8));
                }
                let grown = heap.grow_to(address, 3 * round, 16).unwrap();
                let bytes = std::slice::from_raw_parts(grown.as_ptr(), round);
                assert!(bytes.iter().all(|&byte| byte == round as u8));
                held.push(grown);
            }
        }
        assert!(heap.live_bytes() > 0);
        // SAFETY: the test is over with its allocations.
        unsafe { heap.sweep() };
        assert_eq!(heap.live_bytes(), 0);
        assert!(heap.first.get().is_null());
    }

    #[test]
    fn a_limit_counts_from_what_was_live_before() {
        let heap = Heap::default();
        heap.alloc(1000, 8).unwrap();
        // SAFETY: one thread has the heap.
        unsafe { heap.begin(Some(100)) };
        let within = heap.alloc(100, 8).unwrap();
        assert!(!heap.is_over());
        // SAFETY: freed once.
        unsafe { heap.free(within) };
        heap.alloc(101, 8).unwrap();
        assert!(heap.is_over());
        // SAFETY: as before.
        unsafe { heap.begin(None) };
        heap.alloc(1 << 20, 8).unwrap();
        assert!(!heap.is_over());
    }
}
