//! The facts of the surroundings: as the program starts, when it asks again,
//! and when what a media query is about changes.

use crate::lock;
use crate::media::{Look, Query};
use crate::region;
use crate::storage::Storage;
use crate::timers::Timers;
use roc_gui_wire::batch::Call;
use roc_gui_wire::boot::{self, Declarations, Facts, Region, Zone};
use roc_gui_wire::reader::Reader;
use roc_gui_workers::blocking;
use roc_gui_workers::handles::PageHandles;
use roc_gui_workers::service::{Answer, Outbox, Service};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

pub const KINDS: [u16; 2] = [16, 22];

const MEDIA_CHANGES: u16 = 16;
const MEDIA: u16 = 22;
const SNAPSHOT: u16 = 31;
const UNSAMPLED: u16 = 81;

/// What a program learns of the system.
#[derive(Clone, Debug)]
pub enum Surroundings {
    System,
    /// A run that repeats exactly has these, in place of what differs between
    /// systems. The environment has only the variables that it was given.
    Fixed {
        seed: [u8; 16],
        env: Vec<(String, String)>,
    },
}

/// Facts that take a look at the disk.
struct Sampled {
    region: Region,
    languages: Vec<String>,
    zone: Zone,
    seed: [u8; 16],
}

/// Which fact could not be had, as tag 81 numbers it.
#[derive(Clone, Copy, Debug)]
enum Unsampled {
    Clock = 1,
    Seed = 2,
    Zone = 3,
}

impl Surroundings {
    fn sample(&self, now_ms: i64, days: u16) -> Result<Sampled, (Unsampled, String)> {
        let fixed = Facts::default();
        if let Self::Fixed { seed, .. } = self {
            return Ok(Sampled {
                region: fixed.region,
                languages: fixed.languages,
                zone: fixed.zone,
                seed: *seed,
            });
        }
        let mut seed = [0; 16];
        getrandom::fill(&mut seed).map_err(|error| (Unsampled::Seed, error.to_string()))?;
        Ok(Sampled {
            region: region::region(),
            languages: region::languages(),
            zone: region::zone(now_ms, days).map_err(|why| (Unsampled::Zone, why))?,
            seed,
        })
    }

    fn env(&self, names: &[String]) -> Vec<(String, String)> {
        let value = |name: &String| {
            let value = match self {
                Self::System => std::env::var(name).ok()?,
                Self::Fixed { env, .. } => {
                    let mut given = env.iter();
                    given.find(|(key, _)| key == name)?.1.clone()
                }
            };
            Some((name.clone(), value))
        };
        names.iter().filter_map(value).collect()
    }
}

pub struct Environment {
    declared: Arc<Declarations>,
    surroundings: Surroundings,
    queries: Vec<Query>,
    look: Cell<Look>,
    /// Who hears of a query, and what they were told last.
    listeners: RefCell<BTreeMap<u64, (usize, bool)>>,
    /// Each query as the program had it at the start.
    at_start: Vec<bool>,
    storage: Rc<Storage>,
    timers: Rc<Timers>,
    outbox: Arc<Outbox>,
    /// Requests for a snapshot that were not cancelled.
    asked: Arc<Mutex<Vec<u64>>>,
}

impl Environment {
    pub fn new(
        declared: Arc<Declarations>,
        surroundings: Surroundings,
        look: Look,
        storage: Rc<Storage>,
        timers: Rc<Timers>,
        outbox: Arc<Outbox>,
    ) -> Result<Self, String> {
        let queries = declared.media_queries.iter();
        let queries: Vec<Query> = queries
            .map(|text| Query::parse(text))
            .collect::<Result<_, _>>()?;
        if let Surroundings::Fixed { env, .. } = &surroundings
            && let Some((name, _)) = env
                .iter()
                .find(|(name, _)| !declared.env_vars.contains(name))
        {
            return Err(format!(
                "the setup gives {name:?}, which is not an environment variable that the application declares"
            ));
        }
        Ok(Self {
            at_start: queries.iter().map(|query| query.holds(&look)).collect(),
            queries,
            look: Cell::new(look),
            declared,
            surroundings,
            listeners: RefCell::default(),
            storage,
            timers,
            outbox,
            asked: Arc::default(),
        })
    }

