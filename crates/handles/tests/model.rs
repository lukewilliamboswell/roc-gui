//! Any steps of the page and of three jobs in any order: after each the heap
//! keeps what it promises.
//!
//! There is one exclusive kind with a global cap of three and a cap of two for
//! each job. The test itself follows each resource, so a use that reaches the
//! wrong one, a destructor that runs twice or an end that reaches another
//! owner's slot fails.

#![cfg(not(loom))]

use proptest::prelude::*;
use roc_gui_handles::heap::Heap;
use roc_gui_handles::ledger::Ledger;
use roc_gui_handles::memory::NoMemory;
use roc_gui_handles::reap::ReaperSignal;
use roc_gui_handles::slot::{Destroy, KindSpec, Owner, Sharing, SlotState};
use roc_gui_handles::table::{KindTable, Refused, SendRefused, Unusable};
use roc_gui_handles::token::{Kind, Token};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

const KIND: Kind = Kind(2);
const GLOBAL_CAP: u32 = 3;
const PER_OWNER_CAP: u32 = 2;

struct Signal;
impl ReaperSignal for Signal {
    fn notify(&self) {}
}

/// The probe resource: its destructor counts.
struct Probe {
    id: u32,
    destroyed: Arc<Mutex<Vec<u32>>>,
}

impl Destroy for Probe {
    fn destroy(self: Box<Self>) {
        self.destroyed.lock().unwrap().push(self.id);
    }
}

/// The jobs are numbered from 1.
const JOBS: usize = 3;

#[derive(Default)]
enum Job {
    #[default]
    NotStarted,
    Running(Ledger),
    Ended,
}

fn job(j: usize) -> Owner {
    Owner::Job(j as u64)
}

fn is_page(owner: Owner) -> bool {
    owner == Owner::Page
}

struct World {
    heap: Arc<Heap>,
    table: Arc<KindTable<Probe>>,
    destroyed: Arc<Mutex<Vec<u32>>>,
    next_res: u32,
    jobs: [Job; JOBS + 1],
    /// Every token handed to Roc, with the resource it was minted for and
    /// the owner it was minted to.
    tokens: HashMap<Token, (u32, Owner)>,
    /// Boxes Roc still holds.
    boxes: HashSet<Token>,
    /// Who legitimately holds each resource now.
    holder: HashMap<u32, Owner>,
    /// Resources that were retired by their holder (and so may be
    /// destroyed).
    retired_by_holder: HashSet<u32>,
}

impl World {
    fn new() -> Self {
        let heap = Arc::new(Heap::new(Arc::new(Signal)));
        let table = Arc::new(KindTable::new(
            KindSpec {
                kind: KIND,
                global_cap: GLOBAL_CAP,
                per_owner_cap: PER_OWNER_CAP,
                sharing: Sharing::Exclusive,
            },
            Arc::new(NoMemory),
        ));
        heap.register(table.clone());
        Self {
            heap,
            table,
            destroyed: Arc::default(),
            next_res: 1,
            jobs: Default::default(),
            tokens: HashMap::new(),
            boxes: HashSet::new(),
            holder: HashMap::new(),
            retired_by_holder: HashSet::new(),
        }
    }

    fn ledger(&mut self, j: usize) -> Option<&mut Ledger> {
        match &mut self.jobs[j] {
            Job::Running(ledger) => Some(ledger),
            _ => None,
        }
    }

    fn runs(&self, j: usize) -> bool {
        matches!(self.jobs[j], Job::Running(_))
    }

    fn boxes_of(&self, owner: Owner) -> Vec<Token> {
        let mut held: Vec<Token> = self
            .boxes
            .iter()
            .copied()
            .filter(|t| self.tokens[t].1 == owner)
            .collect();
        held.sort_by_key(|t| t.0);
        held
    }

