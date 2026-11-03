use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::future::{self, Future};
use std::io;
use std::pin::pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use soma_resource::kind::Socket;
use soma_resource::port::{Port, Read};

use crate::peers::PeerId;

/// What a peer's session reports to the role, which dispatches synchronously.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PeerEvent {
    /// A read completed frames, or part of one; the role dispatches them, then the session reads again.
    Readable,
    /// The socket reached EOF or failed, or a bad peer's output drained: the peer ends.
    Ended,
}

/// Session reports waiting for the role's peer phase, oldest first.
#[derive(Debug, Default)]
pub(crate) struct ReadyPeers(RefCell<VecDeque<(PeerId, PeerEvent)>>);

impl ReadyPeers {
    fn push(&self, id: PeerId, event: PeerEvent) {
        self.0
            .borrow_mut()
            .push_back((id, event));
    }

    pub(crate) fn pop(&self) -> Option<(PeerId, PeerEvent)> {
        self.0
            .borrow_mut()
            .pop_front()
    }

    pub(crate) fn len(&self) -> usize {
        self.0
            .borrow()
            .len()
    }
}

/// Where a peer stands between its session and the role (upstream: whether `EV_READ` is armed, and `PEER_BAD`).
#[derive(Default)]
pub(crate) struct PeerGate {
    state: Cell<GateState>,
    /// The session's waker while it waits on this gate.
    waker: Cell<Option<Waker>>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum GateState {
    /// The session may read.
    #[default]
    Reading,
    /// The role has not yet dispatched what the last read completed.
    Dispatching,
    /// The peer reads nothing more and ends once its output drains.
    Bad,
}

impl PeerGate {
    /// The role dispatched the last read; the session may read again.
    pub(crate) fn dispatched(&self) {
        if self
            .state
            .get()
            == GateState::Dispatching
        {
            self.state
                .set(GateState::Reading);
            self.wake();
        }
    }

    /// The peer stops reading for good (upstream `proc_kill_peer()`).
    pub(crate) fn kill(&self) {
        if self
            .state
            .replace(GateState::Bad)
            != GateState::Bad
        {
            self.wake();
        }
    }

    fn is_bad(&self) -> bool {
        self.state
            .get()
            == GateState::Bad
    }

    fn wait(&self, cx: &mut Context<'_>) {
        self.waker
            .set(Some(
                cx.waker()
                    .clone(),
            ));
    }

    fn wake(&self) {
        if let Some(waker) = self
            .waker
            .take()
        {
            waker.wake();
        }
    }
}

/// One peer's read loop in the role's peer phase (upstream: the peer's read event in `proc_event_cb()`).
///
/// Frame dispatch needs the whole role, so the session only reads and reports; the role decodes and dispatches in the
/// same turn, then lets the session read again.
pub(crate) struct PeerSession {
    pub(crate) id: PeerId,
    pub(crate) socket: Port<Socket>,
    pub(crate) gate: Rc<PeerGate>,
    pub(crate) ready: Rc<ReadyPeers>,
}

impl PeerSession {
    pub(crate) async fn run(self) {
        // Step 1: one read, then wait while the role dispatches it; upstream re-arms reading only after dispatch.
        while let Some(read) = self
            .read_unless_bad()
            .await
        {
            if !matches!(read, Ok(Read::Data(_))) {
                self.ready
                    .push(self.id, PeerEvent::Ended);
                return;
            }
            self.gate
                .state
                .set(GateState::Dispatching);
            self.ready
                .push(self.id, PeerEvent::Readable);
            future::poll_fn(|cx| {
                if self
                    .gate
                    .state
                    .get()
                    != GateState::Dispatching
                {
                    return Poll::Ready(());
                }
                self.gate
                    .wait(cx);
                Poll::Pending
            })
            .await;
        }
        // Step 2: a bad peer reads nothing more and ends once the frames queued before it went bad are written
        // (upstream `PEER_BAD`).
        self.socket
            .withdraw_read();
        let _ = self
            .socket
            .flushed()
            .await;
        self.ready
            .push(self.id, PeerEvent::Ended);
    }

    /// The next read, or `None` once the peer is bad; a read cancelled by a kill keeps its bytes in the log.
    async fn read_unless_bad(&self) -> Option<io::Result<Read>> {
        let mut read = pin!(
            self.socket
                .read()
        );
        future::poll_fn(|cx| {
            if self
                .gate
                .is_bad()
            {
                return Poll::Ready(None);
            }
            self.gate
                .wait(cx);
            read.as_mut()
                .poll(cx)
                .map(Some)
        })
        .await
    }
}
