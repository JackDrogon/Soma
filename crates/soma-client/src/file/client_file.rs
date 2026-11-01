use std::{io, mem};

use bstr::{BStr, BString};
use soma_kernel::model_key::ClientKey;
use soma_tmux_transport::peer_sender::PeerSender;

use super::client_file_io::ClientFileIo;
use super::file_protocol::file_append;
use super::file_stream::FileStream;

/// One client/server file stream tracked by the role registry.
/// Mirrors `struct client_file` from `file.c`. Stream numbers are scope-local;
/// remote server operations pin their client, and storage is reclaimed only
/// after terminal callback delivery and native resource retirement.
pub(crate) struct ClientFile {
    client: Option<ClientKey>,
    peer: Option<PeerSender>,
    stream: FileStream,
    path: BString,
    state: ClientFileState,
}

/// Owned payload, transport and callback state for one registered stream.
/// The first error is retained, completion is delivered at most once, and
/// callbacks/I/O leave registry storage before any reentrant effect runs.
pub(super) struct ClientFileState {
    buffer: Vec<u8>,
    io: Option<ClientFileIo>,
    continuation: FileContinuation,
    completion: FileCompletionState,
    error: Option<io::Error>,
    closed: bool,
    transport_done_pending: bool,
    push_pending: bool,
    shutdown_requested: bool,
}

impl ClientFileState {
    /// Borrows buffered bytes without transferring the pending payload.
    pub(crate) fn buffer(&self) -> &Vec<u8> {
        &self.buffer
    }

    /// Lends buffered bytes for in-place protocol updates.
    pub(crate) fn buffer_mut(&mut self) -> &mut Vec<u8> {
        &mut self.buffer
    }

    /// Transfers the pending payload, leaving an empty buffer during delivery.
    pub(crate) fn take_buffer(&mut self) -> Vec<u8> {
        mem::take(&mut self.buffer)
    }

    /// Restores buffered bytes after delivery or partial transmission.
    pub(crate) fn set_buffer(&mut self, buffer: Vec<u8>) {
        self.buffer = buffer;
    }

    /// Borrows native service state without detaching its resource handles.
    pub(crate) fn io(&self) -> Option<&ClientFileIo> {
        self.io
            .as_ref()
    }

    /// Lends native service state for progress and shutdown updates.
    pub(crate) fn io_mut(&mut self) -> &mut Option<ClientFileIo> {
        &mut self.io
    }

    /// Detaches native service state before resource or transport operations.
    pub(crate) fn take_io(&mut self) -> Option<ClientFileIo> {
        self.io
            .take()
    }

    /// Installs or restores native service state after external operations.
    pub(crate) fn set_io(&mut self, io: Option<ClientFileIo>) {
        self.io = io;
    }

    /// Lends the continuation slot for admission to synchronous delivery.
    pub(crate) fn continuation_mut(&mut self) -> &mut FileContinuation {
        &mut self.continuation
    }

    /// Restores continuation availability after synchronous delivery.
    pub(crate) fn set_continuation(&mut self, continuation: FileContinuation) {
        self.continuation = continuation;
    }

    /// Copies terminal delivery state without consuming its failure gate.
    pub(crate) fn completion(&self) -> FileCompletionState {
        self.completion
    }

    /// Commits terminal delivery state before the caller permits re-entry.
    pub(crate) fn set_completion(&mut self, completion: FileCompletionState) {
        self.completion = completion;
    }

    /// Borrows the retained first error for result encoding.
    pub(crate) fn error(&self) -> Option<&io::Error> {
        self.error
            .as_ref()
    }

    /// Transfers the retained error to terminal delivery, leaving no error.
    pub(crate) fn take_error(&mut self) -> Option<io::Error> {
        self.error
            .take()
    }

    /// Reports whether the stream has been closed to further input.
    pub(crate) fn closed(&self) -> bool {
        self.closed
    }

    /// Commits the caller's stream-close state without retiring native I/O.
    pub(crate) fn set_closed(&mut self, closed: bool) {
        self.closed = closed;
    }

    /// Reports a transport completion awaiting task retirement.
    pub(crate) fn transport_done_pending(&self) -> bool {
        self.transport_done_pending
    }

    /// Records whether transport completion still awaits service.
    pub(crate) fn set_transport_done_pending(&mut self, pending: bool) {
        self.transport_done_pending = pending;
    }

    /// Reports whether unsent peer bytes need another push.
    pub(crate) fn push_pending(&self) -> bool {
        self.push_pending
    }

    /// Records whether peer transmission needs another attempt.
    pub(crate) fn set_push_pending(&mut self, pending: bool) {
        self.push_pending = pending;
    }

