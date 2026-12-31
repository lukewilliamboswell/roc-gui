//! One mounted application: the program's state on one side, the node tree
//! on the other, and the only route between them.

use crate::Result;
use crate::batch::{self, Applied, Effect, NAMES, OPCODES, Stage};
use crate::event::{self, policy};
use crate::tree::{Changes, Key, Tree};
use roc_gui_observe::{self as observe, Recorder};
use std::cell::RefCell;
use std::collections::VecDeque;

/// The most deferred tasks that wait at once. A program has one, and so has
/// each `Signals` island in a Tea program.
const MAX_OPPORTUNITIES: usize = 4096;

/// The compiled application. Natively this calls Roc; on the web it calls
/// the application's own module. Each call answers one command batch.
pub trait Program {
    fn mount(&mut self, boot: &[u8]) -> Vec<u8>;
    fn event(&mut self, node: u32, handler: u32, payload: &[u8]) -> Vec<u8>;
    /// An event that brings handles, which move into the program.
    fn handles(&mut self, node: u32, handler: u32, record: &[u8], handles: &[u64]) -> Vec<u8>;
    /// The answer to request `id`, in a turn that `settle` ends.
    fn collect(&mut self, id: u64, record: &[u8], handles: &[u64]);
    fn settle(&mut self) -> Vec<u8>;
    /// Why the last call did not finish. The program can't be called again.
    /// A native program has no such answer, because its process ends.
    fn fault(&self) -> Option<String> {
        None
    }
    /// What the program allocated on this thread so far, where that is known.
    fn allocations(&self) -> Option<Allocations> {
        None
    }
}

/// Allocator calls and bytes over a program's life. A block that grows counts
/// as freed and allocated again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Allocations {
    pub calls: u64,
    pub bytes: u64,
    pub free_calls: u64,
    pub free_bytes: u64,
}

/// Counters over the session's life. Each is counted where the work happens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Totals {
    /// Calls into the program that answered a batch.
    pub turns: u64,
    pub commands: u64,
    pub command_bytes: u64,
    pub by_opcode: [u64; OPCODES],
    /// Nodes created or changed in value, summed over the view's syncs.
    pub nodes_changed: u64,
    pub nodes_removed: u64,
}

impl Default for Totals {
    fn default() -> Self {
        Self {
            turns: 0,
            commands: 0,
            command_bytes: 0,
            by_opcode: [0; OPCODES],
            nodes_changed: 0,
            nodes_removed: 0,
        }
    }
}

pub struct Session {
    program: Box<dyn Program>,
    tree: Tree,
    totals: Totals,
    effects: VecDeque<Effect>,
    /// Generations of deferred tasks that have not run or been cancelled.
    opportunities: VecDeque<u64>,
    fault: Option<String>,
    recorder: Recorder,
    /// The tick that is under way: its id, cause and start.
    tick: Option<(u64, &'static str, u64)>,
}

/// One call into the program, for its record.
struct Call<'a> {
    kind: &'static str,
    /// The node and handler of an event.
    target: Option<(u32, u32)>,
    payload_bytes: usize,
    /// The requests that it answers, whether for the last time, and the bytes.
    answers: &'a [(u64, bool, usize)],
}

/// A turn that is recorded and has not ended.
struct UnderWay {
    recorder: Recorder,
    /// The turn's tick: its id, cause and start.
    tick: (u64, &'static str, u64),
    id: u64,
    kind: &'static str,
    element: Option<String>,
    event: Option<String>,
    target: Option<(u32, u32)>,
    payload_bytes: u64,
    start_ns: u64,
    /// What the program had allocated before it.
    before: Option<Allocations>,
}

/// How far a turn went once the program had it.
struct Ran {
    outcome: &'static str,
    /// When the program was done.
    ran: u64,
    end_ns: u64,
    /// The number and the bytes of the commands that were applied.
    commands: Option<(u64, u64)>,
    allocated: Option<Allocations>,
}

thread_local! {
    /// The turn that a crash on this thread cuts short.
    static UNDER_WAY: RefCell<Option<UnderWay>> = const { RefCell::new(None) };
}

impl UnderWay {
    fn end(self, ran: Ran) {
        let used = ran
            .allocated
            .zip(self.before)
            .map(|(now, before)| Allocations {
                calls: now.calls - before.calls,
                bytes: now.bytes - before.bytes,
                free_calls: now.free_calls - before.free_calls,
                free_bytes: now.free_bytes - before.free_bytes,
            });
        // Without commands there was nothing to apply.
        let apply_ns = (ran.outcome != CRASHED).then(|| ran.end_ns - ran.ran);
        self.recorder.write(|| observe::Turn {
            id: self.id,
            tick_id: self.tick.0,
            kind: self.kind,
            element: self.element,
            event: self.event,
            node: self.target.map(|(node, _)| node.into()),
            handler: self.target.map(|(_, handler)| handler.into()),
            start_ns: self.start_ns,
            end_ns: ran.end_ns,
            outcome: ran.outcome,
            roc_ns: ran.ran - self.start_ns,
            apply_ns,
            payload_bytes: self.payload_bytes,
            commands: ran.commands.map(|(count, _)| count),
            command_bytes: ran.commands.map(|(_, bytes)| bytes),
            alloc_calls: used.map(|used| used.calls),
            alloc_bytes: used.map(|used| used.bytes),
            free_calls: used.map(|used| used.free_calls),
            free_bytes: used.map(|used| used.free_bytes),
        });
    }

