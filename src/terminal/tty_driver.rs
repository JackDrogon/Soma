#![allow(unsafe_code)]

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
use std::os::fd::{AsRawFd, BorrowedFd};
use std::rc::Rc;

use nix::errno::Errno;
use nix::fcntl::{FcntlArg, OFlag, fcntl};
use nix::pty::Winsize;
use nix::sys::termios::{SetArg, Termios, tcsetattr};
use nix::unistd::{read, write};
use tokio::io::Interest;
use tokio::sync::{mpsc, watch};
use tokio::time::{Duration, sleep};

use crate::platform::libc_bindings::TIOCGWINSZ;
use crate::runtime::channel::{self, Queued};
use crate::runtime::flow::{
    IoTaskExit, ResourceEpoch, ResourceFlowProducer, TaskResiduals, TerminalCause, TransitBytes,
    TransportProgress, TtyChunkSequence,
};
use crate::runtime::io::{PollableTaskResource, TtyRestoreResource};
use crate::runtime::witness::Payload;
use crate::terminal::terminfo::tparm::{Param, expand};

const TTY_EVENT_CAPACITY: usize = 64;
pub(crate) const TTY_OUTPUT_CAPACITY: usize = 32;
const TTY_READ_QUANTUM: usize = 16 * 1024;
const TTY_RAW_ATTEMPTS: usize = 5;
const TTY_RAW_RETRY_DELAY: Duration = Duration::from_micros(100);

nix::ioctl_read_bad!(tty_get_winsize, TIOCGWINSZ, Winsize);

/// Reads the live terminal's kernel dimensions without changing its modes.
pub(crate) fn terminal_size(fd: BorrowedFd<'_>) -> Option<Winsize> {
    let mut size = Winsize {
        ws_row: 0,
        ws_col: 0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: the borrowed descriptor is live and TIOCGWINSZ writes exactly one initialized Winsize.
    unsafe { tty_get_winsize(fd.as_raw_fd(), &mut size) }
        .ok()
        .map(|_| size)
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
    pub(crate) sequence: TtyChunkSequence,
    pub(crate) bytes: Vec<u8>,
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
                ready = self.resource.registration.ready(Interest::READABLE), if wants_read => {
                    TtyWake::Read(ready.map(|guard| guard.ready()))
                }
                ready = self.resource.registration.ready(Interest::WRITABLE), if wants_write => {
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
                .read_fence(terminal),
            self.producer
                .write_fence(terminal),
            TaskResiduals::default(),
        )
    }

    fn read_once(&self) -> io::Result<Option<Vec<u8>>> {
        let mut bytes = vec![0; TTY_READ_QUANTUM];
        let readiness = self
            .resource
            .registration
            .try_io(Interest::READABLE, |lease| read(lease, &mut bytes).map_err(errno_to_io))?;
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
            .write_cursor(chunk.sequence)
        else {
            self.current_write = None;
            return Ok(0);
        };
        if cursor
            == chunk
                .bytes
                .len()
        {
            self.current_write = None;
            return Ok(0);
        }
        let written = self
            .resource
            .registration
            .try_io(Interest::WRITABLE, |lease| write(lease, &chunk.bytes[cursor..]).map_err(errno_to_io))?;
        if written == 0 {
            return Err(io::Error::new(io::ErrorKind::WriteZero, "TTY write made no progress"));
        }
        if !self
            .progress
            .record_physical(chunk.sequence, written)
        {
            return Err(io::Error::other("TTY write exceeded authoritative chunk cursor"));
        }
        // Authoritative accounting happens immediately after the syscall. The
        // generic flow fact and business ACK are published by the caller.
        Ok(written)
    }
}

pub(crate) struct RestorePlan {
    pub(crate) saved_termios: Termios,
    pub(crate) csr_format: Option<Vec<u8>>,
    pub(crate) controls: Vec<Vec<u8>>,
}

pub(crate) struct TtyRestore {
    source: ResourceEpoch,
    resource: TtyRestoreResource,
    plan: RestorePlan,
    producer: ResourceFlowProducer,
    #[cfg(test)]
    fault: RestoreFault,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RestoreFault {
    None,
    Winsize,
    Tcsetattr,
}

impl TtyRestore {
    pub(crate) fn new(
        source: ResourceEpoch,
        resource: TtyRestoreResource,
        plan: RestorePlan,
        producer: ResourceFlowProducer,
    ) -> Self {
        Self {
            source,
            resource,
            plan,
            producer,
            #[cfg(test)]
            fault: RestoreFault::None,
        }
    }

    #[cfg(test)]
    fn with_fault(mut self, fault: RestoreFault) -> Self {
        self.fault = fault;
        self
    }

    #[cfg(test)]
    fn injects(&self, fault: RestoreFault) -> bool {
        self.fault == fault
    }

    #[cfg(not(test))]
    fn injects(&self, _fault: RestoreFault) -> bool {
        false
    }

    pub(crate) async fn run(self) -> IoTaskExit {
        self.restore()
            .await;
        IoTaskExit::new(
            self.source,
            self.producer
                .read_fence(TerminalCause::Drained),
            self.producer
                .write_fence(TerminalCause::Drained),
            TaskResiduals::default(),
        )
    }

