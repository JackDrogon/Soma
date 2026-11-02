use soma_resource::handle::{Handle, Ref};
use soma_resource::port::Port;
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

    /// The stream's operations for the current call; the handle itself keeps the table only weakly.
    pub(crate) fn port(&self) -> Option<Port<K>> {
        self.handle
            .port()
    }

    /// The PTY read condition; ordinary pipe streams have no read gate.
    pub(crate) fn read_gate(&self) -> Option<CondRef> {
        self.gate
    }

    /// Hands the stream to its starter exactly once, without running tasks inside the borrow.
    pub(crate) fn start(&mut self) -> Option<(Port<K>, &mut Scope)> {
        if self.started {
            return None;
        }
        let port = self.port()?;
        self.started = true;
        Some((port, self.tasks_mut()))
    }
}
