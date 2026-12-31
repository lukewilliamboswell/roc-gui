//! The heap against the `host_handles` model: a property test that drives
//! the core with the model's actions and checks the model's invariants
//! after every step.
//!
//! The scope is the model's: one exclusive kind with a global cap of three
//! and a per-owner cap of two; request 1 with attempts 1 and 2 (2 runs only
//! after 1 is evicted), request 2 with attempt 3. Ghost state follows each
//! resource, so a use that succeeds on the wrong resource, a destructor run
//! twice or a stop that reaches another owner's slot fails the test.

#![cfg(not(loom))]

use proptest::prelude::*;
use roc_gui_handles::guard::Dropped;
use roc_gui_handles::heap::Heap;
use roc_gui_handles::ledger::{Ledger, OwnerLedger};
use roc_gui_handles::memory::NoMemory;
use roc_gui_handles::reap::ReaperSignal;
use roc_gui_handles::slot::{AttemptKey, Destroy, KindSpec, Owner, RequestKey, Sharing, SlotState};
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    NotStarted,
    Running,
    Ended,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReqPhase {
    Idle,
    Queued,
    Active,
    Done,
}

fn att_req(a: usize) -> usize {
    [0, 1, 1, 2][a]
}

fn att_prev(a: usize) -> usize {
    [0, 0, 1, 0][a]
}

fn attempt(a: usize) -> Owner {
    Owner::Attempt(AttemptKey {
        request: RequestKey(att_req(a) as u32),
        generation: a as u64,
    })
}

fn request(r: usize) -> Owner {
    Owner::Request(RequestKey(r as u32))
}

