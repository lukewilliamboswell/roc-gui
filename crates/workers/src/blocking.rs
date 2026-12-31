//! A few threads for calls that the system offers only in a form that blocks:
//! files, names on the network, databases.
//!
//! The threads start when they are needed and are shared by the whole process.
//! A task here must end by itself. Nothing can stop it.

use crate::counters::COUNTERS;
use crate::job::{Stopped, wait};
use crate::lock;
use roc_gui_reactor::time::Deadline;
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};

/// More would only queue up at the disk.
const THREADS: usize = 4;

type Task = Box<dyn FnOnce() + Send>;

struct Queue {
    tasks: VecDeque<Task>,
    threads: usize,
    idle: usize,
}

static QUEUE: Mutex<Queue> = Mutex::new(Queue {
    tasks: VecDeque::new(),
    threads: 0,
    idle: 0,
});
static FILLED: Condvar = Condvar::new();

/// Run `task` on one of the threads, after those that were submitted before.
pub fn submit(task: impl FnOnce() + Send + 'static) {
    let mut queue = lock(&QUEUE);
    queue.tasks.push_back(Box::new(task));
    if queue.idle >= queue.tasks.len() || queue.threads == THREADS {
        FILLED.notify_one();
        return;
    }
    let started = start(&mut queue);
    // The threads that run will do it, if there is any.
    assert!(
        queue.threads > 0,
        "the system starts no thread: {started:?}"
    );
}

/// Start all threads now. How many a run needs depends on which of its calls
/// happen to meet, and a run that is judged by its counts must not.
pub fn start_all() -> std::io::Result<()> {
    let mut queue = lock(&QUEUE);
    while queue.threads < THREADS {
        start(&mut queue)?;
    }
    Ok(())
}

fn start(queue: &mut Queue) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name(format!("blocking {}", queue.threads))
        .spawn(work)?;
    queue.threads += 1;
    COUNTERS.threads.add(1);
    Ok(())
}

fn work() {
    let mut queue = lock(&QUEUE);
    loop {
        while let Some(task) = queue.tasks.pop_front() {
            drop(queue);
            task();
            queue = lock(&QUEUE);
        }
        queue.idle += 1;
        queue = FILLED
            .wait(queue)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        queue.idle -= 1;
    }
}

/// Run `f` on one of the threads while the calling job waits without its own.
/// When the job is stopped, `f` still runs to its end and its result is dropped
/// there.
pub fn run<R: Send + 'static>(f: impl FnOnce() -> R + Send + 'static) -> Result<R, Stopped> {
    let value = run_until(None, f)?;
    Ok(value.expect("the wait ends when the result is here"))
}

/// As [`run`], but answer `None` when the deadline passes first. `f` still runs
/// to its end.
pub fn run_until<R: Send + 'static>(
    deadline: Option<Deadline>,
    f: impl FnOnce() -> R + Send + 'static,
) -> Result<Option<R>, Stopped> {
    let slot = Arc::new(Mutex::new(None));
    let result = slot.clone();
    wait(deadline, |waker| {
        submit(move || {
            let value = f();
            *lock(&slot) = Some(value);
            waker.wake();
        });
    })?;
    let value = lock(&result).take();
    Ok(value)
}