    /// Whether every cap that `owner` is at has a retired slot on its way to the
    /// reaper that frees room under it.
    fn pending_for(&self, owner: Owner) -> bool {
        let state = |t: &Token| self.heap.state(t.slot_ref());
        let holds = |t: &Token| matches!(state(t), Some(SlotState::Live | SlotState::Retired));
        let resources = self.tokens.keys().filter(|t| holds(t)).count() as u32;
        let own = self
            .tokens
            .iter()
            .filter(|(t, (_, o))| *o == owner && holds(t))
            .count() as u32;
        let retired = |of: Option<Owner>| {
            self.tokens.iter().any(|(t, (_, o))| {
                state(t) == Some(SlotState::Retired) && of.is_none_or(|of| of == *o)
            })
        };
        (resources < GLOBAL_CAP || retired(None))
            && (owner == Owner::Page || own < PER_OWNER_CAP || retired(Some(owner)))
    }

    fn end(&mut self, j: usize) {
        for (&res, &held_by) in &self.holder {
            if held_by == job(j) {
                self.retired_by_holder.insert(res);
            }
        }
        // Roc's boxes in the job die with its memory.
        self.boxes.retain(|t| self.tokens[t].1 != job(j));
        self.jobs[j] = Job::Ended;
    }

    fn step(&mut self, action: &Action) {
        match *action {
            Action::Mint { page, j } => {
                let owner = if page { Owner::Page } else { job(j) };
                if !page && !self.runs(j) {
                    return;
                }
                let id = self.next_res;
                let probe = Probe {
                    id,
                    destroyed: self.destroyed.clone(),
                };
                match self.table.mint(owner, probe) {
                    Ok(token) => {
                        self.next_res += 1;
                        self.tokens.insert(token, (id, owner));
                        self.boxes.insert(token);
                        self.holder.insert(id, owner);
                        if !page {
                            let ledger = self.ledger(j).expect("it runs");
                            ledger.minted(token.slot_ref());
                        }
                    }
                    Err(Refused::AtCap { pending, .. }) => {
                        // A job may wait at the cap only when the reaper will
                        // free room for it.
                        assert_eq!(pending, self.pending_for(owner), "{owner:?} at the cap");
                    }
                }
            }
            Action::DropBox { page, j, pick } => {
                let owner = if page { Owner::Page } else { job(j) };
                let held = self.boxes_of(owner);
                if held.is_empty() {
                    return;
                }
                let token = held[pick % held.len()];
                self.boxes.remove(&token);
                self.heap
                    .drop_box(token.kind(), token.index())
                    .expect("Roc frees each box once");
                // It is retired once that is published, unless it was sent on.
                let res = self.tokens[&token].0;
                if self.holder.get(&res) == Some(&owner) {
                    self.retired_by_holder.insert(res);
                }
            }
            Action::Publish { j } => {
                if let Some(ledger) = self.ledger(j) {
                    ledger.publish();
                }
            }
            Action::BatchEnd => {
                self.heap.publish_page();
            }
            Action::Reap => {
                self.heap.reap();
            }
            Action::Start {
                j,
                first,
                second,
                count,
            } => {
                if !matches!(self.jobs[j], Job::NotStarted) {
                    return;
                }
                let held = self.boxes_of(Owner::Page);
                let picks: Vec<Token> = match (count, held.is_empty()) {
                    (0, _) => vec![],
                    (_, true) => return,
                    (1, false) => vec![held[first % held.len()]],
                    (_, false) => vec![held[first % held.len()], held[second % held.len()]],
                };
                // The host sends all or none.
                let distinct = picks.len() < 2 || picks[0] != picks[1];
                let usable = picks
                    .iter()
                    .all(|&t| self.table.usable(t, &is_page).is_ok());
                let room = self.table.has_room(job(j), picks.len() as u32);
                if !(distinct && usable && room) {
                    return;
                }
                let tidy_at = 2 * PER_OWNER_CAP as usize;
                let mut ledger = Ledger::new(job(j), self.heap.clone(), tidy_at);
                for &t in &picks {
                    let moved = self
                        .table
                        .send(t, &is_page, job(j), |_| unreachable!("exclusive"))
                        .expect("checked");
                    let res = self.tokens[&t].0;
                    self.tokens.insert(moved, (res, job(j)));
                    self.boxes.insert(moved);
                    self.holder.insert(res, job(j));
                    ledger.minted(moved.slot_ref());
                    assert_eq!(
                        self.table.usable(t, &is_page),
                        Err(Unusable::Closed),
                        "a sent handle is dead on the page for good"
                    );
                }
                self.jobs[j] = Job::Running(ledger);
            }
            Action::Answer { j, pick } => {
                let held = self.boxes_of(job(j));
                if held.is_empty() {
                    return;
                }
                let token = held[pick % held.len()];
                let mine = |o: Owner| o == job(j);
                let sent = self
                    .table
                    .send(token, &mine, Owner::Page, |_| unreachable!("exclusive"));
                if let Ok(moved) = sent {
                    let res = self.tokens[&token].0;
                    self.tokens.insert(moved, (res, Owner::Page));
                    self.boxes.insert(moved);
                    self.holder.insert(res, Owner::Page);
                }
            }
            Action::Use { pick, page, j } => {
                if self.tokens.is_empty() {
                    return;
                }
                let mut all: Vec<Token> = self.tokens.keys().copied().collect();
                all.sort_by_key(|t| t.0);
                let token = all[pick % all.len()];
                let who = if page { Owner::Page } else { job(j) };
                if let Ok(id) = self.table.with(token, &|o| o == who, |probe| probe.id) {
                    let (res, minted_to) = self.tokens[&token];
                    assert_eq!(id, res, "a use reached another resource");
                    assert_eq!(
                        self.holder.get(&res),
                        Some(&minted_to),
                        "a use succeeded on a resource its token no longer holds"
                    );
                }
            }
            Action::End { j } => {
                if self.runs(j) {
                    self.end(j);
                }
            }
        }
    }

