//! The heap's lock-free protocols at the level of memory ordering: live to retired to free, the retire stack, and a stop
//! racing a drop. Runs only under `--cfg loom`:
//!
//! ```text
//! RUSTFLAGS="--cfg loom" cargo test --release -p roc-gui-handles --test loom
//! ```

#![cfg(loom)]

use loom::sync::atomic::{AtomicUsize, Ordering};
use roc_gui_handles::heap::Heap;
use roc_gui_handles::ledger::StopRetire;
use roc_gui_handles::memory::NoMemory;
use roc_gui_handles::reap::ReaperSignal;
use roc_gui_handles::slot::{AttemptKey, Destroy, KindSpec, Owner, RequestKey, Sharing, SlotState};
use roc_gui_handles::table::KindTable;
use roc_gui_handles::token::{Kind, Token};
use std::sync::Arc;

const KIND: Kind = Kind(2);

struct Signal;
impl ReaperSignal for Signal {
    fn notify(&self) {}
}

struct Probe(Arc<AtomicUsize>);

impl Destroy for Probe {
    fn destroy(self: Box<Self>) {
        self.0.fetch_add(1, Ordering::AcqRel);
    }
}

fn heap() -> (Arc<Heap>, Arc<KindTable<Probe>>) {
    let heap = Arc::new(Heap::new(Arc::new(Signal)));
    let table = Arc::new(KindTable::new(
        KindSpec {
            kind: KIND,
            global_cap: 4,
            per_owner_cap: 4,
            sharing: Sharing::Exclusive,
        },
        Arc::new(NoMemory),
    ));
    heap.register(table.clone());
    (heap, table)
}

fn attempt() -> Owner {
    Owner::Attempt(AttemptKey {
        request: RequestKey(1),
        generation: 0,
    })
}

fn mint(table: &KindTable<Probe>, owner: Owner, count: &Arc<AtomicUsize>) -> Token {
    table.mint(owner, Probe(count.clone())).ok().expect("room")
}

/// Drain the retire stack until it is empty.
fn reap_all(heap: &Heap) {
    while heap.has_retirements() {
        heap.reap();
    }
}

/// A job drops and publishes on its coroutine while the reaper runs: the
/// destructor runs once, and only after the slot was retired.
#[test]
fn live_to_retired_to_free() {
    loom::model(|| {
        let (heap, table) = heap();
        let count = Arc::new(AtomicUsize::new(0));
        let token = mint(&table, attempt(), &count);
        let slot = token.slot_ref();

        let job = {
            let heap = heap.clone();
            loom::thread::spawn(move || {
                heap.drop_box(KIND, slot.index).unwrap();
                assert!(heap.publish(slot));
            })
        };
        let reaper = {
            let heap = heap.clone();
            loom::thread::spawn(move || {
                heap.reap();
            })
        };
        job.join().unwrap();
        reaper.join().unwrap();
        reap_all(&heap);
        assert_eq!(count.load(Ordering::Acquire), 1);
        assert_eq!(heap.state(slot), None, "freed, generation bumped");
    });
}

/// Two owners retire at once while the reaper takes the stack: no push is
/// lost and none is reaped twice.
#[test]
fn the_retire_stack_loses_nothing() {
    loom::model(|| {
        let (heap, table) = heap();
        let count = Arc::new(AtomicUsize::new(0));
        let a = mint(&table, attempt(), &count).slot_ref();
        let b = mint(&table, Owner::Page, &count).slot_ref();

        let first = {
            let heap = heap.clone();
            loom::thread::spawn(move || {
                heap.retire_owned(a, attempt());
            })
        };
        let second = {
            let heap = heap.clone();
            loom::thread::spawn(move || {
                heap.retire_owned(b, Owner::Page);
            })
        };
        let reaper = {
            let heap = heap.clone();
            loom::thread::spawn(move || {
                heap.reap();
            })
        };
        first.join().unwrap();
        second.join().unwrap();
        reaper.join().unwrap();
        reap_all(&heap);
        assert_eq!(count.load(Ordering::Acquire), 2);
    });
}

/// A stop (the owner's ledger retiring the slot) races the publication of
/// a drop of the same slot: exactly one retire, one destructor.
#[test]
fn a_stop_racing_a_drop_retires_once() {
    loom::model(|| {
        let (heap, table) = heap();
        let count = Arc::new(AtomicUsize::new(0));
        let slot = mint(&table, Owner::Page, &count).slot_ref();
        heap.drop_box(KIND, slot.index).unwrap();

        let publisher = {
            let heap = heap.clone();
            loom::thread::spawn(move || heap.publish_page())
        };
        let stopper = {
            let heap = heap.clone();
            loom::thread::spawn(move || heap.retire_owned(slot, Owner::Page))
        };
        let published = publisher.join().unwrap();
        let stopped = stopper.join().unwrap();
        assert_eq!(
            published + usize::from(stopped == StopRetire::Retired),
            1,
            "one of them retired it"
        );
        reap_all(&heap);
        assert_eq!(count.load(Ordering::Acquire), 1);
        assert_ne!(heap.state(slot), Some(SlotState::Live));
    });
}

/// A job's dropped slot is reaped and reused by another job while the
/// first job's stop walks its ledger: the generation keeps the second
/// job's handle alive.
#[test]
fn a_stop_never_reaches_a_reused_slot() {
    loom::model(|| {
        let (heap, table) = heap();
        let count = Arc::new(AtomicUsize::new(0));
        let first = Owner::Attempt(AttemptKey {
            request: RequestKey(1),
            generation: 0,
        });
        let second = Owner::Attempt(AttemptKey {
            request: RequestKey(2),
            generation: 0,
        });
        let old = mint(&table, first, &count).slot_ref();
        heap.drop_box(KIND, old.index).unwrap();
        assert!(heap.publish(old));

        let reaper = {
            let (heap, table, count) = (heap.clone(), table.clone(), count.clone());
            loom::thread::spawn(move || {
                heap.reap();
                table.mint(second, Probe(count)).ok()
            })
        };
        let stopper = {
            let heap = heap.clone();
            loom::thread::spawn(move || heap.retire_owned(old, first))
        };
        let reused = reaper.join().unwrap();
        assert_ne!(stopper.join().unwrap(), StopRetire::Retired);
        if let Some(token) = reused {
            assert_eq!(heap.state(token.slot_ref()), Some(SlotState::Live));
        }
        reap_all(&heap);
        assert_eq!(count.load(Ordering::Acquire), 1);
    });
}
