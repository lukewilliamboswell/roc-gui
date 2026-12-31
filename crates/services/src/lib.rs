//! What an application reaches outside of itself.
//!
//! Each module is a [`Service`](roc_gui_workers::service::Service) for the
//! requests of the page, what the jobs ask of it, or both. All of them ask
//! [`access`] first. What only a desktop with a window can do goes through
//! [`desk`], and connections through [`http::Dial`]. Those two are the edges
//! that a run with steps replaces, so everything up to them is what a person
//! runs.
//!
//! A browser has edges of its own, which `crates/web` serves. It uses the
//! modules that reach nothing themselves.
//!
//! - [`access`]: the sealed grants, and what the person took back.
//! - [`place`]: folders that are held open, and writes that are whole.
//! - [`storage`], [`stored`]: what the application keeps between launches.
//! - [`page_files`]: the files that the page holds, on the wire.
//! - [`environment`], [`timers`]: facts of the surroundings, and time.
//! - [`sampled_zone`]: the time zone of a host that tells one offset at a time.
//! - [`given`], [`folders`], [`watch`], [`digests`]: files of the person.
//! - [`elsewhere`]: copies, links and files for other programs, on the wire.
//! - [`desktop`]: the clipboard, and opening links and files.
//! - [`http`]: requests to web servers.
//! - [`sqlite`]: databases, for jobs.
//! - [`outside`]: all of them together, for one application.

pub mod access;
pub mod elsewhere;
pub mod http;
pub mod media;
pub mod page_files;
pub mod sampled_zone;
pub mod storage;

#[cfg(not(target_family = "wasm"))]
pub mod desk;
#[cfg(not(target_family = "wasm"))]
pub mod desktop;
#[cfg(not(target_family = "wasm"))]
pub mod digests;
#[cfg(not(target_family = "wasm"))]
pub mod environment;
#[cfg(not(target_family = "wasm"))]
pub mod folders;
#[cfg(not(target_family = "wasm"))]
pub mod given;
#[cfg(not(target_family = "wasm"))]
pub mod on_disk;
#[cfg(not(target_family = "wasm"))]
pub mod order;
#[cfg(not(target_family = "wasm"))]
pub mod outside;
#[cfg(not(target_family = "wasm"))]
pub mod place;
#[cfg(not(target_family = "wasm"))]
pub mod region;
#[cfg(not(target_family = "wasm"))]
pub mod sqlite;
#[cfg(not(target_family = "wasm"))]
pub mod stored;
#[cfg(not(target_family = "wasm"))]
pub mod timers;
#[cfg(not(target_family = "wasm"))]
pub mod watch;

/// Every critical section leaves what it guards consistent, so a lock whose
/// last holder panicked is as good as before.
pub(crate) fn lock<T: ?Sized>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A page that asks services, for tests.
#[cfg(test)]
pub(crate) mod tests {
    use roc_gui_wire::batch::{Call, Effect};
    use roc_gui_wire::reader::put_str;
    use roc_gui_workers::handles::PageHandles;
    use roc_gui_workers::service::{Answer, Outbox, Service, Services};
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    pub(crate) fn outbox() -> Arc<Outbox> {
        Outbox::new(|| {})
    }

    pub(crate) fn text(text: &str) -> Vec<u8> {
        let mut out = Vec::new();
        put_str(&mut out, text);
        out
    }

    pub(crate) fn call(kind: u16, body: Vec<u8>) -> Call {
        with_handles(kind, body, Vec::new())
    }

    pub(crate) fn with_handles(kind: u16, body: Vec<u8>, handles: Vec<u64>) -> Call {
        Call {
            kind,
            progress_ms: 0,
            handles,
            body,
        }
    }

    pub(crate) struct Page {
        pub(crate) outbox: Arc<Outbox>,
        services: RefCell<Services>,
    }

    impl Page {
        pub(crate) fn new() -> Self {
            let outbox = outbox();
            Self {
                services: RefCell::new(Services::new(outbox.clone())),
                outbox,
            }
        }

        pub(crate) fn add(&self, kinds: &[u16], service: Rc<dyn Service>) {
            self.services.borrow_mut().add(kinds, service);
        }

        pub(crate) fn try_ask(&self, id: u64, call: Call) -> Result<(), String> {
            let effect = Effect::Request { id, call };
            self.services.borrow_mut().perform(effect).map(|left| {
                assert!(left.is_none());
            })
        }

        pub(crate) fn ask(&self, id: u64, call: Call) {
            self.try_ask(id, call).unwrap();
        }

        pub(crate) fn cancel(&self, id: u64) {
            let effect = Effect::Cancel { id };
            assert!(
                self.services
                    .borrow_mut()
                    .perform(effect)
                    .unwrap()
                    .is_none()
            );
        }

        pub(crate) fn take(&self) -> Vec<Answer> {
            self.services.borrow_mut().take()
        }

        /// The next answers, which must come soon.
        pub(crate) fn wait(&self) -> Vec<Answer> {
            let until = Instant::now() + Duration::from_secs(20);
            loop {
                let answers = self.take();
                if !answers.is_empty() {
                    return answers;
                }
                assert!(Instant::now() < until, "no answer came");
                std::thread::sleep(Duration::from_millis(1));
            }
        }

        /// The one answer to a request: its tag, its body and its handles.
        pub(crate) fn answer(&self, id: u64, call: Call) -> (u16, Vec<u8>, PageHandles) {
            self.ask(id, call);
            let mut answers = self.wait();
            assert_eq!(answers.len(), 1);
            let answer = answers.pop().unwrap();
            assert_eq!((answer.id, answer.last), (id, true));
            (answer.tag, answer.body, answer.handles)
        }
    }
}
