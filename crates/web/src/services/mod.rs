//! What an application reaches in a browser.
//!
//! Requests, answers and grants are those of a desktop, and so is every check
//! of them. Only what carries a request out is the browser's own, in
//! `web/edges.mjs` and `web/jobs.mjs`.

mod assets;
mod desktop;
mod digests;
pub mod files;
mod given;
mod jobs;
mod leaving;
mod refused;
mod surroundings;
mod timers;
mod web;

use crate::app::sentence;
use crate::edges::{Edges, Jobs};
pub use given::received;
pub use leaving::Leaving;
use roc_gui_services::access::Access;
use roc_gui_services::http;
use roc_gui_services::page_files::PICK_FILES;
use roc_gui_services::storage::{self, Keep, NAMELESS, Storage};
use roc_gui_wire::boot::Declarations;
use roc_gui_workers::question;
use roc_gui_workers::service::{Outbox, Services};
use std::rc::Rc;
use std::sync::Arc;
pub use surroundings::Surroundings;

/// Local values, in the browser's store for this page's origin.
struct InTheBrowser {
    edges: Edges,
    /// Tells them from those of other applications on the same origin.
    prefix: String,
}

impl Keep for InTheBrowser {
    fn read(&self, key: &str) -> Option<String> {
        self.edges
            .kept(&format!("{}{key}", self.prefix))
            .unwrap_or_else(|error| {
                let why = sentence(error);
                crate::log(&format!("the stored value of {key:?} can't be read: {why}"));
                None
            })
    }

    fn save(&self, key: String, value: Option<String>) {
        if let Err(error) = self
            .edges
            .keep(&format!("{}{key}", self.prefix), value.as_deref())
        {
            let why = sentence(error);
            crate::log(&format!("the value of {key:?} is not saved: {why}"));
        }
    }
}

/// Start the services. The error is a sentence about what the application
/// declares.
pub fn open(
    declared: &Rc<Declarations>,
    access: Rc<Access>,
    leaving: Rc<Leaving>,
    edges: Edges,
    jobs: Jobs,
    services: &mut Services,
    outbox: &Arc<Outbox>,
) -> Result<Rc<Surroundings>, String> {
    edges.restrict(access.origins().iter().map(ToString::to_string).collect());
    let id = match &declared.id {
        Some(id) => id,
        None if declared.local_keys.is_empty() => "",
        None => return Err(NAMELESS.into()),
    };
    let keep = Box::new(InTheBrowser {
        edges: edges.clone(),
        prefix: format!("roc-gui:{id}:"),
    });
    let storage = Rc::new(Storage::open(declared, keep, outbox.clone())?);
    let surroundings = Surroundings::new(
        declared.clone(),
        storage.clone(),
        edges.clone(),
        outbox.clone(),
    )?;
    let surroundings = Rc::new(surroundings);
    services.add(&storage::KINDS, storage);
    services.add(&surroundings::KINDS, surroundings.clone());
    services.add(&timers::KINDS, Rc::new(timers::Timers::new(outbox.clone())));
    let web = web::Web::new(access.clone(), edges.clone(), outbox.clone());
    services.add(&http::KINDS, Rc::new(web));
    services.add(
        &desktop::KINDS,
        Rc::new(desktop::Desktop {
            access: access.clone(),
            edges: edges.clone(),
            outbox: outbox.clone(),
        }),
    );
    services.add(
        &assets::KINDS,
        Rc::new(assets::Assets {
            edges: edges.clone(),
            outbox: outbox.clone(),
            open: Rc::default(),
        }),
    );
    services.add(
        &[PICK_FILES],
        Rc::new(given::Given {
            access: access.clone(),
            edges,
            outbox: outbox.clone(),
            open: Rc::default(),
        }),
    );
    services.add(
        &digests::KINDS,
        Rc::new(digests::Digests {
            outbox: outbox.clone(),
            open: Rc::default(),
        }),
    );
    services.add(&leaving::KINDS, leaving);
    if access.has_workers() {
        let jobs = jobs::Workers::new(jobs, outbox.clone());
        services.add(&question::KINDS, Rc::new(jobs));
    }
    services.add(
        &refused::kinds(),
        Rc::new(refused::Refused {
            access,
            outbox: outbox.clone(),
        }),
    );
    Ok(surroundings)
}
