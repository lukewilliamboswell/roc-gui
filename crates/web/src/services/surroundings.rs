//! The facts of the browser: as the program starts, when it asks again, and
//! when what a media query is about changes.

use super::timers::wall_ms;
use crate::app::sentence;
use crate::edges::Edges;
use roc_gui_services::media::{Look, Query};
use roc_gui_services::sampled_zone::sampled_zone;
use roc_gui_services::storage::Storage;
use roc_gui_wire::batch::Call;
use roc_gui_wire::boot::{self, Declarations, Facts, Region};
use roc_gui_wire::reader::Reader;
use roc_gui_workers::handles::PageHandles;
use roc_gui_workers::service::{Answer, Outbox, Service};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

pub const KINDS: [u16; 2] = [MEDIA_CHANGES, 22];

const MEDIA_CHANGES: u16 = 16;
const MEDIA: u16 = 22;
const SNAPSHOT: u16 = 31;
const UNSAMPLED: u16 = 81;
const NO_SEED: u8 = 2;
const NO_ZONE: u8 = 3;

pub struct Surroundings {
    declared: Rc<Declarations>,
    queries: Vec<Query>,
    /// Each query as the program had it at the start.
    at_start: Vec<bool>,
    /// Who hears of a query, and what they were told last.
    listeners: RefCell<BTreeMap<u64, (usize, bool)>>,
    storage: Rc<Storage>,
    edges: Edges,
    outbox: Arc<Outbox>,
}

fn browser() -> Result<web_sys::Window, String> {
    web_sys::window().ok_or_else(|| "this module runs only in a page".into())
}

/// The part of the browser's window that the application has.
fn look() -> Result<Look, String> {
    let window = browser()?;
    let side = |side: Result<wasm_bindgen::JsValue, _>| -> f32 {
        side.ok().and_then(|side| side.as_f64()).unwrap_or(0.) as f32
    };
    let dark = window.match_media("(prefers-color-scheme: dark)");
    Ok(Look {
        dark: dark.ok().flatten().is_some_and(|dark| dark.matches()),
        width: side(window.inner_width()),
        height: side(window.inner_height()),
    })
}

/// The languages that the person prefers, the first one most.
fn languages(window: &web_sys::Window) -> Vec<String> {
    let languages: Vec<String> = window
        .navigator()
        .languages()
        .iter()
        .filter_map(|word| word.as_string())
        .filter(|word| (1..=boot::MAX_LANGUAGE_BYTES).contains(&word.len()))
        .take(boot::MAX_LANGUAGES)
        .collect();
    if languages.is_empty() {
        Facts::default().languages
    } else {
        languages
    }
}

/// How the person's region writes. The words are in the order that
/// `web/edges.mjs` gives them in.
fn region(edges: &Edges) -> Option<Region> {
    let mut words = edges.region().ok()?.into_iter();
    let digits: Vec<String> = words.by_ref().take(10).collect();
    let mut next = || words.next();
    let (decimal, grouping, minus) = (next()?, next()?, next()?);
    let mut size = || next()?.parse::<u8>().ok();
    let (last_group, other_groups, least_before) = (size()?, size()?, size()?);
    let (date, time) = (next()?, next()?);
    let months: Vec<String> = words.by_ref().take(12).collect();
    Some(Region {
        digits: digits.try_into().ok()?,
        decimal,
        grouping,
        minus,
        last_group,
        other_groups,
        least_before,
        date,
        time,
        months: months.try_into().ok()?,
        morning: words.next()?,
        afternoon: words.next()?,
    })
}

fn seed() -> Result<[u8; 16], String> {
    let mut seed = [0; 16];
    let crypto = browser()?.crypto();
    let filled = crypto.and_then(|crypto| crypto.get_random_values_with_u8_array(&mut seed));
    filled.map_err(|error| format!("the browser has no entropy: {}", sentence(error)))?;
    Ok(seed)
}

impl Surroundings {
    pub fn new(
        declared: Rc<Declarations>,
        storage: Rc<Storage>,
        edges: Edges,
        outbox: Arc<Outbox>,
    ) -> Result<Self, String> {
        let queries = declared.media_queries.iter();
        let queries: Vec<Query> = queries
            .map(|text| Query::parse(text))
            .collect::<Result<_, _>>()?;
        let look = look()?;
        Ok(Self {
            at_start: queries.iter().map(|query| query.holds(&look)).collect(),
            queries,
            declared,
            listeners: RefCell::default(),
            storage,
            edges,
            outbox,
        })
    }

    /// The facts as they are now.
    pub fn facts(&self) -> Result<Facts, String> {
        let window = browser()?;
        let look = look()?;
        // The address within the site, as the browser's own router has it.
        let place = window.location();
        let url = [place.pathname(), place.search(), place.hash()]
            .into_iter()
            .collect::<Result<String, _>>()
            .map_err(sentence)?;
        let now_ms = wall_ms();
        Ok(Facts {
            url,
            local: self.storage.local(),
            session: self.storage.session(),
            online: window.navigator().on_line(),
            visible: window
                .document()
                .is_some_and(|page| page.visibility_state() == web_sys::VisibilityState::Visible),
            media: self
                .queries
                .iter()
                .map(|query| query.holds(&look))
                .collect(),
            region: region(&self.edges).unwrap_or_default(),
            zone: sampled_zone(
                self.edges.zone(),
                |ms| self.edges.offset(ms as f64) as i32,
                now_ms,
                self.declared.zone_days,
            ),
            languages: languages(&window),
            now_ms,
            seed: seed()?,
            ..Facts::default()
        })
    }

    /// The window or the browser may look different now.
    pub fn looks(&self) {
        let Ok(look) = look() else { return };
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
        let known = &self.declared.media_queries;
        let at = known.iter().position(|known| *known == query);
        let at = at.ok_or_else(|| format!("the media query {query:?} is not declared"))?;
        // It can have changed since the program read it.
        let now = self.queries[at].holds(&look()?);
        if now != self.at_start[at] {
            self.tell(id, now);
        }
        self.listeners.borrow_mut().insert(id, (at, now));
        Ok(())
    }
}

impl Service for Surroundings {
    fn request(&self, id: u64, call: Call) -> Result<(), String> {
        if call.kind == MEDIA_CHANGES {
            return self.listen(id, &call);
        }
        self.outbox.send(match self.facts() {
            Err(_) => Answer::last(id, UNSAMPLED, vec![NO_SEED]),
            Ok(facts) => match boot::snapshot(&self.declared, &facts) {
                Ok(bytes) => Answer::last(id, SNAPSHOT, bytes),
                // Only the zone can have a form that the wire refuses.
                Err(_) => Answer::last(id, UNSAMPLED, vec![NO_ZONE]),
            },
        });
        Ok(())
    }

    fn cancel(&self, id: u64) {
        self.listeners.borrow_mut().remove(&id);
    }
}