    /// The facts for a program that starts now.
    pub fn facts(&self) -> Result<Facts, String> {
        let now_ms = self.timers.wall_ms();
        let now_ms = now_ms.ok_or("the clock is set before 1970")?;
        let sampled = self.surroundings.sample(now_ms, self.declared.zone_days);
        let sampled = sampled.map_err(|(what, why)| match what {
            Unsampled::Zone => format!("the system does not tell its time zone: {why}"),
            _ => format!("the system has no entropy: {why}"),
        })?;
        Ok(Facts {
            env: self.surroundings.env(&self.declared.env_vars),
            ..self.around(sampled, now_ms)
        })
    }

    fn around(&self, sampled: Sampled, now_ms: i64) -> Facts {
        let look = self.look.get();
        Facts {
            local: self.storage.local(),
            session: self.storage.session(),
            region: sampled.region,
            media: self
                .queries
                .iter()
                .map(|query| query.holds(&look))
                .collect(),
            now_ms,
            seed: sampled.seed,
            languages: sampled.languages,
            zone: sampled.zone,
            ..Facts::default()
        }
    }

    pub fn look(&self) -> Look {
        self.look.get()
    }

    /// The window or the desktop looks different now.
    pub fn set_look(&self, look: Look) {
        self.look.set(look);
        for (&id, (query, told)) in self.listeners.borrow_mut().iter_mut() {
            let now = self.queries[*query].holds(&look);
            if now != *told {
                *told = now;
                self.tell(id, now);
            }
        }
    }

    fn tell(&self, id: u64, now: bool) {
        self.outbox.send(Answer {
            id,
            last: false,
            tag: MEDIA,
            body: vec![u8::from(now)],
            handles: PageHandles::default(),
        });
    }

    fn listen(&self, id: u64, call: &Call) -> Result<(), String> {
        let query = Reader::new(&call.body).str()?;
        let declared = &self.declared.media_queries;
        let at = declared.iter().position(|known| *known == query);
        let at = at.ok_or_else(|| format!("the media query {query:?} is not declared"))?;
        // It can have changed since the program read it.
        let now = self.queries[at].holds(&self.look.get());
        if now != self.at_start[at] {
            self.tell(id, now);
        }
        self.listeners.borrow_mut().insert(id, (at, now));
        Ok(())
    }

    /// Answer with the facts as they are now.
    fn snapshot(&self, id: u64) {
        let unsampled = move |what: Unsampled| Answer::last(id, UNSAMPLED, vec![what as u8]);
        let Some(now_ms) = self.timers.wall_ms() else {
            self.outbox.send(unsampled(Unsampled::Clock));
            return;
        };
        // What the page's thread knows is read here, and the rest elsewhere.
        let Ok(here) = (Surroundings::Fixed {
            seed: [0; 16],
            env: Vec::new(),
        })
        .sample(now_ms, 0)
        .map(|sampled| self.around(sampled, now_ms)) else {
            unreachable!("fixed facts are always there");
        };
        lock(&self.asked).push(id);
        let (declared, surroundings) = (self.declared.clone(), self.surroundings.clone());
        let (outbox, asked) = (self.outbox.clone(), self.asked.clone());
        blocking::submit(move || {
            let answer = match surroundings.sample(now_ms, declared.zone_days) {
                Err((what, _)) => unsampled(what),
                Ok(sampled) => {
                    let facts = Facts {
                        region: sampled.region,
                        languages: sampled.languages,
                        zone: sampled.zone,
                        seed: sampled.seed,
                        ..here
                    };
                    match boot::snapshot(&declared, &facts) {
                        Ok(bytes) => Answer::last(id, SNAPSHOT, bytes),
                        // Only the zone can have a form that the wire refuses.
                        Err(_) => unsampled(Unsampled::Zone),
                    }
                }
            };
            let mut asked = lock(&asked);
            if let Some(at) = asked.iter().position(|&asked| asked == id) {
                asked.swap_remove(at);
                outbox.send(answer);
            }
        });
    }
}

impl Service for Environment {
    fn request(&self, id: u64, call: Call) -> Result<(), String> {
        if call.kind == MEDIA_CHANGES {
            return self.listen(id, &call);
        }
        self.snapshot(id);
        Ok(())
    }

