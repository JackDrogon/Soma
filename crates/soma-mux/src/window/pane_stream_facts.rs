use soma_pane_io::pane_io::PaneIo;
use soma_platform::osdep_linux;
use soma_resource_probe::recorder::imp;

bitflags::bitflags! {
    /// What a pane's byte streams look like right now, sampled by the caller for the model's rules.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct PaneStreamFacts: u8 {
        /// The pane still owns a PTY endpoint (it may already have lost its descriptor).
        const PTY_OPEN = 1;
        /// The PTY endpoint still has a live descriptor.
        const PTY_LIVE = 1 << 1;
        /// The pane owns a pipe-pane endpoint.
        const PIPE_OPEN = 1 << 2;
        /// The pipe has a live descriptor and bytes queued for the pipe child.
        const PIPE_BACKLOG = 1 << 3;
        /// The kernel still holds unread bytes on the PTY (`window_pane_destroy_ready()`'s FIONREAD check).
        const PTY_PENDING = 1 << 4;
    }
}

impl PaneStreamFacts {
    /// Samples endpoint ownership and queues without querying pending kernel PTY bytes.
    pub fn of(io: &PaneIo) -> Self {
        let mut facts = Self::empty();
        facts.set(
            Self::PTY_OPEN,
            io.endpoint()
                .is_some(),
        );
        facts.set(
            Self::PTY_LIVE,
            io.descriptor()
                .is_some(),
        );
        facts.set(
            Self::PIPE_OPEN,
            io.pipe_endpoint()
                .is_some(),
        );
        facts.set(
            Self::PIPE_BACKLOG,
            io.pipe_descriptor()
                .is_some()
                && io.pipe_queue() != 0,
        );
        facts
    }

    /// Observes pipe backlog and samples kernel PTY bytes at the destruction-readiness check.
    pub fn for_destroy_check(pane_id: u32, io: &PaneIo) -> Self {
        imp::observe_pipe_queue(pane_id, "destroy_ready", || {
            io.pipe_descriptor()?;
            Some(io.pipe_queue())
        });
        let mut facts = Self::of(io);
        // A backed-up pipe already prevents destruction, before the upstream pending-data query.
        if !facts.contains(Self::PIPE_BACKLOG) {
            facts.set(
                Self::PTY_PENDING,
                io.descriptor()
                    .is_some_and(osdep_linux::has_pending_data),
            );
        }
        facts
    }
}
