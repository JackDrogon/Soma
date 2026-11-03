use std::cell::{Cell, RefCell};
use std::mem;
use std::os::fd::OwnedFd;

use bytes::BytesMut;
use soma_resource::kind::Socket;
use soma_resource::port::Port;
use soma_tmux_ipc::frame::FrameHeader;

use crate::imsg_codec::ImsgCodec;

/// Frames a peer's owners composed since the last turn edge (upstream: `imsg_compose()` into the msgbuf).
///
/// Dispatch composes replies without touching the socket; the role moves them to the socket's write queue at the
/// turn edge, so a reply and the `MSG_EXIT` that client maintenance queues after it leave in one write.
#[derive(Debug)]
pub(crate) struct PeerStage {
    /// Cleared when the peer is killed, ended or removed; frames already staged still go out.
    open: Cell<bool>,
    frames: RefCell<Staged>,
}

#[derive(Debug, Default)]
struct Staged {
    bytes: BytesMut,
    /// Each descriptor travels with the first byte of the frame that starts at its offset.
    fds: Vec<(usize, OwnedFd)>,
}

impl Default for PeerStage {
    fn default() -> Self {
        Self {
            open: Cell::new(true),
            frames: RefCell::default(),
        }
    }
}

impl PeerStage {
    /// Encodes one frame behind those already staged; a closed stage hands the descriptor back.
    pub(crate) fn compose(
        &self,
        header: FrameHeader,
        payload: &[u8],
        fd: Option<OwnedFd>,
    ) -> Result<(), Option<OwnedFd>> {
        if !self
            .open
            .get()
        {
            return Err(fd);
        }
        let mut staged = self
            .frames
            .borrow_mut();
        let at = staged
            .bytes
            .len();
        ImsgCodec::encode(header, payload, fd.is_some(), &mut staged.bytes);
        if let Some(fd) = fd {
            staged
                .fds
                .push((at, fd));
        }
        Ok(())
    }

    /// Stops accepting frames; frames already staged still reach the socket.
    pub(crate) fn close(&self) {
        self.open
            .set(false);
    }

    /// Whether frames wait for the turn edge.
    pub(crate) fn is_empty(&self) -> bool {
        self.frames
            .borrow()
            .bytes
            .is_empty()
    }

    /// Moves every staged frame onto the socket's write queue, in order.
    pub(crate) fn flush(&self, socket: &Port<Socket>) {
        let Staged {
            bytes,
            fds,
        } = mem::take(
            &mut *self
                .frames
                .borrow_mut(),
        );
        socket.write_with_fds(&bytes, fds);
    }
}
