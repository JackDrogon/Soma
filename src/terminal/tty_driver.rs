/*****************************************************************************
 * Copyright (c) 2007 Nicholas Marriott <nicm@users.sourceforge.net>
 *
 * Permission to use, copy, modify, and distribute this software for any
 * purpose with or without fee is hereby granted, provided that the above
 * copyright notice and this permission notice appear in all copies.
 *
 * THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
 * WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
 * MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
 * ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
 * WHATSOEVER RESULTING FROM LOSS OF MIND, USE, DATA OR PROFITS, WHETHER IN
 * AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF
 * OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
 ****************************************************************************/

use std::io;
use std::os::fd::BorrowedFd;
use std::rc::Rc;
use std::sync::Weak;

use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
use rustix::io::{read, write};
use rustix::termios::{OptionalActions, Termios, Winsize, tcgetwinsize, tcsetattr};
use tokio::io::Interest;
use tokio::sync::{mpsc, watch};
use tokio::time::{Duration, sleep};

use crate::app::core::CoreState;
use crate::runtime::channel::{self, Queued};
use crate::runtime::flow::{
    IoTaskExit, ResourceEpoch, ResourceFlowProducer, TerminalCause, TransitBytes, TransportProgress,
    TtyChunkSequence,
};
use crate::runtime::io::{PollableTaskResource, TtyRestoreResource};
use crate::runtime::witness::Payload;
use crate::terminal::terminfo::tparm::{Param, Variables, expand};

const TTY_EVENT_CAPACITY: usize = 64;
pub(crate) const TTY_OUTPUT_CAPACITY: usize = 32;
const TTY_READ_QUANTUM: usize = 16 * 1024;
const TTY_RAW_ATTEMPTS: usize = 5;
const TTY_RAW_RETRY_DELAY: Duration = Duration::from_micros(100);

