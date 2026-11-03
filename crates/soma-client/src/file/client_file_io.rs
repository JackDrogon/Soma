use soma_resource::handle::Handle;
use soma_resource::kind::Fd;
use soma_resource::port::Port;
use soma_turn::scope::Scope;

/// Which way a local file stream moves bytes, fixed when the peer opens it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileDirection {
    /// `MSG_READ_OPEN`: bytes go from the descriptor to the peer.
    Read,
    /// `MSG_WRITE_OPEN`: bytes from the peer go to the descriptor.
    Write,
}

/// A local stream's descriptor in the role's resource table (upstream `cf->event`) and the tasks serving it.
///
/// Dropping it closes the descriptor and cancels the tasks, as `bufferevent_free()` plus `close()` do.
pub(super) struct ClientFileIo {
    stream: Handle<Fd>,
    direction: FileDirection,
    /// `None` until the role's start pass spawns the stream's I/O loop and session.
    tasks: Option<Scope>,
}

impl ClientFileIo {
    /// A stream whose tasks the role starts on its next file pass.
    pub(super) fn new(stream: Handle<Fd>, direction: FileDirection) -> Self {
        Self {
            stream,
            direction,
            tasks: None,
        }
    }

    pub(super) fn direction(&self) -> FileDirection {
        self.direction
    }

    /// The stream's operations while the role's table is alive.
    pub(super) fn port(&self) -> Option<Port<Fd>> {
        self.stream
            .port()
    }

    /// Bytes accepted from the peer and not yet written (upstream `EVBUFFER_LENGTH(cf->event->output)`).
    pub(super) fn unwritten(&self) -> usize {
        self.port()
            .map_or(0, |port| port.pending_write())
    }

    /// Hands out the stream once, with the scope its tasks belong to; later calls return `None`.
    pub(super) fn start(&mut self) -> Option<(FileDirection, Port<Fd>, &mut Scope)> {
        if self
            .tasks
            .is_some()
        {
            return None;
        }
        let port = self.port()?;
        Some((
            self.direction,
            port,
            self.tasks
                .insert(Scope::default()),
        ))
    }
}