    /// End the turn before the view could take anything in, and its tick too.
    fn cut_short(self, ran: Ran) {
        let (id, cause, start_ns) = self.tick;
        let (recorder, end_ns) = (self.recorder.clone(), ran.end_ns);
        self.end(ran);
        recorder.write(|| observe::Tick {
            id,
            cause,
            start_ns,
            end_ns,
        });
    }

    fn crash(self, allocated: Option<Allocations>) {
        let Some(at) = self.recorder.now() else {
            return;
        };
        self.cut_short(Ran {
            outcome: CRASHED,
            ran: at,
            end_ns: at,
            commands: None,
            allocated,
        });
    }
}

const CRASHED: &str = "crashed";

/// The program crashed on this thread and never returns. Record the turn that
/// it was in as far as it went. `allocated` is what the program has allocated
/// on this thread, as [`Program::allocations`] says it.
pub fn crashed(allocated: Option<Allocations>) {
    if let Some(turn) = UNDER_WAY.take() {
        turn.crash(allocated);
    }
}

impl Session {
    /// Mount `program` with its boot bytes.
    pub fn mount(program: Box<dyn Program>, boot: &[u8]) -> Result<Self> {
        Self::mount_recorded(program, boot, Recorder::off())
    }

    /// Mount `program` and record what it does.
    pub fn mount_recorded(
        program: Box<dyn Program>,
        boot: &[u8],
        recorder: Recorder,
    ) -> Result<Self> {
        let mut session = Self {
            program,
            tree: Tree::new(),
            totals: Totals::default(),
            effects: VecDeque::new(),
            opportunities: VecDeque::new(),
            fault: None,
            recorder,
            tick: None,
        };
        let call = Call {
            kind: "mount",
            target: None,
            payload_bytes: boot.len(),
            answers: &[],
        };
        session.turn(call, |program| program.mount(boot))?;
        Ok(session)
    }

    pub fn recorder(&self) -> &Recorder {
        &self.recorder
    }

    /// What the program allocated so far, where that is known.
    pub fn allocations(&self) -> Option<Allocations> {
        self.program.allocations()
    }

    /// The nodes to draw. It is empty once a batch was refused, because the
    /// half of the batch before the defect is no state of the application.
    pub fn tree(&self) -> &Tree {
        &self.tree
    }

    pub fn totals(&self) -> &Totals {
        &self.totals
    }

    /// Why the session stopped taking events, if it did.
    pub fn fault(&self) -> Option<&str> {
        self.fault.as_deref()
    }

    /// Stop for good, because the application asked for something that has
    /// no meaning. Its tree and every effect that waits are dropped, and each
    /// later call answers the same reason.
    pub fn stop(&mut self, reason: &str) {
        if self.fault.is_none() {
            self.fault = Some(reason.to_owned());
        }
        self.tree.abandon();
        self.effects.clear();
        self.opportunities.clear();
        self.tick = None;
    }

    /// What changed since the last call, for the view to redraw. The view
    /// says with `taken_in` when it is done.
    pub fn take_changes(&mut self) -> Changes {
        self.tree.take_changes()
    }