    /// Reports whether shutdown has requested this stream's retirement.
    pub(crate) fn shutdown_requested(&self) -> bool {
        self.shutdown_requested
    }

    /// Commits shutdown intent without closing resources or scheduling delivery.
    pub(crate) fn set_shutdown_requested(&mut self, requested: bool) {
        self.shutdown_requested = requested;
    }

    /// Admits an empty open stream with the supplied callback and no native
    /// resource, errors or scheduled completion.
    fn new(continuation: bool) -> Self {
        Self {
            buffer: Vec::new(),
            io: None,
            continuation: if continuation {
                FileContinuation::Idle
            } else {
                FileContinuation::None
            },
            completion: FileCompletionState::Open,
            error: None,
            closed: false,
            transport_done_pending: false,
            push_pending: false,
            shutdown_requested: false,
        }
    }
}

/// Availability of the command-owned continuation; in-flight delivery excludes re-entry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum FileContinuation {
    None,
    Idle,
    InFlight,
}

impl FileContinuation {
    /// Takes the delivery slot exactly where the former callback was taken.
    pub(super) fn begin(&mut self) -> bool {
        if *self != Self::Idle {
            return false;
        }
        *self = Self::InFlight;
        true
    }
}

/// At-most-once terminal delivery state. Queued fixes the callback kind before
/// re-entry; Delivered keeps a failure gate after the owned error is moved out.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum FileCompletionState {
    Open,
    Queued(FileTerminalCallback),
    Delivered {
        failed: bool,
    },
}

/// Terminal delivery policy from `file.c`: Done reports the result, Check
/// reports write progress for exit checks, and Silent releases without callback.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum FileTerminalCallback {
    Done,
    Check,
    Silent,
}

impl ClientFile {
    /// Returns the optional client identity whose lifetime this stream pins.
    pub(crate) fn client(&self) -> Option<ClientKey> {
        self.client
    }

    /// Borrows peer send capability without sending under the registry borrow.
    pub(crate) fn peer(&self) -> Option<&PeerSender> {
        self.peer
            .as_ref()
    }

    /// Copies this stream's scope-local protocol identity.
    pub(super) fn stream(&self) -> FileStream {
        self.stream
    }

    /// Borrows the raw path retained for terminal delivery.
    pub(crate) fn path(&self) -> &BString {
        &self.path
    }

    /// Replaces the path retained for terminal delivery without opening it.
    pub(crate) fn set_path(&mut self, path: BString) {
        self.path = path;
    }

    /// Borrows stream progress and delivery state within the registry borrow.
    pub(super) fn state(&self) -> &ClientFileState {
        &self.state
    }

    /// Lends stream progress and delivery state for caller-controlled updates.
    pub(super) fn state_mut(&mut self) -> &mut ClientFileState {
        &mut self.state
    }

    /// Builds an unregistered stream with empty path/state. The caller chooses
    /// its registry scope and acquires any client pin before using the stream.
    pub(super) fn new(
        client: Option<ClientKey>,
        peer: Option<PeerSender>,
        stream: FileStream,
        continuation: bool,
    ) -> Self {
        Self {
            client,
            peer,
            stream,
            path: BString::default(),
            state: ClientFileState::new(continuation),
        }
    }

    /// Preserves the first stream failure so later shutdown/transport errors
    /// cannot replace the errno ultimately reported to the peer or callback.
    pub(super) fn record_error(&mut self, error: io::Error) {
        if self
            .state
            .error
            .is_none()
        {
            self.state
                .error = Some(error);
        }
    }

    /// Appends raw stream payload with the nonempty-allocation convention
    /// needed for an empty successful file buffer.
    pub(super) fn append_bytes(&mut self, bytes: &[u8]) {
        file_append(
            &mut self
                .state
                .buffer,
            bytes,
        );
    }
}

/// One observable step in a client file operation.
/// Borrows payload/path only for the callback invocation, never registry
/// storage across re-entry. Mirrors data, done and write-check callbacks in `file.c`.
pub enum ClientFileEvent<'a> {
    /// Delivers buffered input while the transfer is still open.
    Data {
        /// Raw bytes available for this synchronous delivery.
        bytes: &'a [u8],
    },
    /// Delivers the transfer's terminal result before its storage is released.
    Done {
        /// Raw path retained by the transfer for completion reporting.
        path: &'a BStr,
        /// Completed payload on success, or the first recorded I/O error.
        result: io::Result<&'a [u8]>,
    },
    /// Requests a write-completion check without delivering a payload.
    WriteProgress,
}
