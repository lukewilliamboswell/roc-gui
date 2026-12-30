//! One mounted application: the program's state on one side, the node tree
//! on the other, and the only route between them.

use crate::Result;
use crate::batch::{self, Applied, Effect, NAMES, OPCODES};
use crate::event;
use crate::tree::{Changes, EDITED_POLICY, Key, Kind, Tree};
use roc_gui_observe::{self as observe, Recorder};
use std::collections::VecDeque;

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
    /// The requests that it answers.
    answers: &'a [(u64, usize)],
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
        let Some((node, listener)) = self.tree.mounted_event(key, event) else {
            return Ok(false);
        };
        if listener.policies & EDITED_POLICY != 0 {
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
            .map(|(id, record, _)| (*id, record.len()))
            .collect();
        let call = Call {
            kind: "answers",
            target: None,
            payload_bytes: delivered.iter().map(|(_, bytes)| bytes).sum(),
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
        let measured = self.recorder.now().map(|start_ns| {
            let id = self.recorder.id();
            let tick = *self
                .tick
                .get_or_insert_with(|| (self.recorder.id(), call.kind, start_ns));
            (
                id,
                tick.0,
                start_ns,
                self.element(&call),
                self.allocations(),
            )
        });
        let batch = run(&mut *self.program);
        let ran = self.recorder.now();
        let applied = match self.program.fault() {
            Some(reason) => Err(reason),
            None => batch::apply(&mut self.tree, &batch),
        };
        let applied = match applied {
            Ok(applied) => applied,
            Err(error) => {
                self.fault = Some(error.clone());
                return Err(error);
            }
        };
        self.count(&applied);
        if let (Some((id, tick_id, start_ns, element, before)), Some(ran)) = (measured, ran) {
            let end_ns = self.recorder.now().unwrap_or(ran);
            let used = self
                .allocations()
                .zip(before)
                .map(|(now, before)| Allocations {
                    calls: now.calls - before.calls,
                    bytes: now.bytes - before.bytes,
                    free_calls: now.free_calls - before.free_calls,
                    free_bytes: now.free_bytes - before.free_bytes,
                });
            self.recorder.write(|| observe::Turn {
                id,
                tick_id,
                kind: call.kind,
                element,
                node: call.target.map(|(node, _)| node.into()),
                handler: call.target.map(|(_, handler)| handler.into()),
                start_ns,
                end_ns,
                roc_ns: ran - start_ns,
                apply_ns: end_ns - ran,
                payload_bytes: call.payload_bytes as u64,
                commands: applied.commands,
                command_bytes: applied.bytes as u64,
                alloc_calls: used.map(|used| used.calls),
                alloc_bytes: used.map(|used| used.bytes),
                free_calls: used.map(|used| used.free_calls),
                free_bytes: used.map(|used| used.free_bytes),
            });
            self.record_batch(id, end_ns, &call, &applied);
        }
        let mut acknowledge = false;
        for effect in applied.effects {
            match effect {
                Effect::StartupAck => acknowledge = true,
                Effect::Opportunity {
                    run: true,
                    generation,
                } => self.opportunities.push_back(generation),
                Effect::Opportunity {
                    run: false,
                    generation,
                } => self.opportunities.retain(|&other| other != generation),
                other => self.effects.push_back(other),
            }
        }
        if acknowledge {
            self.route("startup-ack", event::PRIVATE_NODE, 0, &event::startup_ack())?;
        }
        Ok(())
    }

    /// The kind of element that a call is about.
    fn element(&self, call: &Call<'_>) -> Option<String> {
        let key = self.tree.key(call.target?.0)?;
        match &self.tree.node(key).kind {
            Kind::Element(tag) => Some(tag.clone()),
            _ => None,
        }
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
                bytes: asked.map(|(_, len)| len).or(bytes).map(|len| len as u64),
            });
        };
        for &(id, len) in call.answers {
            write("delivered", Some(id), None, None, Some(len));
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
        let program = Prepared(VecDeque::from([request(9), Vec::new()]));
        let mut session = Session::mount_recorded(Box::new(program), &[1, 2], recorder).unwrap();
        session.answers([(9, &[5_u8, 6][..], &[][..])]).unwrap();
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
        let text = |words: [&str; 2]| words.map(|word| Value::Text(word.into()));
        assert_eq!(of(Family::Effect, 3), text(["requested", "delivered"]));
        assert_eq!(of(Family::Effect, 4), [Value::Int(9), Value::Int(9)]);
        assert_eq!(of(Family::Effect, 7), [Value::Int(3), Value::Int(2)]);
        assert_eq!(of(Family::Turn, 2), text(["mount", "answers"]));
        // This program does not know what it allocates.
        assert_eq!(of(Family::Turn, 13), [Value::Null, Value::Null]);
        // Both turns came before the view took anything in: one tick.
        assert_eq!(of(Family::Tick, 1), [Value::Text("mount".into())]);
        assert_eq!(of(Family::Command, 2), [Value::Text("SERVICE_FX".into())]);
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
        assert!(session.handles(1, 1, &[], &[]).is_err());
        assert!(session.answers([(1, &[][..], &[][..])]).is_err());
    }
}