    /// The view has taken in `changes`, which ends the tick. `start_ns` is
    /// when it began, by the recorder's clock.
    pub fn taken_in(&mut self, start_ns: Option<u64>, changes: &Changes) {
        self.totals.nodes_changed += changes.changed.len() as u64;
        self.totals.nodes_removed += changes.removed.len() as u64;
        let (Some(start_ns), Some(end_ns), Some((tick_id, cause, began))) =
            (start_ns, self.recorder.now(), self.tick.take())
        else {
            return;
        };
        self.recorder.sync(
            observe::TreeSync {
                id: self.recorder.id(),
                tick_id,
                start_ns,
                end_ns,
            },
            &[
                ("node-update", changes.changed.len()),
                ("child-list", changes.structure.len()),
                ("node-move", changes.moved.len()),
                ("node-remove", changes.removed.len()),
            ],
        );
        self.recorder.write(|| observe::Tick {
            id: tick_id,
            cause,
            start_ns: began,
            end_ns,
        });
    }

    /// The effects that wait to be performed, oldest first.
    pub fn take_effects(&mut self) -> VecDeque<Effect> {
        std::mem::take(&mut self.effects)
    }

    /// Deliver `payload` to the listener for `name` at `key` or above it.
    /// Answers whether anything listened.
    pub fn deliver(
        &mut self,
        key: Key,
        name: &str,
        payload: impl FnOnce(u8) -> Vec<u8>,
    ) -> Result<bool> {
        self.healthy()?;
        let Some((node, listener)) = self.tree.event(key, name) else {
            return Ok(false);
        };
        self.event(node, listener.handler, &payload(listener.kind))?;
        Ok(true)
    }

    /// Deliver a person's edit of the attribute `name`. Afterwards the
    /// attribute is the text to show: the edit, or what the program made of
    /// it. Answers whether anything listened.
    pub fn edit(&mut self, key: Key, name: &str, event: &str, text: &str) -> Result<bool> {
        self.healthy()?;
        let Some((node, listener)) = self.tree.mounted_event(key, event) else {
            return Ok(false);
        };
        if listener.policies & policy::EDITED != 0 {
            self.tree.assume_attr(key, name, text);
        }
        self.event(node, listener.handler, text.as_bytes())?;
        Ok(true)
    }

    /// Deliver to exactly this listener.
    pub fn event(&mut self, node: u32, handler: u32, payload: &[u8]) -> Result<()> {
        self.route("event", node, handler, payload)
    }

    fn route(&mut self, kind: &'static str, node: u32, handler: u32, payload: &[u8]) -> Result<()> {
        let call = Call {
            kind,
            target: (node != event::PRIVATE_NODE).then_some((node, handler)),
            payload_bytes: payload.len(),
            answers: &[],
        };
        self.turn(call, |program| program.event(node, handler, payload))
    }

    pub fn handles(
        &mut self,
        node: u32,
        handler: u32,
        record: &[u8],
        handles: &[u64],
    ) -> Result<()> {
        let call = Call {
            kind: "handles",
            target: Some((node, handler)),
            payload_bytes: record.len(),
            answers: &[],
        };
        self.turn(call, |program| {
            program.handles(node, handler, record, handles)
        })
    }

    /// Deliver every answer in one turn, so that the view is refreshed once.
    pub fn answers<'a>(
        &mut self,
        answers: impl IntoIterator<Item = (u64, &'a [u8], &'a [u64])>,
    ) -> Result<()> {
        let answers: Vec<_> = answers.into_iter().collect();
        if answers.is_empty() {
            return self.healthy();
        }
        let delivered: Vec<_> = answers
            .iter()
            .map(|(id, record, _)| (*id, event::is_last(record), record.len()))
            .collect();
        let call = Call {
            kind: "answers",
            target: None,
            payload_bytes: delivered.iter().map(|(_, _, bytes)| bytes).sum(),
            answers: &delivered,
        };
        self.turn(call, |program| {
            for (id, record, handles) in answers {
                program.collect(id, record, handles);
            }
            program.settle()
        })
    }

    /// Run the oldest deferred task. Answers whether there was one.
    pub fn run_opportunity(&mut self) -> Result<bool> {
        self.healthy()?;
        let Some(generation) = self.opportunities.pop_front() else {
            return Ok(false);
        };
        let payload = event::opportunity(generation);
        self.route("opportunity", event::PRIVATE_NODE, 0, &payload)?;
        Ok(true)
    }

    fn healthy(&self) -> Result<()> {
        match &self.fault {
            Some(fault) => Err(fault.clone()),
            None => Ok(()),
        }
    }