    fn check_invariants(&self) {
        let destroyed = self.destroyed.lock().unwrap();
        let mut seen = HashSet::new();
        for &id in destroyed.iter() {
            assert!(seen.insert(id), "resource {id} destroyed twice");
            assert!(
                self.retired_by_holder.contains(&id),
                "resource {id} destroyed without its holder retiring it"
            );
        }
        let counts = roc_gui_handles::table::KindOps::counts(&*self.table);
        assert!(counts.resources <= GLOBAL_CAP);
        let mut per_owner: HashMap<Owner, u32> = HashMap::new();
        for (&res, &owner) in &self.holder {
            if !seen.contains(&res) {
                *per_owner.entry(owner).or_default() += 1;
            }
        }
        for (owner, n) in per_owner {
            if owner != Owner::Page {
                assert!(n <= PER_OWNER_CAP, "{owner:?} holds {n}");
            }
        }
        assert_eq!(
            counts.resources as usize,
            (1..self.next_res).filter(|id| !seen.contains(id)).count(),
            "the cap counts every resource not yet destroyed"
        );
    }

    /// End everything, drop every box, publish and reap: every resource is
    /// destroyed exactly once.
    fn quiesce(&mut self) {
        for j in 1..=JOBS {
            self.step(&Action::End { j });
        }
        for token in self.boxes_of(Owner::Page) {
            self.boxes.remove(&token);
            self.heap.drop_box(token.kind(), token.index()).unwrap();
        }
        self.heap.publish_page();
        while self.heap.has_retirements() {
            self.heap.reap();
        }
        let destroyed = self.destroyed.lock().unwrap();
        let mut ids: Vec<u32> = destroyed.clone();
        ids.sort_unstable();
        assert_eq!(ids, (1..self.next_res).collect::<Vec<_>>(), "a leak");
        let counts = roc_gui_handles::table::KindOps::counts(&*self.table);
        assert_eq!(counts.resources, 0);
        assert_eq!(counts.slots, 0, "every slot is free again");
    }
}

#[derive(Clone, Debug)]
enum Action {
    Mint {
        page: bool,
        j: usize,
    },
    /// Roc frees a box, also one whose handle was sent on.
    DropBox {
        page: bool,
        j: usize,
        pick: usize,
    },
    Publish {
        j: usize,
    },
    BatchEnd,
    Reap,
    /// Start a job with up to two handles of the page.
    Start {
        j: usize,
        first: usize,
        second: usize,
        count: usize,
    },
    /// Send a handle of the job to the page.
    Answer {
        j: usize,
        pick: usize,
    },
    Use {
        pick: usize,
        page: bool,
        j: usize,
    },
    End {
        j: usize,
    },
}

