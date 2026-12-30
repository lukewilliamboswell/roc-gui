//! One mounted application: the program's state on one side, the node tree
//! on the other, and the only route between them.

use crate::Result;
use crate::batch::{self, Applied, Effect, OPCODES};
use crate::event;
use crate::tree::{Changes, Key, Tree};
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
}

/// Counters over the session's life. Each is counted where the work happens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Totals {
    /// Calls into the program that answered a batch.
    pub turns: u64,
    pub commands: u64,
    pub command_bytes: u64,
    pub by_opcode: [u64; OPCODES],
    /// Nodes created or changed in value, summed over turns.
    pub nodes_changed: u64,
}

impl Default for Totals {
    fn default() -> Self {
        Self {
            turns: 0,
            commands: 0,
            command_bytes: 0,
            by_opcode: [0; OPCODES],
            nodes_changed: 0,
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
}

impl Session {
    /// Mount `program` with its boot bytes.
    pub fn mount(program: Box<dyn Program>, boot: &[u8]) -> Result<Self> {
        let mut session = Self {
            program,
            tree: Tree::new(),
            totals: Totals::default(),
            effects: VecDeque::new(),
            opportunities: VecDeque::new(),
            fault: None,
        };
        let batch = session.program.mount(boot);
        session.apply(&batch)?;
        Ok(session)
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

    /// What changed since the last call, for the view to redraw.
    pub fn take_changes(&mut self) -> Changes {
        self.tree.take_changes()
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

    /// Deliver to exactly this listener.
    pub fn event(&mut self, node: u32, handler: u32, payload: &[u8]) -> Result<()> {
        self.healthy()?;
        let batch = self.program.event(node, handler, payload);
        self.apply(&batch)
    }

    pub fn handles(
        &mut self,
        node: u32,
        handler: u32,
        record: &[u8],
        handles: &[u64],
    ) -> Result<()> {
        self.healthy()?;
        let batch = self.program.handles(node, handler, record, handles);
        self.apply(&batch)
    }

    /// Deliver every answer in one turn, so that the view is refreshed once.
    pub fn answers<'a>(
        &mut self,
        answers: impl IntoIterator<Item = (u64, &'a [u8], &'a [u64])>,
    ) -> Result<()> {
        self.healthy()?;
        let mut any = false;
        for (id, record, handles) in answers {
            self.program.collect(id, record, handles);
            any = true;
        }
        if !any {
            return Ok(());
        }
        let batch = self.program.settle();
        self.apply(&batch)
    }

    /// Run the oldest deferred task. Answers whether there was one.
    pub fn run_opportunity(&mut self) -> Result<bool> {
        let Some(generation) = self.opportunities.pop_front() else {
            return Ok(false);
        };
        self.event(event::PRIVATE_NODE, 0, &event::opportunity(generation))?;
        Ok(true)
    }

    fn healthy(&self) -> Result<()> {
        match &self.fault {
            Some(fault) => Err(fault.clone()),
            None => Ok(()),
        }
    }

    fn apply(&mut self, batch: &[u8]) -> Result<()> {
        let applied = match self.program.fault() {
            Some(reason) => Err(reason),
            None => batch::apply(&mut self.tree, batch),
        };
        let applied = match applied {
            Ok(applied) => applied,
            Err(error) => {
                self.fault = Some(error.clone());
                return Err(error);
            }
        };
        self.count(&applied);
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
            self.event(event::PRIVATE_NODE, 0, &event::startup_ack())?;
        }
        Ok(())
    }

    fn count(&mut self, applied: &Applied) {
        let totals = &mut self.totals;
        totals.turns += 1;
        totals.commands += applied.commands;
        totals.command_bytes += applied.bytes as u64;
        for (total, count) in totals.by_opcode.iter_mut().zip(applied.by_opcode) {
            *total += count;
        }
        totals.nodes_changed += self.tree.changes().changed.len() as u64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
