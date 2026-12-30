//! Jobs of ordinary Rust code on the real pool. What a job allocates, it
//! allocates through the same functions as Roc's code.

use roc_gui_workers::counters::COUNTERS;
use roc_gui_workers::heap::Heap;
use roc_gui_workers::job::{self, Ended, Failure, Spent, Stopped, Waker, Work};
use roc_gui_workers::pool::{Pool, Terms};
use roc_gui_workers::reactor::{Ready, wait_for};
use roc_gui_workers::{blocking, clock};
use std::io::{Read, Write};
use std::os::fd::AsFd;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::time::{Duration, Instant};

/// The counters belong to the process, so the tests take turns.
fn turn() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

struct Task {
    heap: Heap,
    run: Box<dyn Fn() + Send + Sync>,
    ended: Mutex<mpsc::Sender<Ended>>,
}

impl Work for Task {
    fn heap(&self) -> &Heap {
        &self.heap
    }

    fn run(&self) {
        (self.run)();
    }

    fn end(&self, ended: Ended, _: Spent) {
        // SAFETY: the job has ended.
        unsafe { self.heap.sweep() };
        self.ended.lock().unwrap().send(ended).unwrap();
    }
}

fn task(run: impl Fn() + Send + Sync + 'static) -> (Arc<Task>, mpsc::Receiver<Ended>) {
    let (ended, ends) = mpsc::channel();
    let task = Task {
        heap: Heap::default(),
        run: Box::new(run),
        ended: Mutex::new(ended),
    };
    (Arc::new(task), ends)
}

fn next(ends: &mpsc::Receiver<Ended>) -> Ended {
    ends.recv_timeout(Duration::from_secs(20)).unwrap()
}

fn sleep(ms: u64) {
    job::call(|_| job::sleep(Duration::from_millis(ms))).unwrap();
}

