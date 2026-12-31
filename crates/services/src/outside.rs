//! Everything that one application reaches, put together.

use crate::access::{Access, Feature};
use crate::desk::Desk;
use crate::desktop::{self, Desktop};
use crate::digests::{self, Digests};
use crate::environment::{self, Environment, Surroundings};
use crate::given::{self, Given};
use crate::http::dial::Dial;
use crate::http::{self, Web};
use crate::media::Look;
use crate::on_disk::OnDisk;
use crate::order::Order;
use crate::place::Place;
use crate::sqlite::Databases;
use crate::storage::{self, Storage};
use crate::stored::{self, Keeper, Stored};
use crate::timers::{self, Time, Timers};
use crate::watch::{self, Watching};
use crate::{folders, sqlite};
use roc_gui_wire::boot::{Declarations, Facts};
use roc_gui_workers::service::{Outbox, Services};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// Where the application ends and the system begins. A run with steps gives
/// other ones, and everything inside is the same.
pub struct Edges {
    pub desk: Arc<dyn Desk>,
    pub dial: Arc<dyn Dial>,
    /// Where the application's data is, if it has an identifier.
    pub place: Option<Place>,
    /// Where the files are that it ships.
    pub assets: Option<PathBuf>,
    pub time: Time,
    pub surroundings: Surroundings,
    pub look: Look,
    /// Asks the host to end the application. False goes past a leave guard.
    pub quit: Box<dyn Fn(bool)>,
}

/// The part that jobs use, from their own threads.
pub struct ForJobs {
    pub keeper: Arc<Keeper>,
    pub databases: Arc<Databases>,
}

/// The part of the page's thread.
pub struct Outside {
    pub access: Arc<Access>,
    pub environment: Rc<Environment>,
    pub timers: Rc<Timers>,
    pub jobs: Arc<ForJobs>,
    web: Rc<Web>,
    order: Arc<Order>,
}

impl Outside {
    /// Start the services and add them. `stored` is what an earlier launch left
    /// in a run with steps. The error is a sentence about what the
    /// application declares, or about a disk that it can't have its data on.
    pub fn open(
        declared: Declarations,
        access: Access,
        edges: Edges,
        stored: Vec<(String, String)>,
        services: &mut Services,
        outbox: &Arc<Outbox>,
    ) -> Result<Self, String> {
        folders::register_kinds();
        sqlite::register_kinds();
        let access = Arc::new(access);
        let declared = Arc::new(declared);
        let order = Arc::new(Order::default());
        let place = edges.place.map(Arc::new);
        let storage = {
            let on_disk = OnDisk::open(
                !declared.local_keys.is_empty(),
                place.as_deref(),
                order.clone(),
            )?;
            Storage::open(&declared, Box::new(on_disk), outbox.clone())?
        };
        for (key, value) in stored {
            storage.set_local(key, value)?;
        }
        let storage = Rc::new(storage);
        let timers = Rc::new(Timers::new(edges.time, outbox.clone()));
        let environment = Rc::new(Environment::new(
            declared,
            edges.surroundings,
            edges.look,
            storage.clone(),
            timers.clone(),
            outbox.clone(),
        )?);
        let keeper = Keeper::new(place.clone(), edges.assets, access.clone(), order.clone());
        let web = Rc::new(Web::new(access.clone(), edges.dial, outbox.clone()));
        let desktop = Desktop::new(
            access.clone(),
            edges.desk.clone(),
            outbox.clone(),
            edges.quit,
        );
        let given = Given::new(access.clone(), edges.desk, order.clone(), outbox.clone());
        services.add(&storage::KINDS, storage);
        services.add(&timers::KINDS, timers.clone());
        services.add(&environment::KINDS, environment.clone());
        services.add(&http::KINDS, web.clone());
        services.add(&desktop::KINDS, Rc::new(desktop));
        services.add(&given::KINDS, Rc::new(given));
        services.add(
            &stored::KINDS,
            Rc::new(Stored::new(keeper.clone(), outbox.clone())),
        );
        services.add(&digests::KINDS, Rc::new(Digests::new(outbox.clone())));
        services.add(
            &watch::KINDS,
            Rc::new(Watching::new(access.clone(), outbox.clone())),
        );
        let databases = Databases::new(access.clone(), place);
        Ok(Self {
            access,
            environment,
            timers,
            jobs: Arc::new(ForJobs { keeper, databases }),
            web,
            order,
        })
    }

    /// The facts for the program's start.
    pub fn facts(&self) -> Result<Facts, String> {
        self.environment.facts()
    }

    /// Take a grant back for the person, and end what uses it now.
    pub fn withdraw(&self, feature: Feature) {
        self.access.withdraw(feature);
        if feature == Feature::Http {
            self.web.withdraw();
        }
    }

    /// Wait until everything that was to be kept is on the disk. Answers
    /// whether that is so.
    pub fn settle(&self, patience: Duration) -> bool {
        self.order.settle(patience)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use roc_gui_wire::batch;
    use roc_gui_workers::requests;

    #[test]
    fn a_recording_names_every_service() {
        let known = [
            &storage::KINDS[..],
            &timers::KINDS,
            &environment::KINDS,
            &http::KINDS,
            &desktop::KINDS,
            &given::KINDS,
            &stored::KINDS,
            &digests::KINDS,
            &watch::KINDS,
            &requests::KINDS,
        ];
        for &kind in known.concat().iter() {
            assert_ne!(batch::service(kind), "unnamed", "{kind}");
        }
    }
}