fn action() -> impl Strategy<Value = Action> {
    let j = 1..=JOBS;
    let pick = any::<usize>;
    prop_oneof![
        3 => (any::<bool>(), j.clone()).prop_map(|(page, j)| Action::Mint { page, j }),
        3 => (any::<bool>(), j.clone(), pick()).prop_map(|(page, j, pick)| Action::DropBox { page, j, pick }),
        2 => j.clone().prop_map(|j| Action::Publish { j }),
        2 => Just(Action::BatchEnd),
        2 => Just(Action::Reap),
        3 => (j.clone(), pick(), pick(), 0usize..3)
            .prop_map(|(j, first, second, count)| Action::Start { j, first, second, count }),
        2 => (j.clone(), pick()).prop_map(|(j, pick)| Action::Answer { j, pick }),
        3 => (pick(), any::<bool>(), j.clone()).prop_map(|(pick, page, j)| Action::Use { pick, page, j }),
        1 => j.prop_map(|j| Action::End { j }),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn the_heap_keeps_its_promises(actions in prop::collection::vec(action(), 1..60)) {
        let mut world = World::new();
        for action in &actions {
            world.step(action);
            world.check_invariants();
        }
        world.quiesce();
    }
}

impl World {
    /// Start job `j` with this many of the page's handles.
    fn start(&mut self, j: usize, count: usize) {
        self.step(&Action::Start {
            j,
            first: 0,
            second: 1,
            count,
        });
        assert!(self.runs(j));
    }

    fn mint(&mut self, owner: Owner) {
        let (page, j) = match owner {
            Owner::Page => (true, 1),
            Owner::Job(j) => (false, j as usize),
        };
        self.step(&Action::Mint { page, j });
    }

    fn drop_first(&mut self, owner: Owner) {
        let (page, j) = match owner {
            Owner::Page => (true, 1),
            Owner::Job(j) => (false, j as usize),
        };
        self.step(&Action::DropBox { page, j, pick: 0 });
    }

    fn destroyed(&self) -> Vec<u32> {
        self.destroyed.lock().unwrap().clone()
    }
}

#[test]
fn a_page_drop_destroys_once_after_the_batch() {
    let mut w = World::new();
    w.mint(Owner::Page);
    w.drop_first(Owner::Page);
    w.step(&Action::Reap);
    assert_eq!(w.destroyed(), [], "not before the batch ends");
    w.step(&Action::BatchEnd);
    w.step(&Action::Reap);
    assert_eq!(w.destroyed(), [1]);
}

#[test]
fn a_job_at_its_cap_waits_only_for_its_own_published_retirement() {
    let mut w = World::new();
    w.mint(Owner::Page);
    w.start(3, 0);
    w.mint(job(3));
    w.mint(job(3));
    let pending = |w: &World| {
        let probe = Probe {
            id: 0,
            destroyed: w.destroyed.clone(),
        };
        match w.table.mint(job(3), probe) {
            Err(Refused::AtCap { pending, .. }) => pending,
            Ok(_) => panic!("the job is at its cap"),
        }
    };
    // The page's retirement frees no room under the job's own cap.
    w.drop_first(Owner::Page);
    w.step(&Action::BatchEnd);
    assert!(!pending(&w));
    // Its own drop counts once it is published, not before.
    w.drop_first(job(3));
    assert!(!pending(&w));
    w.step(&Action::Publish { j: 3 });
    assert!(pending(&w));
    w.step(&Action::Reap);
    w.mint(job(3));
    assert_eq!(w.boxes_of(job(3)).len(), 2, "the open succeeds");
}

#[test]
fn a_reused_slot_survives_the_first_owners_end() {
    let mut w = World::new();
    w.start(3, 0);
    w.mint(job(3));
    let first = w.boxes_of(job(3))[0];
    w.drop_first(job(3));
    w.step(&Action::Publish { j: 3 });
    w.step(&Action::Reap);
    w.start(1, 0);
    w.mint(job(1));
    let second = w.boxes_of(job(1))[0];
    assert_eq!(first.index(), second.index(), "the slot was reused");
    assert_ne!(first.generation(), second.generation());
    w.step(&Action::End { j: 3 });
    w.step(&Action::Reap);
    let mine = |o: Owner| o == job(1);
    assert_eq!(w.table.with(second, &mine, |p| p.id), Ok(2));
    assert_eq!(w.table.with(first, &mine, |p| p.id), Err(Unusable::Stale));
}

#[test]
fn a_sent_handle_is_dead_on_the_page_and_the_answer_is_new() {
    let mut w = World::new();
    w.mint(Owner::Page);
    let sent = w.boxes_of(Owner::Page)[0];
    w.start(1, 1);
    let used = w.table.with(sent, &is_page, |p| p.id);
    assert_eq!(used, Err(Unusable::Closed));
    let carried = w.boxes_of(job(1))[0];
    assert_eq!(w.table.with(carried, &|o| o == job(1), |p| p.id), Ok(1));
    w.step(&Action::Answer { j: 1, pick: 0 });
    w.step(&Action::End { j: 1 });
    // The page replaces its old value. Freeing the old box must not disturb the
    // new handle.
    w.boxes.remove(&sent);
    assert_eq!(w.heap.drop_box(KIND, sent.index()), Ok(()));
    w.step(&Action::BatchEnd);
    w.step(&Action::Reap);
    let answered = w.boxes_of(Owner::Page)[0];
    assert_eq!(w.table.with(answered, &is_page, |p| p.id), Ok(1));
    assert_eq!(w.destroyed(), []);
    w.quiesce();
}

/// A double free and a free of a slot never used are refused.
#[test]
fn a_double_free_is_refused() {
    let w = World::new();
    let token = w
        .table
        .mint(
            Owner::Page,
            Probe {
                id: 1,
                destroyed: w.destroyed.clone(),
            },
        )
        .ok()
        .unwrap();
    assert_eq!(w.heap.drop_box(KIND, token.index()), Ok(()));
    assert!(w.heap.drop_box(KIND, token.index()).is_err());
    assert!(w.heap.drop_box(KIND, token.index() + 1).is_err());
    assert!(w.heap.drop_box(Kind(9), 0).is_err());
}

/// A wrong-kind token is refused.
#[test]
fn a_wrong_kind_token_is_refused() {
    let w = World::new();
    let token = w
        .table
        .mint(
            Owner::Page,
            Probe {
                id: 1,
                destroyed: w.destroyed.clone(),
            },
        )
        .ok()
        .unwrap();
    let other = Token::new(Kind(1), token.index(), token.generation());
    let any = |_| true;
    assert_eq!(w.table.with(other, &any, |_| ()), Err(Unusable::WrongKind));
    assert_eq!(
        w.table.send(other, &any, Owner::Page, |_| unreachable!()),
        Err(SendRefused::Unusable(Unusable::WrongKind))
    );
}

/// 10,000 open-and-drop cycles in one job stay under the per-owner cap,
/// and the ledger stays short.
#[test]
fn ten_thousand_opens_and_drops_stay_under_the_cap() {
    let mut w = World::new();
    w.start(3, 0);
    for _ in 0..10_000 {
        w.mint(job(3));
        assert_eq!(w.boxes_of(job(3)).len(), 1, "every open succeeds");
        w.drop_first(job(3));
        w.step(&Action::Publish { j: 3 });
        w.step(&Action::Reap);
        assert_eq!(w.ledger(3).unwrap().entries(), []);
    }
    assert_eq!(w.destroyed().len(), 10_000);
}

/// A refused open names the cap that refused it: the owner's while the
/// kind has room, the kind's global cap once that is reached.
#[test]
fn a_refused_open_names_the_cap_that_refused_it() {
    let table = KindTable::new(
        KindSpec {
            kind: KIND,
            global_cap: 3,
            per_owner_cap: 2,
            sharing: Sharing::Exclusive,
        },
        Arc::new(NoMemory),
    );
    let destroyed = Arc::new(Mutex::new(Vec::new()));
    let probe = |id| Probe {
        id,
        destroyed: destroyed.clone(),
    };
    let limit = |result: Result<Token, Refused<Probe>>| match result {
        Err(Refused::AtCap { limit, .. }) => limit,
        Ok(_) => panic!("the open is at a cap"),
    };
    assert!(table.mint(job(1), probe(1)).is_ok());
    assert!(table.mint(job(1), probe(2)).is_ok());
    assert_eq!(limit(table.mint(job(1), probe(3))), 2, "the owner's cap");
    assert!(table.mint(job(2), probe(4)).is_ok());
    assert_eq!(limit(table.mint(job(3), probe(5))), 3, "the global cap");
}