fn until(condition: impl Fn() -> bool) {
    let start = Instant::now();
    while !condition() {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "it never happened"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn a_job_goes_on_after_a_wait_on_the_same_thread() {
    let _turn = turn();
    let pool = Pool::start(3).unwrap();
    let moved = Arc::new(AtomicBool::new(false));
    let mut all = Vec::new();
    for index in 0..60_u64 {
        let moved = moved.clone();
        let (work, ends) = task(move || {
            let thread = std::thread::current().id();
            for round in 0..5 {
                sleep((index + round) % 7);
                if std::thread::current().id() != thread {
                    moved.store(true, Ordering::Relaxed);
                }
            }
        });
        pool.ask(Terms::default(), work);
        all.push(ends);
    }
    assert!(all.iter().all(|ends| next(ends) == Ended::Returned));
    assert!(!moved.load(Ordering::Relaxed));
    pool.close();
}

#[test]
fn waiting_jobs_take_no_threads_and_leave_nothing() {
    let _turn = turn();
    let allocations = COUNTERS.allocations.get() - COUNTERS.frees.get();
    let pool = Pool::start(3).unwrap();
    let threads = COUNTERS.threads.get();
    let wakers: Arc<Mutex<Vec<Waker>>> = Arc::default();
    let mut all = Vec::new();
    for _ in 0..2_000 {
        let wakers = wakers.clone();
        let (work, ends) = task(move || {
            let _ = job::alloc(100, 8);
            job::call(|_| job::wait(None, |waker| wakers.lock().unwrap().push(waker))).unwrap();
        });
        pool.ask(Terms::default(), work);
        all.push(ends);
    }
    until(|| wakers.lock().unwrap().len() == 2_000);
    assert_eq!(COUNTERS.threads.get(), threads);
    for waker in wakers.lock().unwrap().drain(..) {
        waker.wake();
        waker.wake();
    }
    assert!(all.iter().all(|ends| next(ends) == Ended::Returned));
    pool.close();
    assert_eq!(
        COUNTERS.allocations.get() - COUNTERS.frees.get(),
        allocations
    );
}

#[test]
fn a_wake_before_the_job_leaves_is_not_lost() {
    let _turn = turn();
    let pool = Pool::start(2).unwrap();
    let (work, ends) = task(|| {
        for _ in 0..1_000 {
            job::call(|_| job::wait(None, |waker| waker.wake())).unwrap();
            job::call(|_| {
                job::wait(None, |waker| {
                    blocking::submit(move || waker.wake());
                })
            })
            .unwrap();
        }
    });
    pool.ask(Terms::default(), work);
    assert_eq!(next(&ends), Ended::Returned);
    pool.close();
}

#[test]
fn a_stop_ends_jobs_in_every_state() {
    let _turn = turn();
    let live = COUNTERS.allocations.get() - COUNTERS.frees.get();
    let pool = Pool::start(2).unwrap();
    let past = Arc::new(AtomicUsize::new(0));
    let mut all = Vec::new();
    for index in 0..40 {
        let past = past.clone();
        let (work, ends) = task(move || {
            let _ = job::alloc(1_000, 8);
            if index % 2 == 0 {
                sleep(60_000);
            } else {
                loop {
                    let kept = job::alloc(16, 8).unwrap();
                    // SAFETY: freed once, by the job that has it.
                    unsafe { job::free(kept) };
                }
            }
            past.fetch_add(1, Ordering::Relaxed);
        });
        all.push((pool.ask(Terms::default(), work), ends));
    }
    std::thread::sleep(Duration::from_millis(50));
    for (id, _) in &all {
        pool.cancel(*id);
        pool.cancel(*id);
    }
    assert!(all.iter().all(|(_, ends)| next(ends) == Ended::Cancelled));
    assert!(all.iter().all(|(_, ends)| ends.try_recv().is_err()));
    assert_eq!(past.load(Ordering::Relaxed), 0);
    pool.close();
    assert_eq!(COUNTERS.allocations.get() - COUNTERS.frees.get(), live);
}

#[test]
fn a_timeout_ends_a_job_and_nothing_else() {
    let _turn = turn();
    let pool = Pool::start(1).unwrap();
    let limit = |ms| Terms {
        timeout: Some(Duration::from_millis(ms)),
        ..Terms::default()
    };
    let (slow, slow_ends) = task(|| sleep(60_000));
    let (quick, quick_ends) = task(|| sleep(20));
    let (busy, busy_ends) = task(|| {
        loop {
            job::call(|_| Ok(())).unwrap();
        }
    });
    pool.ask(limit(30), slow);
    pool.ask(limit(10_000), quick);
    pool.ask(limit(30), busy);
    assert_eq!(next(&slow_ends), Ended::TimedOut);
    assert_eq!(next(&busy_ends), Ended::TimedOut);
    assert_eq!(next(&quick_ends), Ended::Returned);
    pool.close();
}

#[test]
fn busy_jobs_give_way_to_every_other_job() {
    let _turn = turn();
    let pool = Pool::start(1).unwrap();
    let done = Arc::new(AtomicBool::new(false));
    let mut busy = Vec::new();
    for _ in 0..6 {
        let done = done.clone();
        let (work, ends) = task(move || {
            while !done.load(Ordering::Relaxed) {
                job::call(|_| Ok(())).unwrap();
            }
        });
        pool.ask(Terms::default(), work);
        busy.push(ends);
    }
    let (work, ends) = task(|| (0..5).for_each(|_| sleep(1)));
    pool.ask(Terms::default(), work);
    assert_eq!(next(&ends), Ended::Returned);
    done.store(true, Ordering::Relaxed);
    assert!(busy.iter().all(|ends| next(ends) == Ended::Returned));
    pool.close();
}

#[test]
fn a_fault_ends_only_its_job() {
    let _turn = turn();
    let live = COUNTERS.allocations.get() - COUNTERS.frees.get();
    let pool = Pool::start(1).unwrap();
    let (crash, crash_ends) = task(|| {
        let _ = job::alloc(64, 8);
        job::fail(Failure::Crash);
    });
    let (greedy, greedy_ends) = task(|| {
        loop {
            let _ = job::alloc(1 << 10, 8);
        }
    });
    // SAFETY: the job has not begun.
    unsafe { greedy.heap.begin(Some(1 << 20)) };
    let (well, well_ends) = task(|| sleep(5));
    pool.ask(Terms::default(), crash);
    pool.ask(Terms::default(), greedy);
    pool.ask(Terms::default(), well);
    assert_eq!(next(&crash_ends), Ended::Failed(Failure::Crash));
    assert_eq!(next(&greedy_ends), Ended::Failed(Failure::OutOfMemory));
    assert_eq!(next(&well_ends), Ended::Returned);
    pool.close();
    assert_eq!(COUNTERS.allocations.get() - COUNTERS.frees.get(), live);
}

#[test]
fn quitting_waits_for_the_jobs_that_must_finish() {
    let _turn = turn();
    let pool = Pool::start(1).unwrap();
    let (save, save_ends) = task(|| sleep(50));
    let (other, other_ends) = task(|| sleep(60_000));
    pool.ask(
        Terms {
            finish_on_quit: true,
            ..Terms::default()
        },
        save,
    );
    pool.ask(
        Terms {
            finish_on_cancel: true,
            ..Terms::default()
        },
        other,
    );
    pool.close();
    assert_eq!(save_ends.try_recv(), Ok(Ended::Returned));
    assert_eq!(other_ends.try_recv(), Ok(Ended::Cancelled));
}

#[test]
fn a_cancel_lets_some_jobs_finish() {
    let _turn = turn();
    let pool = Pool::start(1).unwrap();
    let (work, ends) = task(|| sleep(30));
    let terms = Terms {
        finish_on_cancel: true,
        ..Terms::default()
    };
    let id = pool.ask(terms, work);
    pool.cancel(id);
    assert_eq!(next(&ends), Ended::Returned);
    pool.close();
}

#[test]
fn a_job_waits_for_a_pipe_and_for_a_blocking_call() {
    let _turn = turn();
    let pool = Pool::start(1).unwrap();
    let (reader, mut writer) = std::io::pipe().unwrap();
    let read = Arc::new(Mutex::new(Vec::new()));
    let result = read.clone();
    let (work, ends) = task(move || {
        job::call(|_| {
            let soon = clock::after(Duration::from_millis(5));
            let early = wait_for(&[(reader.as_fd(), Ready::Read)], Some(soon))?.unwrap();
            assert_eq!(early, job::WakeCause::Deadline);
            let ready = wait_for(&[(reader.as_fd(), Ready::Read)], None)?.unwrap();
            assert_eq!(ready, job::WakeCause::Ready);
            let mut bytes = [0; 5];
            (&reader).read_exact(&mut bytes).unwrap();
            let bytes = blocking::run(move || {
                std::thread::sleep(Duration::from_millis(5));
                bytes.to_vec()
            })?;
            result.lock().unwrap().extend(bytes);
            Ok::<_, Stopped>(())
        })
        .unwrap();
    });
    pool.ask(Terms::default(), work);
    std::thread::sleep(Duration::from_millis(30));
    writer.write_all(b"hello").unwrap();
    assert_eq!(next(&ends), Ended::Returned);
    assert_eq!(*read.lock().unwrap(), b"hello");
    pool.close();
}