    /// Call into the program, apply its batch and record both.
    fn turn(
        &mut self,
        call: Call<'_>,
        run: impl FnOnce(&mut dyn Program) -> Vec<u8>,
    ) -> Result<()> {
        self.healthy()?;
        let under_way = self.recorder.now().map(|start_ns| {
            let target = call.target;
            let target = target.and_then(|(node, handler)| self.tree.listening(node, handler));
            let (element, event) = target.unzip();
            let id = self.recorder.id();
            let tick = *self
                .tick
                .get_or_insert_with(|| (self.recorder.id(), call.kind, start_ns));
            UnderWay {
                recorder: self.recorder.clone(),
                tick,
                id,
                kind: call.kind,
                element,
                event,
                target: call.target,
                payload_bytes: call.payload_bytes as u64,
                start_ns,
                before: self.allocations(),
            }
        });
        UNDER_WAY.set(under_way);
        let batch = run(&mut *self.program);
        let under_way = UNDER_WAY.take();
        let ran = self.recorder.now();
        if let Some(reason) = self.program.fault() {
            if let Some(turn) = under_way {
                self.tick = None;
                turn.crash(self.allocations());
            }
            // The last batch was whole, so the tree stays to be looked at.
            self.fault = Some(reason.clone());
            self.effects.clear();
            self.opportunities.clear();
            return Err(reason);
        }
        let applied = batch::apply(&mut self.tree, &batch).and_then(|applied| {
            self.place_in_startup(call.kind, applied.stage)?;
            self.defer(&applied)?;
            Ok(applied)
        });
        let mut applied = match applied {
            Ok(applied) => applied,
            Err(error) => {
                if let (Some(turn), Some(ran), Some(end_ns)) = (under_way, ran, self.recorder.now())
                {
                    turn.cut_short(Ran {
                        outcome: "faulted",
                        ran,
                        end_ns,
                        commands: None,
                        allocated: self.allocations(),
                    });
                }
                self.stop(&error);
                return Err(error);
            }
        };
        self.count(&applied);
        if let (Some(turn), Some(ran)) = (under_way, ran) {
            let id = turn.id;
            let end_ns = self.recorder.now().unwrap_or(ran);
            turn.end(Ran {
                outcome: "complete",
                ran,
                end_ns,
                commands: Some((applied.commands, applied.bytes as u64)),
                allocated: self.allocations(),
            });
            self.record_batch(id, end_ns, &call, &applied);
        }
        self.effects
            .extend(applied.effects.drain(..).filter(|effect| {
                // `defer` has these.
                !matches!(effect, Effect::Opportunity { .. })
            }));
        if applied.stage == Stage::Cold {
            self.route("startup-ack", event::PRIVATE_NODE, 0, &event::startup_ack())?;
        }
        Ok(())
    }

    /// A first page from a catalogue is acknowledged once, and nothing else
    /// takes part in that.
    fn place_in_startup(&self, call: &str, stage: Stage) -> Result<()> {
        match (call, stage) {
            ("mount", Stage::Ordinary | Stage::Cold) | ("startup-ack", Stage::Complete) => Ok(()),
            ("startup-ack", _) => {
                Err("the program did not complete the start that was acknowledged".into())
            }
            (_, Stage::Ordinary) => Ok(()),
            _ => Err("the program starts again after it was mounted".into()),
        }
    }

    /// Queue and cancel the deferred tasks that a batch names.
    fn defer(&mut self, applied: &Applied) -> Result<()> {
        for effect in &applied.effects {
            let &Effect::Opportunity { run, generation } = effect else {
                continue;
            };
            let at = self
                .opportunities
                .iter()
                .position(|&other| other == generation);
            match (run, at) {
                (true, None) if self.opportunities.len() < MAX_OPPORTUNITIES => {
                    self.opportunities.push_back(generation)
                }
                (true, None) => return Err("too many deferred tasks wait".into()),
                (true, Some(_)) => {
                    return Err(format!("deferred task {generation} is asked for twice"));
                }
                (false, Some(at)) => {
                    self.opportunities.remove(at);
                }
                (false, None) => {
                    return Err(format!("deferred task {generation} does not wait"));
                }
            }
        }
        Ok(())
    }