    fn cancel(&self, id: u64) {
        self.listeners.borrow_mut().remove(&id);
        lock(&self.asked).retain(|&asked| asked != id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::order::Order;
    use crate::place::Place;
    use crate::tests::{Page, call, text};
    use crate::timers::Time;

    const LIGHT: Look = Look {
        dark: false,
        width: 800.0,
        height: 600.0,
    };

    fn environment(page: &Page, surroundings: Surroundings) -> Result<Rc<Environment>, String> {
        let declared = Arc::new(Declarations {
            media_queries: vec!["(prefers-color-scheme: dark)".into()],
            env_vars: vec!["ROCGUI_TEST_NAME".into(), "PATH".into()],
            zone_days: 30,
            ..Declarations::default()
        });
        let place = Place::for_this_run().unwrap();
        let outbox = page.outbox.clone();
        let order = Arc::new(Order::default());
        let storage = Rc::new(Storage::open(
            &declared,
            Box::new(crate::on_disk::OnDisk::open(false, Some(&place), order)?),
            outbox.clone(),
        )?);
        let time = match surroundings {
            Surroundings::System => Time::System,
            Surroundings::Fixed { .. } => Time::Fixed(5),
        };
        let timers = Rc::new(Timers::new(time, outbox.clone()));
        let out = Environment::new(declared, surroundings, LIGHT, storage, timers, outbox);
        let out = Rc::new(out?);
        page.add(&KINDS, out.clone());
        Ok(out)
    }

    #[test]
    fn a_fixed_run_learns_nothing_of_the_system() {
        let page = Page::new();
        let env = vec![("ROCGUI_TEST_NAME".into(), "x".into())];
        let seed = [3; 16];
        let given = Surroundings::Fixed { seed, env };
        let environment = environment(&page, given).unwrap();
        let facts = environment.facts().unwrap();
        assert_eq!(facts.env, [("ROCGUI_TEST_NAME".into(), "x".into())]);
        assert_eq!((facts.now_ms, facts.seed), (5, seed));
        assert_eq!(facts.zone.name, "UTC");
        assert_eq!(facts.media, [false]);
        let other = Surroundings::Fixed {
            seed,
            env: vec![("HOME".into(), "x".into())],
        };
        assert!(super::tests::environment(&Page::new(), other).is_err());
    }

    #[test]
    fn the_system_gives_only_what_is_declared() {
        let page = Page::new();
        let environment = environment(&page, Surroundings::System).unwrap();
        let facts = environment.facts().unwrap();
        assert!(facts.env.iter().all(|(name, _)| name == "PATH"));
        assert!(facts.now_ms > 1_700_000_000_000);
        assert!(boot::encode(&environment.declared, &facts).is_ok());
        let (tag, body, _) = page.answer(1, call(22, Vec::new()));
        assert_eq!(tag, SNAPSHOT);
        // The first section is the URL.
        assert_eq!(body[..10], [1, 5, 0, 0, 0, 1, 0, 0, 0, b'/']);
    }

    #[test]
    fn listeners_hear_of_changes_only() {
        let page = Page::new();
        let given = Surroundings::Fixed {
            seed: [0; 16],
            env: Vec::new(),
        };
        let environment = environment(&page, given).unwrap();
        let query = || text("(prefers-color-scheme: dark)");
        page.ask(1, call(16, query()));
        assert!(page.take().is_empty());
        let dark = Look {
            dark: true,
            ..LIGHT
        };
        environment.set_look(Look {
            width: 1.0,
            ..LIGHT
        });
        environment.set_look(dark);
        environment.set_look(dark);
        // One that begins now has missed the change.
        page.ask(2, call(16, query()));
        let told: Vec<_> = page.take().into_iter().map(|a| (a.id, a.body)).collect();
        assert_eq!(told, [(1, vec![1]), (2, vec![1])]);
        page.cancel(1);
        environment.set_look(LIGHT);
        let told: Vec<_> = page.take().into_iter().map(|a| (a.id, a.body)).collect();
        assert_eq!(told, [(2, vec![0])]);
        assert!(page.try_ask(3, call(16, text("(min-width: 1px)"))).is_err());
    }
}