    async fn restore(&self) {
        // These two early returns deliberately preserve the fixed tmux order.
        if cfg!(test) && self.injects(RestoreFault::Winsize) {
            return;
        }
        let Some(winsize) = terminal_size(
            self.resource
                .as_fd(),
        ) else {
            return;
        };
        if cfg!(test) && self.injects(RestoreFault::Tcsetattr)
            || tcsetattr(
                self.resource
                    .as_fd(),
                SetArg::TCSANOW,
                &self
                    .plan
                    .saved_termios,
            )
            .is_err()
        {
            return;
        }

        if let Some(format) = &self
            .plan
            .csr_format
            && let Some(expanded) =
                expand(format, &[Param::Number(0), Param::Number(i32::from(winsize.ws_row) - 1)])
        {
            write_restore(
                self.resource
                    .as_fd(),
                &expanded,
            )
            .await;
        }
        for control in &self
            .plan
            .controls
        {
            write_restore(
                self.resource
                    .as_fd(),
                control,
            )
            .await;
        }
        let _ = set_nonblocking(
            self.resource
                .as_fd(),
            false,
        );
    }
}

pub(crate) fn set_nonblocking(fd: BorrowedFd<'_>, enabled: bool) -> io::Result<()> {
    let current = fcntl(fd, FcntlArg::F_GETFL).map_err(errno_to_io)?;
    let mut flags = OFlag::from_bits_truncate(current);
    flags.set(OFlag::O_NONBLOCK, enabled);
    fcntl(fd, FcntlArg::F_SETFL(flags)).map_err(errno_to_io)?;
    Ok(())
}

async fn write_restore(fd: BorrowedFd<'_>, mut bytes: &[u8]) {
    for _ in 0..TTY_RAW_ATTEMPTS {
        if bytes.is_empty() {
            break;
        }
        match write(fd, bytes) {
            Ok(0) => break,
            Ok(written) => bytes = &bytes[written..],
            Err(Errno::EAGAIN) => sleep(TTY_RAW_RETRY_DELAY).await,
            Err(_) => break,
        }
    }
}

fn errno_to_io(error: Errno) -> io::Error {
    io::Error::from_raw_os_error(error as i32)
}

fn terminal_from_error(error: &io::Error) -> TtyTerminalCause {
    TtyTerminalCause::Failed(error.kind(), error.raw_os_error())
}

#[cfg(test)]
mod tests {
    use std::os::fd::{AsFd, OwnedFd};

    use nix::fcntl::{FcntlArg, OFlag, fcntl};
    use nix::pty::openpty;
    use nix::sys::termios::{LocalFlags, tcgetattr};
    use nix::unistd::read;

    use tokio::task::LocalSet;
    use tokio::time::timeout;

    use super::*;
    use crate::runtime::build_current_thread;
    use crate::runtime::flow::{ResourceFlowProducer, data_entry};
    use crate::runtime::io::{IoResources, ModelLink, QuiesceIntent, UnregisteredResource};
    use crate::runtime::witness::live_counts;

    fn restore_fixture(fault: RestoreFault) -> (TtyRestore, OwnedFd) {
        let pty = openpty(None, None).expect("failed to open restore PTY");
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
            source,
            lease,
            RestorePlan {
                saved_termios,
                csr_format: None,
                controls: vec![b"restore-control".to_vec()],
            },
            ResourceFlowProducer::new(source, data),
        )
        .with_fault(fault);
        (restore, pty.master)
    }

    fn assert_early_return_left_output_and_blocking_untouched(restore: &TtyRestore, master: &OwnedFd) {
        let flags = OFlag::from_bits_truncate(
            fcntl(
                restore
                    .resource
                    .as_fd(),
                FcntlArg::F_GETFL,
            )
            .expect("failed to inspect restored descriptor flags"),
        );
        assert!(flags.contains(OFlag::O_NONBLOCK), "early return reached blocking restore");
        let mut bytes = [0; 32];
        assert_eq!(read(master.as_fd(), &mut bytes), Err(Errno::EAGAIN), "early return wrote restore controls",);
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
            let pty = openpty(None, None).expect("failed to open the TTY input PTY");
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
            .send(TtyOutputChunk {
                sequence,
                bytes,
            });
    }

    /// Open a PTY whose slave neither echoes nor buffers lines, so a large
    /// write to the master fills the receive queue and can only go out in part.
    fn stalled_output_pty() -> (OwnedFd, OwnedFd) {
        let pty = openpty(None, None).expect("failed to open the TTY output PTY");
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
            .local_flags
            .remove(LocalFlags::ICANON | LocalFlags::ECHO);
        tcsetattr(
            pty.slave
                .as_fd(),
            SetArg::TCSANOW,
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
            let (data, _data_receiver) = data_entry();
            let progress = Rc::new(TransportProgress::default());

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

            let (submitted, physical, discarded) =
                crate::runtime::flow::test_support::transport_totals(&progress);
            assert!(physical > 0, "the test never reached a partial write");
            assert_eq!(
                progress.outstanding(),
                0,
                "a cancelled TTY task left output outstanding with no buffer behind it"
            );
            assert_eq!(submitted, physical + discarded);
            assert_eq!(
                live_counts().payload_storage,
                baseline.payload_storage,
                "the retired chunks must release their buffers"
            );
            assert_eq!(live_counts().imbalances, baseline.imbalances);

            // Everything the descriptor really took is still there, and still
            // exactly the prefix that was written.
            let mut drained = 0u64;
            let mut buffer = vec![0; 4096];
            while drained < physical {
                match read(slave.as_fd(), &mut buffer) {
                    Ok(0) | Err(Errno::EAGAIN) => break,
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

    #[tokio::test(flavor = "current_thread")]
    async fn winsize_failure_returns_before_termios_controls_and_blocking() {
        let (restore, master) = restore_fixture(RestoreFault::Winsize);
        restore
            .restore()
            .await;
        assert_early_return_left_output_and_blocking_untouched(&restore, &master);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn tcsetattr_failure_returns_before_controls_and_blocking() {
        let (restore, master) = restore_fixture(RestoreFault::Tcsetattr);
        restore
            .restore()
            .await;
        assert_early_return_left_output_and_blocking_untouched(&restore, &master);
    }
}