    /// Record a turn's commands, the answers it took and what it asked for.
    fn record_batch(&self, turn_id: u64, at_ns: u64, call: &Call<'_>, applied: &Applied) {
        for (opcode, &count) in applied.by_opcode.iter().enumerate() {
            if count > 0 {
                self.recorder.write(|| observe::Command {
                    turn_id,
                    opcode: opcode as u64,
                    name: NAMES[opcode],
                    count,
                });
            }
        }
        let write = |event, request, ticket, asked: Option<(u16, usize)>, bytes| {
            self.recorder.write(|| observe::Effect {
                id: self.recorder.id(),
                turn_id,
                at_ns,
                event,
                request,
                ticket,
                kind: asked.map(|(kind, _)| kind.into()),
                service: asked.map(|(kind, _)| batch::service(kind)),
                bytes: asked.map(|(_, len)| len).or(bytes).map(|len| len as u64),
            });
        };
        for &(id, last, len) in call.answers {
            let event = if last { "delivered" } else { "updated" };
            write(event, Some(id), None, None, Some(len));
        }
        let asked = |call: &batch::Call| Some((call.kind, call.body.len()));
        for effect in &applied.effects {
            match effect {
                Effect::Request { id, call } => {
                    write("requested", Some(*id), None, asked(call), None)
                }
                Effect::Command(call) => write("commanded", None, None, asked(call), None),
                Effect::Wait { ticket, call } => {
                    write("waiting", None, Some(*ticket), asked(call), None)
                }
                Effect::Send { ticket, id } => write("sent", Some(*id), Some(*ticket), None, None),
                Effect::Drop { ticket } => write("dropped", None, Some(*ticket), None, None),
                Effect::Cancel { id } => write("cancelled", Some(*id), None, None, None),
                _ => {}
            }
        }
    }

