//! Work on the disk that keeps its order for each key.
//!
//! A write, a read and a removal of one key happen in the order in which they
//! were asked for. Other keys do not wait for them. The end of the application
//! waits for all of it, so nothing that was asked for is lost.

use roc_gui_workers::blocking;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::lock;

type Task = Box<dyn FnOnce() + Send>;

/// The tasks for each key that has one under way.
#[derive(Default)]
pub struct Order {
    waiting: Mutex<HashMap<String, VecDeque<Task>>>,
    done: Condvar,
}

impl Order {
    pub fn submit(self: &Arc<Self>, key: String, task: impl FnOnce() + Send + 'static) {
        let mut waiting = lock(&self.waiting);
        if let Some(queue) = waiting.get_mut(&key) {
            queue.push_back(Box::new(task));
            return;
        }
        waiting.insert(key.clone(), VecDeque::new());
        drop(waiting);
        self.run(key, Box::new(task));
    }

    fn run(self: &Arc<Self>, key: String, task: Task) {
        let order = self.clone();
        blocking::submit(move || {
            task();
            let mut waiting = lock(&order.waiting);
            let next = waiting.get_mut(&key).and_then(VecDeque::pop_front);
            match next {
                Some(next) => {
                    drop(waiting);
                    order.run(key, next);
                }
                None => {
                    waiting.remove(&key);
                    order.done.notify_all();
                }
            }
        });
    }

    /// Wait until nothing is under way, for at most `patience`. Answers whether
    /// that is so.
    pub fn settle(&self, patience: Duration) -> bool {
        let until = Instant::now() + patience;
        let mut waiting = lock(&self.waiting);
        while !waiting.is_empty() {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            waiting = self
                .done
                .wait_timeout(waiting, left)
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .0;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_key_keeps_its_order() {
        let order = Arc::new(Order::default());
        let seen = Arc::new(Mutex::new(Vec::new()));
        for number in 0..200 {
            let seen = seen.clone();
            order.submit(format!("key {}", number % 3), move || {
                if number % 7 == 0 {
                    std::thread::sleep(Duration::from_micros(100));
                }
                lock(&seen).push(number);
            });
        }
        assert!(order.settle(Duration::from_secs(10)));
        let seen = lock(&seen);
        assert_eq!(seen.len(), 200);
        for key in 0..3 {
            let of_key: Vec<_> = seen.iter().filter(|number| *number % 3 == key).collect();
            assert!(of_key.is_sorted());
        }
    }

    #[test]
    fn the_end_does_not_wait_for_ever() {
        let order = Arc::new(Order::default());
        let (go, gone) = std::sync::mpsc::channel::<()>();
        order.submit("a".into(), move || gone.recv().unwrap());
        assert!(!order.settle(Duration::from_millis(10)));
        go.send(()).unwrap();
        assert!(order.settle(Duration::from_secs(10)));
    }
}