struct World {
    heap: Arc<Heap>,
    table: Arc<KindTable<Probe>>,
    destroyed: Arc<Mutex<Vec<u32>>>,
    next_res: u32,
    att_ledger: [Option<Ledger>; 4],
    req_ledger: [Option<Ledger>; 3],
    att_phase: [Phase; 4],
    req_phase: [ReqPhase; 3],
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
            att_ledger: [None, None, None, None],
            req_ledger: [None, None, None],
            att_phase: [
                Phase::Ended,
                Phase::NotStarted,
                Phase::NotStarted,
                Phase::NotStarted,
            ],
            req_phase: [ReqPhase::Done, ReqPhase::Idle, ReqPhase::Idle],
            tokens: HashMap::new(),
            boxes: HashSet::new(),
            holder: HashMap::new(),
            retired_by_holder: HashSet::new(),
        }
    }

    fn ledger(&self, owner: Owner) -> Ledger {
        Ledger::new(owner, self.heap.clone(), 2 * PER_OWNER_CAP as usize)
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

    /// `pendingFor` of the model: every cap `owner` is at has a retired
    /// slot on its way to the reaper that frees room under it.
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

    /// Retire, as an owner ends, every resource its ledger still holds.
    fn end_owner(&mut self, ledger: Option<Ledger>, owner: Owner) {
        for (&res, &held_by) in &self.holder {
            if held_by == owner {
                self.retired_by_holder.insert(res);
            }
        }
        // Roc's boxes of the ended attempt die with its arena.
        if matches!(owner, Owner::Attempt(_)) {
            self.boxes.retain(|t| self.tokens[t].1 != owner);
        }
        drop(ledger);
    }

    fn step(&mut self, action: &Action) {
        match *action {
            Action::Mint { page, a } => {
                let owner = if page { Owner::Page } else { attempt(a) };
                if !page && self.att_phase[a] != Phase::Running {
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
                        if let Some(ledger) = self.att_ledger[a].as_mut().filter(|_| !page) {
                            ledger.minted(token.slot_ref());
                        }
                    }
                    Err(Refused::AtCap { pending, .. }) => {
                        // invCapWaitHasRetirement: a job may wait at the cap
                        // only when the reaper will free room for it.
                        assert_eq!(pending, self.pending_for(owner), "{owner:?} at the cap");
                    }
                }
            }
            Action::DropBox { page, a, pick } => {
                let owner = if page { Owner::Page } else { attempt(a) };
                let held = self.boxes_of(owner);
                if held.is_empty() || (!page && self.att_phase[a] != Phase::Running) {
                    return;
                }
                let token = held[pick % held.len()];
                self.boxes.remove(&token);
                let dropped = self
                    .heap
                    .drop_box(token.kind(), token.index())
                    .expect("Roc frees each box once");
                let res = self.tokens[&token].0;
                if dropped == Dropped::Deferred {
                    // The holder dropped its last reference: it is retired
                    // once published.
                    if self.holder.get(&res) == Some(&owner) {
                        self.retired_by_holder.insert(res);
                    }
                }
            }
            Action::PublishAttempt { a } => {
                if let Some(ledger) = self.att_ledger[a].as_mut() {
                    ledger.publish();
                }
            }
            Action::BatchEnd => {
                self.heap.publish_page();
            }
            Action::Reap => {
                self.heap.reap();
            }
            Action::Submit {
                r,
                first,
                second,
                count,
                accepted,
            } => {
                if self.req_phase[r] != ReqPhase::Idle {
                    return;
                }
                let held = self.boxes_of(Owner::Page);
                let picks: Vec<Token> = match (count, held.is_empty()) {
                    (0, _) => vec![],
                    (_, true) => return,
                    (1, false) => vec![held[first % held.len()]],
                    (_, false) => vec![held[first % held.len()], held[second % held.len()]],
                };
                // The submission's all-or-nothing check, as the host makes
                // it: distinct, usable, room, admitted.
                let page = |o: Owner| o == Owner::Page;
                let distinct = picks.len() < 2 || picks[0] != picks[1];
                let usable = picks.iter().all(|&t| self.table.usable(t, &page).is_ok());
                let room = self.table.has_room(request(r), picks.len() as u32);
                if !(accepted && distinct && usable && room) {
                    for &t in &picks {
                        assert!(
                            !usable || self.table.usable(t, &page).is_ok(),
                            "a refused request moved nothing"
                        );
                    }
                    return;
                }
                let mut ledger = self.ledger(request(r));
                for &t in &picks {
                    let moved = self
                        .table
                        .send(t, &page, request(r), |_| unreachable!("exclusive"))
                        .expect("checked");
                    let res = self.tokens[&t].0;
                    self.tokens.insert(moved, (res, request(r)));
                    self.holder.insert(res, request(r));
                    ledger.minted(moved.slot_ref());
                    assert_eq!(
                        self.table.usable(t, &page),
                        Err(Unusable::Closed),
                        "a sent handle is dead on the page for good"
                    );
                }
                self.req_ledger[r] = Some(ledger);
                self.req_phase[r] = ReqPhase::Queued;
            }
            Action::StartAttempt { a } => {
                let r = att_req(a);
                if self.att_phase[a] != Phase::NotStarted
                    || self.req_phase[r] != ReqPhase::Queued
                    || (att_prev(a) != 0 && self.att_phase[att_prev(a)] != Phase::Ended)
                {
                    return;
                }
                self.att_phase[a] = Phase::Running;
                self.req_phase[r] = ReqPhase::Active;
                self.att_ledger[a] = Some(self.ledger(attempt(a)));
            }
            Action::Answer { a, pick } => {
                if self.att_phase[a] != Phase::Running {
                    return;
                }
                let held = self.boxes_of(attempt(a));
                if held.is_empty() {
                    return;
                }
                let token = held[pick % held.len()];
                let mine = |o: Owner| o == attempt(a);
                if let Ok(moved) = self
                    .table
                    .send(token, &mine, Owner::Page, |_| unreachable!("exclusive"))
                {
                    let res = self.tokens[&token].0;
                    self.tokens.insert(moved, (res, Owner::Page));
                    self.boxes.insert(moved);
                    self.holder.insert(res, Owner::Page);
                }
            }
            Action::Use { pick, page, a } => {
                if self.tokens.is_empty() {
                    return;
                }
                let mut all: Vec<Token> = self.tokens.keys().copied().collect();
                all.sort_by_key(|t| t.0);
                let token = all[pick % all.len()];
                let who = if page { Owner::Page } else { attempt(a) };
                if !page && self.att_phase[a] != Phase::Running {
                    return;
                }
                let r = request(att_req(a));
                let allowed = move |o: Owner| o == who || (!page && o == r);
                if let Ok(id) = self.table.with(token, &allowed, |probe| probe.id) {
                    let (res, minted_to) = self.tokens[&token];
                    assert_eq!(id, res, "a use reached another resource");
                    assert_eq!(
                        self.holder.get(&res),
                        Some(&minted_to),
                        "a use succeeded on a resource its token no longer holds"
                    );
                }
            }
            Action::Stop { a } | Action::Finish { a } => {
                if self.att_phase[a] != Phase::Running {
                    return;
                }
                let r = att_req(a);
                self.att_phase[a] = Phase::Ended;
                self.req_phase[r] = ReqPhase::Done;
                let ledger = self.att_ledger[a].take();
                self.end_owner(ledger, attempt(a));
                let ledger = self.req_ledger[r].take();
                self.end_owner(ledger, request(r));
            }
            Action::Evict { a } => {
                if self.att_phase[a] != Phase::Running || !(1..4).any(|b| att_prev(b) == a) {
                    return;
                }
                self.att_phase[a] = Phase::Ended;
                self.req_phase[att_req(a)] = ReqPhase::Queued;
                let ledger = self.att_ledger[a].take();
                self.end_owner(ledger, attempt(a));
            }
            Action::EndRequest { r } => {
                if self.req_phase[r] != ReqPhase::Queued
                    || (1..4).any(|a| att_req(a) == r && self.att_phase[a] == Phase::Running)
                {
                    return;
                }
                self.req_phase[r] = ReqPhase::Done;
                let ledger = self.req_ledger[r].take();
                self.end_owner(ledger, request(r));
            }
        }
    }

    fn check_invariants(&self) {
        let destroyed = self.destroyed.lock().unwrap();
        // invDestroyedOnce
        let mut seen = HashSet::new();
        for &id in destroyed.iter() {
            assert!(seen.insert(id), "resource {id} destroyed twice");
            // invStopNeverTouchesReusedSlot: only what its holder retired.
            assert!(
                self.retired_by_holder.contains(&id),
                "resource {id} destroyed without its holder retiring it"
            );
        }
        // invCapCountsLiveAndRetired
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

    /// invNoLeakAtQuiescence: end everything, drop every box, publish and
    /// reap; every resource is destroyed exactly once.
    fn quiesce(&mut self) {
        for a in 1..4 {
            if self.att_phase[a] == Phase::Running {
                self.step(&Action::Stop { a });
            }
        }
        for r in 1..3 {
            if self.req_phase[r] == ReqPhase::Queued {
                self.step(&Action::EndRequest { r });
            }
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
    /// `mint`
    Mint { page: bool, a: usize },
    /// `retireMark` (an attempt's box), `pageDrop` (the page's), and
    /// `dropMovedBox` (a moved box)
    DropBox { page: bool, a: usize, pick: usize },
    /// `retirePush`: the attempt publishes its drops
    PublishAttempt { a: usize },
    /// `batchEnd`
    BatchEnd,
    /// `reaperPop` and `reaperDestroy`
    Reap,
    /// `submit`
    Submit {
        r: usize,
        first: usize,
        second: usize,
        count: usize,
        accepted: bool,
    },
    /// `startAttempt`
    StartAttempt { a: usize },
    /// `answer`
    Answer { a: usize, pick: usize },
    /// `useToken`
    Use { pick: usize, page: bool, a: usize },
    /// `stopAttempt`
    Stop { a: usize },
    /// `finishAttempt`
    Finish { a: usize },
    /// `evictRequeue`
    Evict { a: usize },
    /// `endRequest`
    EndRequest { r: usize },
}

fn action() -> impl Strategy<Value = Action> {
    let a = 1usize..4;
    let r = 1usize..3;
    prop_oneof![
        3 => (any::<bool>(), a.clone()).prop_map(|(page, a)| Action::Mint { page, a }),
        3 => (any::<bool>(), a.clone(), any::<usize>())
            .prop_map(|(page, a, pick)| Action::DropBox { page, a, pick }),
        2 => a.clone().prop_map(|a| Action::PublishAttempt { a }),
        2 => Just(Action::BatchEnd),
        2 => Just(Action::Reap),
        2 => (r.clone(), any::<usize>(), any::<usize>(), 0usize..3, any::<bool>()).prop_map(
            |(r, first, second, count, accepted)| Action::Submit { r, first, second, count, accepted }
        ),
        2 => a.clone().prop_map(|a| Action::StartAttempt { a }),
        2 => (a.clone(), any::<usize>()).prop_map(|(a, pick)| Action::Answer { a, pick }),
        3 => (any::<usize>(), any::<bool>(), a.clone())
            .prop_map(|(pick, page, a)| Action::Use { pick, page, a }),
        1 => a.clone().prop_map(|a| Action::Stop { a }),
        1 => a.clone().prop_map(|a| Action::Finish { a }),
        1 => a.prop_map(|a| Action::Evict { a }),
        1 => r.prop_map(|r| Action::EndRequest { r }),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn the_heap_keeps_the_model_invariants(actions in prop::collection::vec(action(), 1..60)) {
        let mut world = World::new();
        for action in &actions {
            world.step(action);
            world.check_invariants();
        }
        world.quiesce();
    }
}

/// `pageDropDestroysOnceAfterBatchTest`
#[test]
fn a_page_drop_destroys_once_after_the_batch() {
    let mut w = World::new();
    w.step(&Action::Mint { page: true, a: 1 });
    w.step(&Action::DropBox {
        page: true,
        a: 1,
        pick: 0,
    });
    w.step(&Action::Reap);
    assert!(
        w.destroyed.lock().unwrap().is_empty(),
        "not before the batch ends"
    );
    w.step(&Action::BatchEnd);
    w.step(&Action::Reap);
    assert_eq!(*w.destroyed.lock().unwrap(), vec![1]);
}

/// `jobDropReleasedBeforeEndTest`
#[test]
fn a_job_drop_is_released_before_the_job_ends() {
    let mut w = World::new();
    w.step(&Action::Submit {
        r: 2,
        first: 0,
        second: 0,
        count: 0,
        accepted: true,
    });
    w.step(&Action::StartAttempt { a: 3 });
    w.step(&Action::Mint { page: false, a: 3 });
    w.step(&Action::DropBox {
        page: false,
        a: 3,
        pick: 0,
    });
    w.step(&Action::PublishAttempt { a: 3 });
    w.step(&Action::Reap);
    assert_eq!(w.att_phase[3], Phase::Running);
    assert_eq!(*w.destroyed.lock().unwrap(), vec![1]);
}

/// `capWaitOnlyForOwnRetirementTest`
#[test]
fn a_job_at_its_cap_waits_only_for_its_own_published_retirement() {
    let mut w = World::new();
    w.step(&Action::Mint { page: true, a: 1 });
    w.step(&Action::Submit {
        r: 2,
        first: 0,
        second: 0,
        count: 0,
        accepted: true,
    });
    w.step(&Action::StartAttempt { a: 3 });
    w.step(&Action::Mint { page: false, a: 3 });
    w.step(&Action::Mint { page: false, a: 3 });
    let pending = |w: &World| {
        let probe = Probe {
            id: 0,
            destroyed: w.destroyed.clone(),
        };
        match w.table.mint(attempt(3), probe) {
            Err(Refused::AtCap { pending, .. }) => pending,
            Ok(_) => panic!("attempt 3 is at its cap"),
        }
    };
    // The page's retirement frees no room under attempt 3's own cap.
    w.step(&Action::DropBox {
        page: true,
        a: 1,
        pick: 0,
    });
    w.step(&Action::BatchEnd);
    assert!(!pending(&w));
    // Its own drop counts once it is published, not before.
    w.step(&Action::DropBox {
        page: false,
        a: 3,
        pick: 0,
    });
    assert!(!pending(&w));
    w.step(&Action::PublishAttempt { a: 3 });
    assert!(pending(&w));
    w.step(&Action::Reap);
    w.step(&Action::Mint { page: false, a: 3 });
    assert_eq!(w.boxes_of(attempt(3)).len(), 2, "the open succeeds");
}

/// `reusedSlotSurvivesStopTest`
#[test]
fn a_reused_slot_survives_the_first_owners_stop() {
    let mut w = World::new();
    w.step(&Action::Submit {
        r: 1,
        first: 0,
        second: 0,
        count: 0,
        accepted: true,
    });
    w.step(&Action::Submit {
        r: 2,
        first: 0,
        second: 0,
        count: 0,
        accepted: true,
    });
    w.step(&Action::StartAttempt { a: 3 });
    w.step(&Action::Mint { page: false, a: 3 });
    let first = *w.tokens.keys().next().unwrap();
    w.step(&Action::DropBox {
        page: false,
        a: 3,
        pick: 0,
    });
    w.step(&Action::PublishAttempt { a: 3 });
    w.step(&Action::Reap);
    w.step(&Action::StartAttempt { a: 1 });
    w.step(&Action::Mint { page: false, a: 1 });
    let second = w.boxes_of(attempt(1))[0];
    assert_eq!(first.index(), second.index(), "the slot was reused");
    assert_ne!(first.generation(), second.generation());
    w.step(&Action::Stop { a: 3 });
    w.step(&Action::Reap);
    let mine = |o: Owner| o == attempt(1);
    assert_eq!(w.table.with(second, &mine, |p| p.id), Ok(2));
    assert_eq!(w.table.with(first, &mine, |p| p.id), Err(Unusable::Stale));
}

/// `sentHandleDeadOnPageAnswerIsNewTest` and `evictKeepsRequestHandlesTest`
#[test]
fn a_sent_handle_is_dead_on_the_page_and_the_answer_is_new() {
    let mut w = World::new();
    w.step(&Action::Mint { page: true, a: 1 });
    let page_token = w.boxes_of(Owner::Page)[0];
    w.step(&Action::Submit {
        r: 1,
        first: 0,
        second: 0,
        count: 1,
        accepted: true,
    });
    let page = |o: Owner| o == Owner::Page;
    assert_eq!(
        w.table.with(page_token, &page, |p| p.id),
        Err(Unusable::Closed)
    );
    w.step(&Action::StartAttempt { a: 1 });
    w.step(&Action::Evict { a: 1 });
    w.step(&Action::StartAttempt { a: 2 });
    let carried = *w.tokens.iter().find(|(_, v)| v.1 == request(1)).unwrap().0;
    let in_job = |o: Owner| o == attempt(2) || o == request(1);
    assert_eq!(
        w.table.with(carried, &in_job, |p| p.id),
        Ok(1),
        "kept for the re-run"
    );
    w.step(&Action::Mint { page: false, a: 2 });
    w.step(&Action::Answer { a: 2, pick: 0 });
    w.step(&Action::Finish { a: 2 });
    // The page replaces its old value: freeing the old box must not
    // disturb the new handle.
    w.boxes.remove(&page_token);
    assert_eq!(
        w.heap.drop_box(KIND, page_token.index()),
        Ok(Dropped::SlotOnly)
    );
    w.step(&Action::BatchEnd);
    w.step(&Action::Reap);
    let answered = w.boxes_of(Owner::Page)[0];
    assert_eq!(w.table.with(answered, &page, |p| p.id), Ok(2));
    assert_eq!(
        *w.destroyed.lock().unwrap(),
        vec![1],
        "the carried handle ended with its request"
    );
    w.quiesce();
}

/// `duplicateOrRefusedMovesNothingTest`
#[test]
fn a_duplicate_or_a_refused_request_moves_nothing() {
    let mut w = World::new();
    w.step(&Action::Mint { page: true, a: 1 });
    w.step(&Action::Submit {
        r: 1,
        first: 0,
        second: 0,
        count: 2,
        accepted: true,
    });
    assert_eq!(w.req_phase[1], ReqPhase::Idle);
    w.step(&Action::Submit {
        r: 1,
        first: 0,
        second: 0,
        count: 1,
        accepted: false,
    });
    assert_eq!(w.req_phase[1], ReqPhase::Idle);
    let page = |o: Owner| o == Owner::Page;
    assert!(
        w.table
            .with(w.boxes_of(Owner::Page)[0], &page, |p| p.id)
            .is_ok()
    );
}

/// `cancelledWhileQueuedDestroysTest`
#[test]
fn a_request_cancelled_while_queued_destroys_what_it_carried() {
    let mut w = World::new();
    w.step(&Action::Mint { page: true, a: 1 });
    w.step(&Action::Submit {
        r: 1,
        first: 0,
        second: 0,
        count: 1,
        accepted: true,
    });
    w.step(&Action::EndRequest { r: 1 });
    w.step(&Action::Reap);
    assert_eq!(*w.destroyed.lock().unwrap(), vec![1]);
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
    assert_eq!(w.heap.drop_box(KIND, token.index()), Ok(Dropped::Deferred));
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
    w.step(&Action::Submit {
        r: 2,
        first: 0,
        second: 0,
        count: 0,
        accepted: true,
    });
    w.step(&Action::StartAttempt { a: 3 });
    for _ in 0..10_000 {
        w.step(&Action::Mint { page: false, a: 3 });
        assert_eq!(w.boxes_of(attempt(3)).len(), 1, "every open succeeds");
        w.step(&Action::DropBox {
            page: false,
            a: 3,
            pick: 0,
        });
        w.step(&Action::PublishAttempt { a: 3 });
        w.step(&Action::Reap);
        assert!(
            w.att_ledger[3].as_ref().unwrap().entries().len() <= 2 * PER_OWNER_CAP as usize + 1
        );
    }
    assert_eq!(w.destroyed.lock().unwrap().len(), 10_000);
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
    assert!(table.mint(attempt(1), probe(1)).is_ok());
    assert!(table.mint(attempt(1), probe(2)).is_ok());
    assert_eq!(
        limit(table.mint(attempt(1), probe(3))),
        2,
        "the owner's cap"
    );
    assert!(table.mint(attempt(2), probe(4)).is_ok());
    assert_eq!(limit(table.mint(attempt(3), probe(5))), 3, "the global cap");
}
