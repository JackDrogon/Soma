use std::rc::Rc;

use soma_resource::handle::{Handle, Ref};
use soma_resource::io::Io;
use soma_turn::condition::CondRef;
use soma_turn::scope::Scope;

/// One open byte stream of a pane: the table handle and the tasks that serve it.
pub struct PaneStream<K> {
    handle: Handle<K>,
    tasks: Scope,
    started: bool,
    gate: Option<CondRef>,
}

impl<K> PaneStream<K> {
    /// Keeps tasks unstarted until the pane passes its lifecycle open gate.
    pub(crate) fn new(handle: Handle<K>, gate: Option<CondRef>) -> Self {
        Self {
            handle,
            tasks: Scope::default(),
            started: false,
            gate,
        }
    }

    /// Names this stream without extending its lifetime.
    pub fn reference(&self) -> Ref<K> {
        self.handle
            .reference()
    }

    /// Lends cancellation ownership to the caller that starts the stream's tasks.
    pub fn tasks_mut(&mut self) -> &mut Scope {
        &mut self.tasks
    }

    /// Upgrades the handle's weak table reference only for the current operation.
    pub(crate) fn io(&self) -> Option<Rc<Io>> {
        self.handle
            .io()
    }

    /// The PTY read condition; ordinary pipe streams have no read gate.
    pub(crate) fn read_gate(&self) -> Option<CondRef> {
        self.gate
    }

    /// Hands the stream to its starter exactly once, without running tasks inside the borrow.
    pub(crate) fn start(&mut self) -> Option<(Ref<K>, &mut Scope)> {
        if self.started {
            return None;
        }
        self.started = true;
        Some((self.reference(), self.tasks_mut()))
    }
}