    fn count(&mut self, applied: &Applied) {
        let totals = &mut self.totals;
        totals.turns += 1;
        totals.commands += applied.commands;
        totals.command_bytes += applied.bytes as u64;
        for (total, count) in totals.by_opcode.iter_mut().zip(applied.by_opcode) {
            *total += count;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use roc_gui_observe::{Family, Row, Script, Value};
    use std::sync::{Arc, Mutex};

    /// Answers one prepared batch to each call.
    struct Prepared(VecDeque<Vec<u8>>);

    impl Prepared {
        fn next(&mut self) -> Vec<u8> {
            self.0.pop_front().unwrap()
        }
    }

    impl Program for Prepared {
        fn mount(&mut self, _: &[u8]) -> Vec<u8> {
            self.next()
        }
        fn event(&mut self, _: u32, _: u32, _: &[u8]) -> Vec<u8> {
            self.next()
        }
        fn handles(&mut self, _: u32, _: u32, _: &[u8], _: &[u64]) -> Vec<u8> {
            self.next()
        }
        fn collect(&mut self, _: u64, _: &[u8], _: &[u64]) {}
        fn settle(&mut self) -> Vec<u8> {
            self.next()
        }
    }

    struct Kept(Arc<Mutex<Vec<Row>>>);

    impl observe::Sink for Kept {
        fn record(&mut self, row: Row) -> bool {
            self.0.lock().unwrap().push(row);
            true
        }
        fn finish(&mut self, _: Vec<Row>) -> std::result::Result<(), String> {
            Ok(())
        }
    }

    fn request(id: u64) -> Vec<u8> {
        let mut bytes = vec![0, 32];
        bytes.extend(id.to_le_bytes());
        bytes.extend(7_u16.to_le_bytes());
        bytes.extend([0; 8]);
        bytes.extend(3_u32.to_le_bytes());
        bytes.extend([1, 2, 3]);
        bytes
    }

    #[test]
    fn a_request_is_recorded_from_asking_to_delivery() {
        let kept = Arc::new(Mutex::new(Vec::new()));
        let recorder = Recorder::start(
            Box::new(Kept(kept.clone())),
            Box::new(|| 0),
            Vec::new(),
            Vec::new(),
        );
        let program = Prepared(VecDeque::from([request(9), Vec::new(), Vec::new()]));
        let mut session = Session::mount_recorded(Box::new(program), &[1, 2], recorder).unwrap();
        let answer = |last| event::answer(last, 5, 0, &[]);
        session.answers([(9, &answer(false)[..], &[][..])]).unwrap();
        session.answers([(9, &answer(true)[..], &[][..])]).unwrap();
        let start = session.recorder().now();
        let changes = session.take_changes();
        session.taken_in(start, &changes);
        let rows = kept.lock().unwrap();
        let of = |family, column: usize| -> Vec<Value> {
            rows.iter()
                .filter(|row| row.family == family)
                .map(|row| row.values[column].clone())
                .collect()
        };
        let text = |words: [&str; 3]| words.map(|word| Value::Text(word.into()));
        assert_eq!(
            of(Family::Effect, 3),
            text(["requested", "updated", "delivered"])
        );
        assert_eq!(
            of(Family::Effect, 4),
            [Value::Int(9), Value::Int(9), Value::Int(9)]
        );
        assert_eq!(
            of(Family::Effect, 8),
            [Value::Int(3), Value::Int(12), Value::Int(12)]
        );
        assert_eq!(of(Family::Turn, 2), text(["mount", "answers", "answers"]));
        // This program does not know what it allocates.
        assert_eq!(
            of(Family::Turn, column("alloc_calls")),
            [Value::Null, Value::Null, Value::Null]
        );
        // All turns came before the view took anything in: one tick.
        assert_eq!(of(Family::Tick, 1), [Value::Text("mount".into())]);
        assert_eq!(of(Family::Command, 2), [Value::Text("SERVICE_FX".into())]);
    }

    /// The turns and ticks of a run, each a row of values.
    fn kept_rows(run: impl FnOnce(Recorder)) -> [Vec<Vec<Value>>; 2] {
        let kept = Arc::new(Mutex::new(Vec::new()));
        let clock = std::sync::atomic::AtomicU64::new(0);
        run(Recorder::start(
            Box::new(Kept(kept.clone())),
            Box::new(move || clock.fetch_add(1, std::sync::atomic::Ordering::Relaxed)),
            Vec::new(),
            Vec::new(),
        ));
        let rows = kept.lock().unwrap();
        [Family::Turn, Family::Tick].map(|family| {
            let of = rows.iter().filter(|row| row.family == family);
            of.map(|row| row.values.clone()).collect()
        })
    }

    /// The place of a column of a turn.
    fn column(name: &str) -> usize {
        let mut columns = Family::Turn.columns().iter();
        columns.position(|(known, _)| *known == name).unwrap()
    }

    /// The columns of a turn from `outcome` to `command_bytes`.
    fn went(turn: &[Value]) -> &[Value] {
        &turn[column("outcome")..=column("command_bytes")]
    }

    #[test]
    fn a_crash_is_recorded_as_far_as_the_turn_went() {
        let [turns, ticks] = kept_rows(|recorder| {
            let mut session = Session::mount_recorded(Box::new(Crashes), &[], recorder).unwrap();
            let _ = session.event(1, 1, &[7, 7]);
        });
        let word = |text: &str| Value::Text(text.into());
        assert_eq!(turns.len(), 2);
        assert_eq!(went(&turns[0])[0], word("complete"));
        assert_eq!(
            went(&turns[1]),
            [
                word("crashed"),
                Value::Int(1),
                Value::Null,
                Value::Int(2),
                Value::Null,
                Value::Null
            ]
        );
        // The program allocated twice before it crashed.
        assert_eq!(turns[1][column("alloc_calls")], Value::Int(2));
        // The mount and the event share the tick, which the crash ended.
        assert_eq!(ticks.len(), 1);
        assert_eq!(ticks[0][0], turns[1][1]);
        assert_eq!(ticks[0][3], turns[1][column("end_ns")]);
        // Without a turn under way a crash adds nothing.
        crashed(None);
    }

    /// Says that it crashed in its first event, as the host does before the
    /// process ends.
    struct Crashes;

    impl Program for Crashes {
        fn mount(&mut self, _: &[u8]) -> Vec<u8> {
            Vec::new()
        }
        fn event(&mut self, _: u32, _: u32, _: &[u8]) -> Vec<u8> {
            crashed(Some(Allocations {
                calls: 2,
                ..Default::default()
            }));
            Vec::new()
        }
        fn handles(&mut self, _: u32, _: u32, _: &[u8], _: &[u64]) -> Vec<u8> {
            unreachable!("this program only hears an event")
        }
        fn collect(&mut self, _: u64, _: &[u8], _: &[u64]) {}
        fn settle(&mut self) -> Vec<u8> {
            unreachable!("this program only hears an event")
        }
        fn allocations(&self) -> Option<Allocations> {
            Some(Allocations::default())
        }
    }

    #[test]
    fn refused_commands_are_recorded_as_a_fault() {
        let [turns, ticks] = kept_rows(|recorder| {
            let program = Prepared(VecDeque::from([vec![255]]));
            assert!(Session::mount_recorded(Box::new(program), &[], recorder).is_err());
        });
        assert_eq!((turns.len(), ticks.len()), (1, 1));
        let [outcome, _, apply_ns, _, commands, _] = went(&turns[0]) else {
            panic!("six columns");
        };
        assert_eq!(*outcome, Value::Text("faulted".into()));
        assert_eq!((apply_ns, commands), (&Value::Int(1), &Value::Null));
    }

    #[test]
    fn a_session_counts_the_same_when_it_is_recorded() {
        let totals = |recorder| {
            let program = Prepared(VecDeque::from([request(1)]));
            let session = Session::mount_recorded(Box::new(program), &[], recorder).unwrap();
            *session.totals()
        };
        let script = Box::new(Script::default());
        let on = Recorder::start(script, Box::new(|| 0), Vec::new(), Vec::new());
        assert_eq!(totals(Recorder::off()), totals(on));
    }

    /// Stops in its first event.
    struct Stops {
        stopped: bool,
    }

    impl Program for Stops {
        fn mount(&mut self, _: &[u8]) -> Vec<u8> {
            Vec::new()
        }
        fn event(&mut self, _: u32, _: u32, _: &[u8]) -> Vec<u8> {
            self.stopped = true;
            Vec::new()
        }
        fn handles(&mut self, _: u32, _: u32, _: &[u8], _: &[u64]) -> Vec<u8> {
            unreachable!("a stopped program is not called")
        }
        fn collect(&mut self, _: u64, _: &[u8], _: &[u64]) {
            unreachable!("a stopped program is not called")
        }
        fn settle(&mut self) -> Vec<u8> {
            unreachable!("a stopped program is not called")
        }
        fn fault(&self) -> Option<String> {
            self.stopped.then(|| "it stopped".into())
        }
    }

    #[test]
    fn a_program_that_stops_ends_the_session() {
        let mut session = Session::mount(Box::new(Stops { stopped: false }), &[]).unwrap();
        assert_eq!(session.event(1, 1, &[]), Err("it stopped".into()));
        assert_eq!(session.fault(), Some("it stopped"));
        assert_eq!(session.totals().turns, 1);
        assert!(session.run_opportunity().is_err());
        assert!(session.handles(1, 1, &[], &[]).is_err());
        assert!(session.answers([(1, &[][..], &[][..])]).is_err());
    }

    /// Records each call beside the batches that it answers.
    struct Heard {
        batches: Prepared,
        calls: Arc<Mutex<Vec<String>>>,
    }

    impl Program for Heard {
        fn mount(&mut self, _: &[u8]) -> Vec<u8> {
            self.batches.next()
        }
        fn event(&mut self, node: u32, handler: u32, payload: &[u8]) -> Vec<u8> {
            let call = format!("event {node} {handler} {payload:?}");
            self.calls.lock().unwrap().push(call);
            self.batches.next()
        }
        fn handles(&mut self, node: u32, handler: u32, record: &[u8], held: &[u64]) -> Vec<u8> {
            let call = format!("handles {node} {handler} {record:?} {held:?}");
            self.calls.lock().unwrap().push(call);
            self.batches.next()
        }
        fn collect(&mut self, id: u64, record: &[u8], held: &[u64]) {
            let call = format!("answer {id} {record:?} {held:?}");
            self.calls.lock().unwrap().push(call);
        }
        fn settle(&mut self) -> Vec<u8> {
            self.batches.next()
        }
    }

    fn heard<const N: usize>(batches: [&[u8]; N]) -> (Result<Session>, Arc<Mutex<Vec<String>>>) {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let program = Heard {
            batches: Prepared(batches.map(<[u8]>::to_vec).into()),
            calls: calls.clone(),
        };
        (Session::mount(Box::new(program), &[]), calls)
    }

    /// The first page and the answer to its acknowledgement, as the engine's
    /// own test expects them of its driver.
    const COLD: &[u8] = &[
        0, 28, 0, 0, 0, 0, 0, 10, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4, 0, 0, 0, b'c', b'o', b'l',
        b'd', 29,
    ];

    #[test]
    fn a_first_page_from_a_catalogue_is_acknowledged_once() {
        let (session, calls) = heard([COLD, &[0, 30]]);
        let session = session.unwrap();
        assert_eq!(*calls.lock().unwrap(), ["event 4294967295 0 [254]"]);
        assert_eq!(session.totals().turns, 2);
        assert_eq!(session.tree().len(), 2);
        assert!(session.effects.is_empty());

        // The acknowledgement must complete the start.
        for answer in [&[][..], &[0, 37, 0, 0, 0, 0], COLD] {
            assert!(heard([COLD, answer]).0.is_err());
        }
        // A start that was not begun can't complete.
        assert!(heard([&[0, 30]]).0.is_err());
        for later in [COLD, &[0, 30]] {
            let mut session = heard([&[], later]).0.unwrap();
            assert!(session.event(1, 1, &[]).is_err());
        }
    }

    fn opportunity(run: u8, generation: u8) -> Vec<u8> {
        vec![31, run, generation, 0, 0, 0, 0, 0, 0, 0]
    }

    /// The commands are those that the engine's `ready_arm` test expects.
    #[test]
    fn deferred_tasks_run_in_order_unless_they_are_cancelled() {
        let mut mount = vec![0];
        for (run, generation) in [(1, 1), (0, 1), (1, 2), (1, 9)] {
            mount.extend(opportunity(run, generation));
        }
        let (session, calls) = heard([&mount, &[], &[]]);
        let mut session = session.unwrap();
        assert!(session.take_effects().is_empty());
        assert_eq!(session.run_opportunity(), Ok(true));
        assert_eq!(session.run_opportunity(), Ok(true));
        assert_eq!(session.run_opportunity(), Ok(false));
        assert_eq!(
            *calls.lock().unwrap(),
            [
                "event 4294967295 0 [255, 2, 0, 0, 0, 0, 0, 0, 0]",
                "event 4294967295 0 [255, 9, 0, 0, 0, 0, 0, 0, 0]"
            ]
        );
        let twice = [vec![0], opportunity(1, 1), opportunity(1, 1)].concat();
        assert!(heard([&twice]).0.is_err());
        let unknown = [vec![0], opportunity(0, 1)].concat();
        assert!(heard([&unknown]).0.is_err());
    }

    #[test]
    fn handles_reach_the_program_in_order() {
        let (session, calls) = heard([&[], &[], &[]]);
        let mut session = session.unwrap();
        session
            .handles(4, 7, &event::files(&[], 2), &[9, 8])
            .unwrap();
        let answer = event::answer(true, 75, 1, &[]);
        session.answers([(3, &answer[..], &[6_u64][..])]).unwrap();
        assert_eq!(
            *calls.lock().unwrap(),
            [
                "handles 4 7 [0, 0, 0, 0, 2, 0, 0, 0] [9, 8]",
                "answer 3 [32, 1, 75, 0, 1, 0, 0, 0, 0, 0, 0, 0] [6]"
            ]
        );
    }

    /// A batch that breaks off after it changed the tree, moved a node and
    /// asked for effects leaves none of that to be read.
    #[test]
    fn a_refused_batch_leaves_nothing_to_draw_or_perform() {
        use crate::build::Commands;
        let mut mount = vec![0];
        let mut commands = Commands::new();
        commands
            .element(1, 0, 0, "row")
            .listen(1, 3, "press")
            .text(2, 1, 0, "one")
            .text(3, 1, 0, "two");
        mount.extend(commands.bytes());
        mount.extend([37, 1, 0, 0, 0, b'a']);
        mount.extend(opportunity(1, 1));
        let mut half = vec![0];
        let mut commands = Commands::new();
        commands.move_before(3, 2).set_text(2, "new").remove(3);
        half.extend(commands.bytes());
        half.extend([37, 1, 0, 0, 0, b'b', 99]);

        let mut session = heard([&mount, &half]).0.unwrap();
        let row = session.tree().key(1).unwrap();
        assert_eq!(session.tree().len(), 4);
        let reason = session
            .deliver(row, "press", |_| Vec::new())
            .expect_err("99 is no opcode");
        assert_eq!(session.fault(), Some(&*reason));

        assert_eq!(session.tree().len(), 1);
        assert!(session.tree().is_empty() && session.tree().key(1).is_none());
        // A view may still ask for a key that it has drawn.
        let gone = session.tree().node(row);
        assert!(matches!(gone.kind, crate::tree::Kind::Comment) && gone.children.is_empty());
        assert_eq!(session.tree().caption(row), "");
        assert!(session.take_effects().is_empty());
        assert_eq!(session.take_changes(), Changes::default());
        assert_eq!(session.totals().turns, 1);
        for answer in [
            session.deliver(row, "press", |_| Vec::new()),
            session.run_opportunity(),
            session.event(1, 3, &[]).map(|()| true),
            session.handles(1, 3, &[], &[]).map(|()| true),
            session.answers([]).map(|()| true),
        ] {
            assert_eq!(answer, Err(reason.clone()));
        }
    }

    #[test]
    fn a_view_that_refuses_the_tree_stops_the_session() {
        let mut session = heard([&[0, 37, 0, 0, 0, 0]]).0.unwrap();
        session.stop("no such element");
        session.stop("something later");
        assert_eq!(session.fault(), Some("no such element"));
        assert!(session.take_effects().is_empty());
        assert_eq!(session.event(1, 1, &[]), Err("no such element".into()));
    }
}