/// Reads the live terminal's kernel dimensions without changing its modes.
pub(crate) fn terminal_size(fd: BorrowedFd<'_>) -> Option<Winsize> {
    tcgetwinsize(fd).ok()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TtyTerminalCause {
    Eof,
    Cancelled,
    Failed(io::ErrorKind, Option<i32>),
}

pub(crate) enum TtyDriverEvent {
    Input {
        source: ResourceEpoch,
        /// Owned by the event until the client feeds it into its own key
        /// buffer, which then reports the same bytes from there.
        bytes: TransitBytes,
    },
    Ack {
        source: ResourceEpoch,
        bytes: usize,
    },
    Terminal {
        source: ResourceEpoch,
        cause: TtyTerminalCause,
    },
}

/// A TTY event's bytes are already witnessed by the transit buffer inside it,
/// so the channel adds nothing of its own.
impl Queued for TtyDriverEvent {
    #[cfg(soma_internal_resource_probe)]
    fn queued_payload(&self) -> (usize, usize) {
        (0, 0)
    }
}

pub(crate) type TtyEventSender = channel::Sender<TtyDriverEvent>;
pub(crate) type TtyEventReceiver = channel::Receiver<TtyDriverEvent>;

pub(crate) fn tty_event_channel() -> (TtyEventSender, TtyEventReceiver) {
    channel::bounded(TTY_EVENT_CAPACITY)
}

pub(crate) struct TtyOutputChunk {
    sequence: TtyChunkSequence,
    bytes: Vec<u8>,
}

impl TtyOutputChunk {
    /// Takes ownership of bytes already registered with the terminal's authoritative write progress.
    pub(crate) fn new(sequence: TtyChunkSequence, bytes: Vec<u8>) -> Self {
        Self {
            sequence,
            bytes,
        }
    }

    /// The progress record that owns this chunk's authoritative write cursor.
    pub(crate) fn sequence(&self) -> TtyChunkSequence {
        self.sequence
    }

    /// The owned output bytes, borrowed without copying their allocation.
    pub(crate) fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

/// The chunk the TTY task is writing out.
///
/// How much of it is still unwritten is not the task's to say: the owner shares
/// the authoritative [`TransportProgress`] and already reports every submitted
/// byte that has not reached the descriptor. What no owner can see is the
/// buffer those bytes sit in, so that is all this adds.
struct CurrentWrite {
    chunk: TtyOutputChunk,
    #[expect(dead_code, reason = "the witness is the point; it is never read")]
    witness: Payload,
}

impl CurrentWrite {
    fn hold(chunk: TtyOutputChunk) -> Self {
        Self {
            witness: Payload::hold_storage(
                chunk
                    .bytes
                    .capacity(),
            ),
            chunk,
        }
    }
}

/// A queued chunk's bytes are already counted by the owner: submitting it
/// registered them with the shared [`TransportProgress`], which keeps reporting
/// them until the descriptor really takes them. What no owner can see is the
/// buffer they are sitting in, so that is all the channel adds.
impl Queued for TtyOutputChunk {
    #[cfg(soma_internal_resource_probe)]
    fn queued_payload(&self) -> (usize, usize) {
        (
            0,
            self.bytes
                .capacity(),
        )
    }
}

pub(crate) type TtyOutputSender = channel::Sender<TtyOutputChunk>;
pub(crate) type TtyOutputReceiver = channel::Receiver<TtyOutputChunk>;

pub(crate) fn tty_output_channel() -> (TtyOutputSender, TtyOutputReceiver) {
    channel::bounded(TTY_OUTPUT_CAPACITY)
}

pub(crate) struct TtyTransport {
    source: ResourceEpoch,
    resource: PollableTaskResource,
    output: TtyOutputReceiver,
    events: TtyEventSender,
    cancel: watch::Receiver<bool>,
    progress: Rc<TransportProgress>,
    producer: ResourceFlowProducer,
    current_write: Option<CurrentWrite>,
    /// Input the event channel could not take yet. It keeps its transit
    /// witness while it is parked, so a task cancelled here does not drop the
    /// bytes out of the census.
    pending_input: Option<TransitBytes>,
}

/// A transport that ends still holding output owns bytes nobody else can
/// reach: the owner handed them over and from then on only the shared
/// [`TransportProgress`] reports them. Returning, being aborted and being
/// dropped before the first poll all arrive here, so this is the one place
/// where the unwritten tail of everything the task holds can be given up.
impl Drop for TtyTransport {
    fn drop(&mut self) {
        if let Some(current) = self
            .current_write
            .take()
        {
            self.progress
                .retire(
                    current
                        .chunk
                        .sequence,
                );
        }
        while let Ok(chunk) = self
            .output
            .try_recv()
        {
            self.progress
                .retire(chunk.sequence);
        }
    }
}

enum TtyWake {
    Cancelled,
    InputPermit(Result<channel::OwnedPermit<TtyDriverEvent>, mpsc::error::SendError<()>>),
    Output(Option<TtyOutputChunk>),
    Read(io::Result<tokio::io::Ready>),
    Write(io::Result<tokio::io::Ready>),
}

impl TtyTransport {
    pub(crate) fn new(
        source: ResourceEpoch,
        resource: PollableTaskResource,
        output: TtyOutputReceiver,
        events: TtyEventSender,
        cancel: watch::Receiver<bool>,
        progress: Rc<TransportProgress>,
        producer: ResourceFlowProducer,
    ) -> Self {
        Self {
            source,
            resource,
            output,
            events,
            cancel,
            progress,
            producer,
            current_write: None,
            pending_input: None,
        }
    }

    pub(crate) async fn run(mut self) -> IoTaskExit {
        let cause = loop {
            if *self
                .cancel
                .borrow()
            {
                break TtyTerminalCause::Cancelled;
            }
            if self
                .current_write
                .as_ref()
                .is_some_and(|current| {
                    self.progress
                        .write_cursor(
                            current
                                .chunk
                                .sequence,
                        )
                        .is_none_or(|cursor| {
                            cursor
                                == current
                                    .chunk
                                    .bytes
                                    .len()
                        })
                })
            {
                self.current_write = None;
            }

            let wants_read = self
                .pending_input
                .is_none();
            let wants_write = self
                .current_write
                .is_some();
            let events = self
                .events
                .clone();
            let wake = tokio::select! {
                biased;
                changed = self.cancel.changed() => {
                    let _ = changed;
                    TtyWake::Cancelled
                }
                permit = events.reserve_owned(), if self.pending_input.is_some() => {
                    TtyWake::InputPermit(permit)
                }
                chunk = self.output.recv(), if self.current_write.is_none() => {
                    TtyWake::Output(chunk)
                }
                ready = self.resource.registration().ready(Interest::READABLE), if wants_read => {
                    TtyWake::Read(ready.map(|guard| guard.ready()))
                }
                ready = self.resource.registration().ready(Interest::WRITABLE), if wants_write => {
                    TtyWake::Write(ready.map(|guard| guard.ready()))
                }
            };

            match wake {
                TtyWake::Cancelled => break TtyTerminalCause::Cancelled,
                TtyWake::InputPermit(Ok(permit)) => {
                    let bytes = self
                        .pending_input
                        .take()
                        .expect("TTY input permit without bytes");
                    permit.send(TtyDriverEvent::Input {
                        source: self.source,
                        bytes,
                    });
                }
                TtyWake::InputPermit(Err(_)) => {
                    break TtyTerminalCause::Failed(io::ErrorKind::BrokenPipe, None);
                }
                TtyWake::Output(Some(chunk)) => {
                    self.current_write = Some(CurrentWrite::hold(chunk));
                }
                TtyWake::Output(None) => break TtyTerminalCause::Cancelled,
                TtyWake::Read(ready) => match ready.and_then(|_| self.read_once()) {
                    Ok(Some(bytes)) => {
                        // The bytes stay counted whether they reach the event
                        // channel or stay parked in `pending_input`.
                        match self
                            .events
                            .try_send(TtyDriverEvent::Input {
                                source: self.source,
                                bytes: TransitBytes::hold(bytes),
                            }) {
                            Ok(()) => {}
                            Err(mpsc::error::TrySendError::Full(event)) => {
                                let TtyDriverEvent::Input {
                                    bytes,
                                    ..
                                } = event
                                else {
                                    unreachable!("TTY read generated a non-input event")
                                };
                                self.pending_input = Some(bytes);
                            }
                            Err(mpsc::error::TrySendError::Closed(_)) => {
                                break TtyTerminalCause::Failed(io::ErrorKind::BrokenPipe, None);
                            }
                        }
                    }
                    Ok(None) => break TtyTerminalCause::Eof,
                    Err(error)
                        if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => {}
                    Err(error) => break terminal_from_error(&error),
                },
                TtyWake::Write(ready) => match ready.and_then(|_| self.write_once()) {
                    Ok(0) => {}
                    Ok(bytes) => {
                        if self
                            .producer
                            .report_write(bytes)
                            .await
                            .is_err()
                        {
                            break TtyTerminalCause::Failed(io::ErrorKind::BrokenPipe, None);
                        }
                        if self
                            .events
                            .send(TtyDriverEvent::Ack {
                                source: self.source,
                                bytes,
                            })
                            .await
                            .is_err()
                        {
                            break TtyTerminalCause::Failed(io::ErrorKind::BrokenPipe, None);
                        }
                    }
                    Err(error)
                        if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => {}
                    Err(error) => break terminal_from_error(&error),
                },
            }
        };

        let _ = self
            .events
            .send(TtyDriverEvent::Terminal {
                source: self.source,
                cause,
            })
            .await;
        let terminal = match cause {
            TtyTerminalCause::Eof => TerminalCause::Eof,
            TtyTerminalCause::Cancelled => TerminalCause::Cancelled,
            TtyTerminalCause::Failed(kind, raw) => {
                TerminalCause::Failed(crate::runtime::flow::IoFailure::from_parts(kind, raw))
            }
        };
        IoTaskExit::new(
            self.source,
            self.producer
                .write_fence(terminal),
        )
    }

    fn read_once(&self) -> io::Result<Option<Vec<u8>>> {
        let mut bytes = vec![0; TTY_READ_QUANTUM];
        let readiness = self
            .resource
            .registration()
            .try_io(Interest::READABLE, |lease| read(lease, &mut bytes).map_err(io::Error::from))?;
        if readiness == 0 {
            return Ok(None);
        }
        bytes.truncate(readiness);
        Ok(Some(bytes))
    }

    fn write_once(&mut self) -> io::Result<usize> {
        let chunk = &self
            .current_write
            .as_ref()
            .expect("TTY writable branch without output")
            .chunk;
        let Some(cursor) = self
            .progress
            .write_cursor(chunk.sequence())
        else {
            self.current_write = None;
            return Ok(0);
        };
        if cursor
            == chunk
                .bytes()
                .len()
        {
            self.current_write = None;
            return Ok(0);
        }
        let written = self
            .resource
            .registration()
            .try_io(Interest::WRITABLE, |lease| {
                write(lease, &chunk.bytes()[cursor..]).map_err(io::Error::from)
            })?;
        if written == 0 {
            return Err(io::Error::new(io::ErrorKind::WriteZero, "TTY write made no progress"));
        }
        if !self
            .progress
            .record_physical(chunk.sequence(), written)
        {
            return Err(io::Error::other("TTY write exceeded authoritative chunk cursor"));
        }
        // Authoritative accounting happens immediately after the syscall. The
        // generic flow fact and business ACK are published by the caller.
        Ok(written)
    }
}

pub(crate) struct RestorePlan {
    saved_termios: Termios,
    csr_format: Option<Vec<u8>>,
    controls: Vec<Vec<u8>>,
}

impl RestorePlan {
    /// Owns the saved terminal modes and the ordered control sequences needed during restoration.
    pub(crate) fn new(saved_termios: Termios, csr_format: Option<Vec<u8>>, controls: Vec<Vec<u8>>) -> Self {
        Self {
            saved_termios,
            csr_format,
            controls,
        }
    }

    /// The optional scrolling-region format expanded against the terminal's current size.
    pub(crate) fn csr_format(&self) -> Option<&[u8]> {
        self.csr_format
            .as_deref()
    }

    /// The restore sequences in the fixed tmux order.
    pub(crate) fn controls(&self) -> &[Vec<u8>] {
        &self.controls
    }
}

pub(crate) struct TtyRestore {
    cleanup: Weak<CoreState>,
    variables: Variables,
    source: ResourceEpoch,
    resource: TtyRestoreResource,
    plan: RestorePlan,
    producer: ResourceFlowProducer,
}

impl TtyRestore {
    pub(crate) fn new(
        core: &CoreState,
        source: ResourceEpoch,
        resource: TtyRestoreResource,
        plan: RestorePlan,
        producer: ResourceFlowProducer,
    ) -> Self {
        Self {
            cleanup: core.cleanup_token(),
            // Restoration can outlive the role. After shutdown no other tty can read its writes.
            variables: Variables::new(
                core.tparm_variables()
                    .get(),
            ),
            source,
            resource,
            plan,
            producer,
        }
    }

    pub(crate) async fn run(self) -> IoTaskExit {
        self.restore(terminal_size, |fd, termios| apply_termios(fd, OptionalActions::Now, termios))
            .await;
        let fence = self
            .producer
            .write_fence(TerminalCause::Drained);
        IoTaskExit::new(self.source, fence)
    }

    async fn restore(
        &self,
        get_size: impl FnOnce(BorrowedFd<'_>) -> Option<Winsize>,
        set_termios: impl FnOnce(BorrowedFd<'_>, &Termios) -> io::Result<()>,
    ) {
        let fd = self
            .resource
            .as_fd();
        // These two early returns deliberately preserve the fixed tmux order.
        let Some(winsize) = get_size(fd) else {
            return;
        };
        if set_termios(
            fd,
            &self
                .plan
                .saved_termios,
        )
        .is_err()
        {
            return;
        }

        let expanded = self
            .plan
            .csr_format()
            .and_then(|format| {
                let core = self
                    .cleanup
                    .upgrade();
                let variables = core
                    .as_ref()
                    .map_or(&self.variables, |core| core.tparm_variables());
                expand(variables, format, &[Param::Number(0), Param::Number(i32::from(winsize.ws_row) - 1)])
            });
        if let Some(expanded) = expanded {
            write_restore(fd, &expanded).await;
        }
        for control in self
            .plan
            .controls()
        {
            write_restore(fd, control).await;
        }
        let _ = set_nonblocking(fd, false);
    }
}

/// Applies terminal settings without converting an inherited input baud rate into an explicit one.
pub(crate) fn apply_termios(fd: BorrowedFd<'_>, action: OptionalActions, settings: &Termios) -> io::Result<()> {
    // Linux CIBAUD == 0 means "use the output speed". rustix otherwise encodes tcgetattr's resolved speed.
    const INPUT_BAUD_MASK: u32 = 0x100f_0000;
    if settings
        .control_modes
        .bits()
        & INPUT_BAUD_MASK
        != 0
    {
        return tcsetattr(fd, action, settings).map_err(io::Error::from);
    }
    let mut inherited_speed = settings.clone();
    inherited_speed.set_input_speed(0)?;
    tcsetattr(fd, action, &inherited_speed).map_err(io::Error::from)
}

pub(crate) fn set_nonblocking(fd: BorrowedFd<'_>, enabled: bool) -> io::Result<()> {
    let mut flags = fcntl_getfl(fd)?;
    flags.set(OFlags::NONBLOCK, enabled);
    fcntl_setfl(fd, flags)?;
    Ok(())
}

async fn write_restore(fd: BorrowedFd<'_>, mut bytes: &[u8]) {
    for _ in 0..TTY_RAW_ATTEMPTS {
        if bytes.is_empty() {
            break;
        }
        match write(fd, bytes).map_err(io::Error::from) {
            Ok(0) => break,
            Ok(written) => bytes = &bytes[written..],
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => sleep(TTY_RAW_RETRY_DELAY).await,
            Err(_) => break,
        }
    }
}

fn terminal_from_error(error: &io::Error) -> TtyTerminalCause {
    TtyTerminalCause::Failed(error.kind(), error.raw_os_error())
}

#[cfg(test)]
mod tests {
    use std::os::fd::{AsFd, OwnedFd};

    use crate::platform::pty::open_pty;
    use rustix::io::Errno;
    use rustix::termios::{LocalModes, SpecialCodeIndex, tcgetattr};

    use tokio::task::LocalSet;
    use tokio::time::timeout;

    use super::*;
    use crate::runtime::build_current_thread;
    use crate::runtime::flow::{ResourceFlowProducer, TryDataEntry, data_entry};
    use crate::runtime::io::{IoResources, ModelLink, QuiesceIntent, UnregisteredResource};
    #[cfg(soma_internal_resource_probe)]
    use crate::runtime::witness::live_counts;

    mod output_chunks {
        use super::*;

        /// Given a registered chunk with spare capacity, when queued, then storage and byte ownership stay intact.
        #[test]
        fn a_chunk_keeps_its_sequence_bytes_and_original_allocation() {
            // Given
            let progress = TransportProgress::default();
            let mut bytes = Vec::with_capacity(64);
            bytes.extend_from_slice(b"\xff\0\x1b[m");
            let allocation = bytes.as_ptr();
            let capacity = bytes.capacity();
            let sequence = progress
                .submit(bytes.len())
                .expect("register output");
            // When
            let chunk = TtyOutputChunk::new(sequence, bytes);
            // Then
            assert_eq!(chunk.sequence, sequence);
            assert_eq!(chunk.bytes, b"\xff\0\x1b[m");
            assert_eq!(
                chunk
                    .bytes
                    .as_ptr(),
                allocation,
                "chunk takes ownership without copying"
            );
            assert_eq!(
                chunk
                    .bytes
                    .capacity(),
                capacity,
                "chunk retains its storage"
            );
            #[cfg(soma_internal_resource_probe)]
            assert_eq!(chunk.queued_payload(), (0, capacity), "the owner already counts logical bytes");
        }
    }

    mod dimensions {
        use super::*;

        /// Given a PTY with all four kernel dimensions, when queried, then each value is preserved.
        #[test]
        fn reads_cells_and_pixels_without_changing_termios() {
            // Given
            let expected = Winsize {
                ws_row: 37,
                ws_col: 113,
                ws_xpixel: 1017,
                ws_ypixel: 666,
            };
            let pty = open_pty(None, Some(expected)).expect("sized PTY");
            let modes = tcgetattr(
                pty.slave
                    .as_fd(),
            )
            .expect("initial termios");
            // When
            let size = terminal_size(
                pty.slave
                    .as_fd(),
            )
            .expect("read terminal size");
            // Then
            assert_eq!((size.ws_row, size.ws_col, size.ws_xpixel, size.ws_ypixel), (37, 113, 1017, 666));
            assert_eq!(
                format!(
                    "{:?}",
                    tcgetattr(
                        pty.slave
                            .as_fd()
                    )
                    .expect("unchanged termios")
                ),
                format!("{modes:?}")
            );
        }

        /// Given zero-sized cells and pixels, when queried, then zero values are not replaced by defaults.
        #[test]
        fn zero_dimensions_are_returned_unchanged() {
            // Given
            let pty = open_pty(None, None).expect("zero-sized PTY");
            // When
            let size = terminal_size(
                pty.master
                    .as_fd(),
            )
            .expect("read terminal size");
            // Then
            assert_eq!((size.ws_row, size.ws_col, size.ws_xpixel, size.ws_ypixel), (0, 0, 0, 0));
        }

        /// Given a non-terminal descriptor, when queried, then the failure is represented as None.
        #[test]
        fn non_terminal_returns_none() {
            // Given
            let file = std::fs::File::open("/dev/null").expect("non-terminal descriptor");
            // When / Then
            assert!(terminal_size(file.as_fd()).is_none());
        }
    }

    fn restore_fixture(core: &CoreState) -> (TtyRestore, OwnedFd) {
        let pty = open_pty(None, None).expect("failed to open restore PTY");
        set_nonblocking(
            pty.master
                .as_fd(),
            true,
        )
        .expect("failed to make PTY master nonblocking");
        set_nonblocking(
            pty.slave
                .as_fd(),
            true,
        )
        .expect("failed to make PTY slave nonblocking");
        let saved_termios = tcgetattr(
            pty.slave
                .as_fd(),
        )
        .expect("failed to read PTY termios");

        let mut resources = IoResources::default();
        let resource = resources
            .try_register(UnregisteredResource::fd(pty.slave), ModelLink::Role)
            .expect("failed to register restore PTY");
        let source = resources
            .source(resource)
            .expect("restore PTY has no epoch");
        resources
            .begin_quiesce(resource, QuiesceIntent::Suspend)
            .expect("failed to quiesce restore PTY");
        let lease = resources
            .try_lease_tty_restore(resource)
            .expect("failed to lease restore PTY");
        let (data, _receiver) = data_entry();
        let restore = TtyRestore::new(
            core,
            source,
            lease,
            RestorePlan::new(saved_termios, None, vec![b"restore-control".to_vec()]),
            ResourceFlowProducer::new(source, data),
        );
        (restore, pty.master)
    }

    fn assert_early_return_left_output_and_blocking_untouched(restore: &TtyRestore, master: &OwnedFd) {
        let flags = fcntl_getfl(
            restore
                .resource
                .as_fd(),
        )
        .expect("failed to inspect restored descriptor flags");
        assert!(flags.contains(OFlags::NONBLOCK), "early return reached blocking restore");
        let mut bytes = [0; 32];
        assert_eq!(read(master.as_fd(), &mut bytes), Err(Errno::AGAIN), "early return wrote restore controls",);
    }

    mod restore_variables {
        use super::*;
        use crate::app::core::test_support::test_core;
        use crate::terminal::tty::TtyCode;
        use crate::terminal::tty_term::TermCaps;

        /// A restore plan whose CSR reads and writes uppercase variables through real capability expansion.
        fn variable_restore(core: &CoreState) -> (TtyRestore, OwnedFd) {
            let (mut restore, master) = restore_fixture(core);
            restore.plan = RestorePlan::new(
                restore
                    .plan
                    .saved_termios
                    .clone(),
                Some(b"%gA%d,%p1%d,%p2%d%{123}%PA".to_vec()),
                Vec::new(),
            );
            (restore, master)
        }

        /// Collects the short CSR write from a nonblocking PTY without assuming a single read.
        async fn assert_restored_bytes(restore: &TtyRestore, master: &OwnedFd, expected: &[u8]) {
            restore
                .restore(terminal_size, |fd, termios| apply_termios(fd, OptionalActions::Now, termios))
                .await;
            let output = timeout(std::time::Duration::from_secs(2), async {
                let mut output = Vec::new();
                while output.len() < expected.len() {
                    let mut bytes = [0; 64];
                    match read(master.as_fd(), &mut bytes) {
                        Ok(length) => output.extend_from_slice(&bytes[..length]),
                        Err(Errno::AGAIN) => tokio::task::yield_now().await,
                        Err(error) => panic!("restore output: {error}"),
                    }
                }
                output
            })
            .await
            .expect("restore output deadline");
            assert_eq!(output, expected, "restore variable expansion changed");
        }

        /// Given a pending restore, when another tty updates a variable, then CSR sees it and shares its writes.
        #[tokio::test(flavor = "current_thread")]
        async fn restore_shares_live_role_variables() {
            // Given
            let core = test_core();
            let (restore, master) = variable_restore(&core);
            let mut term = TermCaps::new(None, b"live", None);
            term.apply(b"setaf=%p1%PA:setab=%p1%Pa%gA%d", true);
            // When
            assert!(
                term.string_i(core.tparm_variables(), TtyCode::TTYC_SETAF, 91)
                    .is_empty()
            );
            assert_restored_bytes(&restore, &master, b"91,0,-1").await;
            // Then
            assert_eq!(
                term.string_i(core.tparm_variables(), TtyCode::TTYC_SETAB, 0),
                b"123",
                "CSR did not commit its uppercase write"
            );
        }

        /// Given a restore created before shutdown, when the role disappears, then CSR retains its saved variables.
        #[tokio::test(flavor = "current_thread")]
        async fn restore_keeps_variables_after_role_shutdown() {
            // Given
            let core = test_core();
            let mut term = TermCaps::new(None, b"shutdown", None);
            term.apply(b"setaf=%p1%PA", true);
            assert!(
                term.string_i(core.tparm_variables(), TtyCode::TTYC_SETAF, 41)
                    .is_empty()
            );
            let (restore, master) = variable_restore(&core);
            // When
            drop(core);
            // Then
            assert_restored_bytes(&restore, &master, b"41,0,-1").await;
        }
    }

    /// A TTY read leaves the task the moment the event channel takes it, and
    /// reaches a client only when the dispatcher feeds it into the key buffer.
    /// In between it belongs to no table, so the carrier has to keep the count
    /// with it across the channel and give it up only when the consumer is done.
    #[cfg(soma_internal_resource_probe)]
    #[test]
    fn tty_input_stays_counted_from_the_reading_task_to_its_consumer() {
        let runtime = build_current_thread().expect("failed to build the TTY test runtime");
        let local = LocalSet::new();
        runtime.block_on(local.run_until(async {
            let pty = open_pty(None, None).expect("failed to open the TTY input PTY");
            set_nonblocking(
                pty.master
                    .as_fd(),
                true,
            )
            .expect("failed to make the PTY master nonblocking");
            let slave = pty.slave;

            let mut resources = IoResources::default();
            let resource = resources
                .try_register(UnregisteredResource::fd(pty.master), ModelLink::Role)
                .expect("failed to register the PTY master");
            let source = resources
                .source(resource)
                .expect("PTY master has no epoch");
            let lease = resources
                .try_lease_pollable(resource)
                .expect("failed to lease the PTY master");
            let (events_sender, mut events) = tty_event_channel();
            let (_output, output_receiver) = tty_output_channel();
            let (cancel, cancel_receiver) = watch::channel(false);
            let (data, _data_receiver) = data_entry();

            let baseline = live_counts();
            let task = tokio::task::spawn_local(
                TtyTransport::new(
                    source,
                    lease,
                    output_receiver,
                    events_sender,
                    cancel_receiver,
                    Rc::new(TransportProgress::default()),
                    ResourceFlowProducer::new(source, data),
                )
                .run(),
            );

            let typed = b"tty-input";
            write(slave.as_fd(), typed).expect("failed to type into the PTY");
            let event = timeout(Duration::from_secs(5), events.recv())
                .await
                .expect("the TTY task published no input")
                .expect("the TTY event route closed");
            let TtyDriverEvent::Input {
                bytes,
                ..
            } = event
            else {
                panic!("the TTY task published something other than input");
            };
            assert_eq!(&bytes[..], typed);
            assert_eq!(
                live_counts().payload_bytes - baseline.payload_bytes,
                typed.len(),
                "input that crossed the channel must still be counted"
            );
            assert_eq!(
                live_counts().payload_storage - baseline.payload_storage,
                TTY_READ_QUANTUM,
                "a short read keeps the buffer it was read into"
            );

            drop(bytes);
            assert_eq!(live_counts().payload_bytes, baseline.payload_bytes);
            assert_eq!(live_counts().payload_storage, baseline.payload_storage);

            cancel.send_replace(true);
            timeout(Duration::from_secs(5), task)
                .await
                .expect("the TTY task did not join")
                .expect("the TTY task panicked");
            assert_eq!(live_counts().imbalances, baseline.imbalances);
        }));
    }

    /// Give the transport a chunk the way the owner does: register it with the
    /// shared progress first, so the bytes are reported from the moment they
    /// leave the owner's hands.
    fn submit_chunk(output: &TtyOutputSender, progress: &TransportProgress, bytes: Vec<u8>) {
        let sequence = progress
            .submit(bytes.len())
            .expect("the TTY progress refused a chunk");
        output
            .try_reserve()
            .expect("the TTY output channel refused a chunk")
            .send(TtyOutputChunk::new(sequence, bytes));
    }

    /// Open a PTY whose slave neither echoes nor buffers lines, so a large
    /// write to the master fills the receive queue and can only go out in part.
    fn stalled_output_pty() -> (OwnedFd, OwnedFd) {
        let pty = open_pty(None, None).expect("failed to open the TTY output PTY");
        set_nonblocking(
            pty.master
                .as_fd(),
            true,
        )
        .expect("failed to make the PTY master nonblocking");
        set_nonblocking(
            pty.slave
                .as_fd(),
            true,
        )
        .expect("failed to make the PTY slave nonblocking");
        let mut termios = tcgetattr(
            pty.slave
                .as_fd(),
        )
        .expect("failed to read PTY termios");
        termios
            .local_modes
            .remove(LocalModes::ICANON | LocalModes::ECHO);
        tcsetattr(
            pty.slave
                .as_fd(),
            OptionalActions::Now,
            &termios,
        )
        .expect("failed to put the PTY slave in raw mode");
        (pty.master, pty.slave)
    }

    /// Output the owner handed over stops being the owner's to see: the shared
    /// progress is the only thing still reporting it. A task that ends holding
    /// a half-written chunk with more queued behind it must therefore give up
    /// what it never wrote, or those bytes stay outstanding for the life of the
    /// resource and the owner keeps reporting payload nobody holds.
    #[test]
    fn a_cancelled_tty_task_retires_the_output_it_never_wrote() {
        let runtime = build_current_thread().expect("failed to build the TTY test runtime");
        let local = LocalSet::new();
        runtime.block_on(local.run_until(async {
            let (master, slave) = stalled_output_pty();

            let mut resources = IoResources::default();
            let resource = resources
                .try_register(UnregisteredResource::fd(master), ModelLink::Role)
                .expect("failed to register the PTY master");
            let source = resources
                .source(resource)
                .expect("PTY master has no epoch");
            let lease = resources
                .try_lease_pollable(resource)
                .expect("failed to lease the PTY master");
            let (events_sender, mut events) = tty_event_channel();
            let (output, output_receiver) = tty_output_channel();
            let (cancel, cancel_receiver) = watch::channel(false);
            let (data, mut data_receiver) = data_entry();
            let progress = Rc::new(TransportProgress::default());

            #[cfg(soma_internal_resource_probe)]
            let baseline = live_counts();
            let task = tokio::task::spawn_local(
                TtyTransport::new(
                    source,
                    lease,
                    output_receiver,
                    events_sender,
                    cancel_receiver,
                    Rc::clone(&progress),
                    ResourceFlowProducer::new(source, data),
                )
                .run(),
            );

            // Far more than the slave's receive queue can hold, so the task is
            // guaranteed to still be part-way through this chunk.
            submit_chunk(&output, &progress, vec![b'o'; 1 << 20]);
            loop {
                let event = timeout(Duration::from_secs(5), events.recv())
                    .await
                    .expect("the TTY task acknowledged no write")
                    .expect("the TTY event route closed");
                if let TtyDriverEvent::Ack {
                    bytes,
                    ..
                } = event
                {
                    assert!(bytes > 0, "an ACK must cover real bytes");
                    break;
                }
            }
            submit_chunk(&output, &progress, vec![b'q'; 4096]);
            submit_chunk(&output, &progress, vec![b'q'; 4096]);

            cancel.send_replace(true);
            drop(output);
            timeout(Duration::from_secs(5), task)
                .await
                .expect("the TTY task did not join")
                .expect("the TTY task panicked");

            let mut physical = 0;
            while let TryDataEntry::Ready(fact) = data_receiver.try_recv_entry() {
                assert_eq!(fact.source(), source, "write progress came from another resource");
                physical = fact
                    .physical_offset
                    .get();
            }
            assert!(physical > 0, "the test never reached a partial write");
            assert!(physical < 1 << 20, "the chunk was not partially written before cancellation");
            assert_eq!(
                progress.outstanding(),
                0,
                "a cancelled TTY task left output outstanding with no buffer behind it"
            );
            #[cfg(soma_internal_resource_probe)]
            assert_eq!(
                live_counts().payload_storage,
                baseline.payload_storage,
                "the retired chunks must release their buffers"
            );
            #[cfg(soma_internal_resource_probe)]
            assert_eq!(live_counts().imbalances, baseline.imbalances);

            // Everything the descriptor really took is still there, and still
            // exactly the prefix that was written.
            let mut drained = 0u64;
            let mut buffer = vec![0; 4096];
            while drained < physical {
                match read(slave.as_fd(), &mut buffer) {
                    Ok(0) | Err(Errno::AGAIN) => break,
                    Ok(taken) => {
                        assert!(
                            buffer[..taken]
                                .iter()
                                .all(|byte| *byte == b'o')
                        );
                        drained += taken as u64;
                    }
                    Err(error) => panic!("failed to drain the PTY slave: {error}"),
                }
            }
            assert_eq!(drained, physical, "retiring must not drop written bytes");
        }));
    }

    /// The same debt exists before the first poll: a task aborted or dropped on
    /// the spawn path never sees its queued chunks, but the owner has already
    /// handed them over and is already reporting them.
    #[test]
    fn a_tty_task_dropped_before_its_first_poll_retires_its_queued_output() {
        let runtime = build_current_thread().expect("failed to build the TTY test runtime");
        let local = LocalSet::new();
        runtime.block_on(local.run_until(async {
            let (master, _slave) = stalled_output_pty();

            let mut resources = IoResources::default();
            let resource = resources
                .try_register(UnregisteredResource::fd(master), ModelLink::Role)
                .expect("failed to register the PTY master");
            let source = resources
                .source(resource)
                .expect("PTY master has no epoch");
            let lease = resources
                .try_lease_pollable(resource)
                .expect("failed to lease the PTY master");
            let (events_sender, _events) = tty_event_channel();
            let (output, output_receiver) = tty_output_channel();
            let (_cancel, cancel_receiver) = watch::channel(false);
            let (data, _data_receiver) = data_entry();
            let progress = Rc::new(TransportProgress::default());

            let transport = TtyTransport::new(
                source,
                lease,
                output_receiver,
                events_sender,
                cancel_receiver,
                Rc::clone(&progress),
                ResourceFlowProducer::new(source, data),
            );
            submit_chunk(&output, &progress, vec![b'q'; 4096]);
            submit_chunk(&output, &progress, vec![b'q'; 2048]);
            assert_eq!(progress.outstanding(), 4096 + 2048);

            drop(transport);
            assert_eq!(
                progress.outstanding(),
                0,
                "a TTY task dropped before its first poll left its queued output outstanding"
            );

            // A resumed epoch shares this progress, so its own output must be
            // unaffected by the retirement above.
            let (resumed, _resumed_receiver) = tty_output_channel();
            submit_chunk(&resumed, &progress, vec![b'r'; 512]);
            assert_eq!(progress.outstanding(), 512);
        }));
    }

    /// Given a restore plan, when applied to a PTY, then CSR precedes byte-exact controls and blocking is restored.
    #[tokio::test(flavor = "current_thread")]
    async fn successful_restore_keeps_control_order_bytes_and_saved_termios() {
        // Given
        let core = crate::app::core::test_support::test_core();
        let (mut restore, master) = restore_fixture(&core);
        let saved_termios = restore
            .plan
            .saved_termios
            .clone();
        restore
            .plan
            .csr_format = Some(b"csr(%p1%d,%p2%d)".to_vec());
        restore
            .plan
            .controls = vec![b"first\0".to_vec(), b"second\xff".to_vec()];
        // When
        restore
            .restore(terminal_size, |fd, termios| apply_termios(fd, OptionalActions::Now, termios))
            .await;
        // Then
        // Each control is its own write to the slave, and the PTY may hand them to the
        // nonblocking master in pieces; collect until the expected bytes or a deadline.
        let expected = b"csr(0,-1)first\0second\xff";
        let mut output = Vec::new();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while output.len() < expected.len() && std::time::Instant::now() < deadline {
            let mut bytes = [0; 64];
            match read(master.as_fd(), &mut bytes) {
                Ok(length) => output.extend_from_slice(&bytes[..length]),
                Err(Errno::AGAIN) => std::thread::sleep(std::time::Duration::from_millis(1)),
                Err(error) => panic!("restore output: {error}"),
            }
        }
        assert_eq!(output, expected);
        assert_eq!(
            format!(
                "{:?}",
                tcgetattr(
                    restore
                        .resource
                        .as_fd()
                )
                .expect("restored termios")
            ),
            format!("{saved_termios:?}")
        );
        let flags = fcntl_getfl(
            restore
                .resource
                .as_fd(),
        )
        .expect("restored flags");
        assert!(!flags.contains(OFlags::NONBLOCK));
    }

    /// Given saved settings and a changed live terminal, when restored, then modes and control codes revert exactly.
    #[tokio::test(flavor = "current_thread")]
    async fn saved_settings_replace_changed_modes_and_control_codes() {
        // Given
        let core = crate::app::core::test_support::test_core();
        let (restore, _master) = restore_fixture(&core);
        let saved = restore
            .plan
            .saved_termios
            .clone();
        let mut changed = saved.clone();
        changed
            .local_modes
            .toggle(LocalModes::ECHO);
        changed.special_codes[SpecialCodeIndex::VERASE] = 0x08;
        tcsetattr(
            restore
                .resource
                .as_fd(),
            OptionalActions::Now,
            &changed,
        )
        .unwrap();
        let altered = tcgetattr(
            restore
                .resource
                .as_fd(),
        )
        .unwrap();
        assert_ne!(format!("{altered:?}"), format!("{saved:?}"), "fixture did not change terminal settings");
        // When
        restore
            .restore(terminal_size, |fd, settings| apply_termios(fd, OptionalActions::Now, settings))
            .await;
        // Then
        let restored = tcgetattr(
            restore
                .resource
                .as_fd(),
        )
        .unwrap();
        assert_eq!(format!("{restored:?}"), format!("{saved:?}"), "saved termios was not restored");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn winsize_failure_returns_before_termios_controls_and_blocking() {
        let core = crate::app::core::test_support::test_core();
        let (restore, master) = restore_fixture(&core);
        restore
            .restore(|_| None, |_, _| panic!("winsize failure must skip tcsetattr"))
            .await;
        assert_early_return_left_output_and_blocking_untouched(&restore, &master);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn tcsetattr_failure_returns_before_controls_and_blocking() {
        let core = crate::app::core::test_support::test_core();
        let (restore, master) = restore_fixture(&core);
        restore
            .restore(terminal_size, |_, _| Err(io::ErrorKind::InvalidInput.into()))
            .await;
        assert_early_return_left_output_and_blocking_untouched(&restore, &master);
    }
}
