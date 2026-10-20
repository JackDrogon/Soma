use super::tty_native::TtyNativeLifecycle;
use crate::kernel::identity::ResourceId;
use crate::runtime::channel;
use crate::runtime::deadline_state::DeadlineState;
use crate::runtime::flow::{
    IoTaskExit, ResourceEpoch, ResourceFlowProducer, TerminalCause, TransitBytes, TransportProgress,
};
use crate::runtime::witness::Payload;
use crate::runtime::{PollableTaskResource, QuiesceIntent, QuiesceOutcome};
use crate::tty::Tty;
use crate::tty::driver::{
    RestorePlan, TtyDriverEvent, TtyEventSender, TtyOutputChunk, TtyOutputReceiver, TtyOutputSender,
    TtyTerminalCause,
};
use rustix::io::{read, write};
use std::io;
use std::rc::Rc;
use tokio::io::Interest;
use tokio::sync::{mpsc, watch};

const TTY_READ_QUANTUM: usize = 16 * 1024;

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
    /// Takes a submitted chunk and witnesses only its storage; shared progress already counts its payload.
    fn hold(chunk: TtyOutputChunk) -> Self {
        Self {
            witness: Payload::hold_storage(chunk.bytes_capacity()),
            chunk,
        }
    }
}

/// One epoch's asynchronous nonblocking terminal transport with an owned resource lease and channels.
/// Shares authoritative write progress with the client, parks at most one input batch under backpressure,
/// and retires all task-owned unwritten chunks on drop, including cancellation before the first poll.
pub struct TtyTransport {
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
    /// Retires unwritten current and queued output from shared accounting without claiming it was written.
    fn drop(&mut self) {
        if let Some(current) = self
            .current_write
            .take()
        {
            self.progress
                .retire(
                    current
                        .chunk
                        .sequence(),
                );
        }
        while let Ok(chunk) = self
            .output
            .try_recv()
        {
            self.progress
                .retire(chunk.sequence());
        }
    }
}

/// One selected transport wakeup, carrying channel ownership or an I/O readiness result.
/// Cancellation is selected first; reads stop while a previously read input batch awaits delivery.
enum TtyWake {
    Cancelled,
    InputPermit(std::result::Result<channel::OwnedPermit<TtyDriverEvent>, mpsc::error::SendError<()>>),
    Output(Option<TtyOutputChunk>),
    Read(io::Result<tokio::io::Ready>),
    Write(io::Result<tokio::io::Ready>),
}

impl TtyTransport {
    /// Takes the epoch's resource lease, channels and cancellation receiver with empty pending buffers.
    /// Progress and the flow producer must describe the same resource as the supplied epoch.
    pub fn new(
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

    /// Services partial reads/writes until EOF, cancellation or a terminal/channel failure.
    /// Input backpressure pauses reads but not output; physical writes update progress before flow
    /// facts and client ACKs. Reports termination, then returns the terminal write fence; dropping
    /// the task retires unwritten output regardless of how this future ends.
    /// Native transport counterpart of the `tty_read_callback()` / `tty_write_callback()` lifecycle;
    /// cancellation and join fences replace libevent event ownership.
    ///
    /// # Panics
    /// The selected input-permit branch requires the parked bytes that enabled that branch.
    pub async fn run(mut self) -> IoTaskExit {
        let cause = loop {
            // Step 1: observe cancellation and retire completed chunks before choosing new I/O interests.
            if *self
                .cancel
                .borrow()
            {
                break TtyTerminalCause::Cancelled;
            }
            self.release_completed_write();

            // Step 2: keep biased wake priority; parked input pauses reads but must not stall output.
            let wake = self
                .next_wake()
                .await;

            // Step 3: service one wake, publishing physical write progress before flow facts and client ACKs.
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
                TtyWake::Read(ready) => {
                    if let Some(cause) = self.service_read(ready) {
                        break cause;
                    }
                }
                TtyWake::Write(ready) => {
                    if let Some(cause) = self
                        .service_write(ready)
                        .await
                    {
                        break cause;
                    }
                }
            }
        };

        // Step 4: report termination before returning the write fence; Drop retires every unwritten tail.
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

    /// Releases the current chunk's storage only after shared progress reports it completed or retired.
    /// Runs before wake selection; it changes no authoritative byte counts and creates no new output buffer.
    fn release_completed_write(&mut self) {
        if self
            .current_write
            .as_ref()
            .is_some_and(|current| {
                self.progress
                    .write_cursor(
                        current
                            .chunk
                            .sequence(),
                    )
                    .is_none_or(|cursor| {
                        cursor
                            == current
                                .chunk
                                .bytes()
                                .len()
                    })
            })
        {
            self.current_write = None;
        }
    }

    /// Wake-selection phase of the native TTY loop, preserving biased cancellation/channel/read/write priority.
    /// Parks reads while input awaits delivery and accepts output only when the current chunk is absent.
    async fn next_wake(&mut self) -> TtyWake {
        let wants_read = self
            .pending_input
            .is_none();
        let wants_write = self
            .current_write
            .is_some();
        let events = self
            .events
            .clone();
        tokio::select! {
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
        }
    }

    /// Input-service phase of the native `tty_read_callback()` equivalent, without client/model borrows.
    /// Keeps input witnessed while queued or parked; EOF/channel/permanent I/O failure terminates the loop.
    /// WouldBlock/Interrupted leave it running without consuming another input quantum.
    fn service_read(&mut self, ready: io::Result<tokio::io::Ready>) -> Option<TtyTerminalCause> {
        let bytes = match ready.and_then(|_| self.read_once()) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => return Some(TtyTerminalCause::Eof),
            Err(error) if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => {
                return None;
            }
            Err(error) => return Some(terminal_from_error(&error)),
        };
        // The bytes stay counted whether queued or parked under backpressure.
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
                return Some(TtyTerminalCause::Failed(io::ErrorKind::BrokenPipe, None));
            }
        }
        None
    }

    /// Output-service phase of the native `tty_write_callback()` equivalent.
    /// Physical progress is recorded by `write_once()` before flow publication, then client ACK publication.
    /// Completed/retired chunks and transient readiness leave the loop running; actual zero-byte writes fail.
    ///
    /// # Panics
    /// A writable wake requires the current chunk that enabled its readiness branch.
    async fn service_write(&mut self, ready: io::Result<tokio::io::Ready>) -> Option<TtyTerminalCause> {
        let bytes = match ready.and_then(|_| self.write_once()) {
            Ok(0) => return None,
            Ok(bytes) => bytes,
            Err(error) if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => {
                return None;
            }
            Err(error) => return Some(terminal_from_error(&error)),
        };
        if self
            .producer
            .report_write(bytes)
            .await
            .is_err()
        {
            return Some(TtyTerminalCause::Failed(io::ErrorKind::BrokenPipe, None));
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
            return Some(TtyTerminalCause::Failed(io::ErrorKind::BrokenPipe, None));
        }
        None
    }

    /// Reads at most one input quantum through the pollable lease, returning `None` for EOF.
    /// Propagates readiness/syscall errors, including WouldBlock and Interrupted, for the loop to classify.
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

    /// Writes the current chunk's authoritative remaining tail and immediately records physical progress.
    /// Requires a current chunk; returns zero for an already retired/completed sequence and propagates
    /// syscall errors. A zero-byte syscall or inconsistent cursor is an error; ACK publication is separate.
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

fn terminal_from_error(error: &io::Error) -> TtyTerminalCause {
    TtyTerminalCause::Failed(error.kind(), error.raw_os_error())
}

/// Completion observed by the role after driving one TTY lifecycle step.
/// `None` includes ordinary activity, pending barriers and unsuccessful attempts; close carries
/// the peer-notification obligation only after resource retirement and client cleanup.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TtyDriveOutcome {
    None,
    Suspended,
    Closed {
        notify_peer: bool,
    },
}

/// Native state steps borrowed only while the caller holds its terminal component.
/// Client/resource orchestration and task admission remain outside the TTY transport.
pub struct TtyDriver;

impl TtyDriver {
    /// Samples native startup intent without consuming pending requests.
    pub fn requested_start(tty: &Tty) -> Option<(Option<ResourceId>, TtyNativeLifecycle)> {
        let native = tty.native();
        (native.requested_start()
            && matches!(native.lifecycle(), TtyNativeLifecycle::Idle | TtyNativeLifecycle::Suspended))
        .then_some((native.resource(), native.lifecycle()))
    }

    /// Takes pending requests before startup's fallible native preparation.
    pub fn take_start_requests(tty: &mut Tty) -> bool {
        tty.take_pending_requests()
    }

    /// Submits output before sampling stop intent, including turns with no stop request.
    pub fn submit_requested_stop(tty: &mut Tty) -> Option<(QuiesceIntent, ResourceId, TtyNativeLifecycle)> {
        tty.submit_output();
        let native = tty.native();
        Some((native.stop_intent()?, native.resource()?, native.lifecycle()))
    }

    /// Requests close after native nonblocking setup fails, without changing notification ownership.
    pub fn request_close(tty: &mut Tty) {
        tty.native_mut()
            .set_requested_stop(Some(QuiesceIntent::Close));
    }

    /// Commits handles only after task admission, before startup output or theme effects.
    pub fn commit_start(
        tty: &mut Tty,
        deadlines: &DeadlineState,
        source: ResourceEpoch,
        output: TtyOutputSender,
        progress: Rc<TransportProgress>,
        cancel: watch::Sender<bool>,
        pending_requests: bool,
    ) {
        tty.set_pending_requests(pending_requests);
        let previous = tty
            .native()
            .deadline_owner();
        let native = tty.native_mut();
        native.set_source(Some(source));
        native.connect_output(output, progress);
        native.set_cancel(Some(cancel));
        native.set_lifecycle(TtyNativeLifecycle::Active);
        native.set_requested_start(false);
        tty.carry_deadlines(deadlines, previous);
    }

    /// Cancels active output before the caller begins resource quiescence.
    pub fn cancel(tty: &mut Tty) {
        let native = tty.native_mut();
        if let Some(cancel) = native.take_cancel() {
            cancel.send_replace(true);
        }
        native.take_output();
    }

    /// Records quiescence only after the corresponding resource/task admission succeeds.
    pub fn quiescing(tty: &mut Tty, intent: QuiesceIntent, restore_started: bool) {
        tty.native_mut()
            .set_lifecycle(TtyNativeLifecycle::Quiescing {
                intent,
                restore_started,
            });
    }

    /// Samples lifecycle and epoch after stop admission without retaining a terminal borrow.
    pub fn state(tty: &Tty) -> (TtyNativeLifecycle, Option<ResourceEpoch>) {
        (
            tty.native()
                .lifecycle(),
            tty.native()
                .source(),
        )
    }

    /// Takes restoration ownership before the caller attempts to lease its quiescing resource.
    pub fn take_restore_plan(tty: &mut Tty) -> Option<RestorePlan> {
        tty.native_mut()
            .take_restore_plan()
    }

    /// Commits the finished native barrier without forgetting descriptors or clearing terminal buffers.
    pub fn finish_stop(tty: &mut Tty, outcome: &QuiesceOutcome) {
        tty.native_mut()
            .set_requested_stop(None);
        tty.native_mut()
            .set_lifecycle(match outcome {
                QuiesceOutcome::Suspended => TtyNativeLifecycle::Suspended,
                QuiesceOutcome::Closed => TtyNativeLifecycle::Closed,
            });
    }

    /// Transfers the close-notification obligation once, after the caller forgets its descriptor alias.
    pub fn take_close_notification(tty: &mut Tty) -> bool {
        tty.native_mut()
            .take_notify_closed()
    }
}

#[cfg(test)]
mod tests {
    mod lifecycle {
        use super::super::{TtyDriveOutcome, TtyDriver, TtyNativeLifecycle};
        use crate::app::core::CoreState;
        use crate::app::core::test_support::test_core;
        use crate::app::driver::RoleDriver;
        use crate::client::test_support::register_test_client_with_flags;
        use crate::ipc::{PeerMessage, PeerMessageHeader};
        use crate::kernel::client_flags::ClientFlags;
        use crate::kernel::model_key::ClientKey;
        use crate::platform::pty::open_pty;
        use crate::process::MessageType;
        use crate::runtime::flow::IoTaskExit;
        use crate::runtime::witness::Descriptor;
        use crate::runtime::{IoTaskKind, QuiesceIntent, ResourceLifecycle};
        use crate::server::client_terminal::create_term;
        use crate::tty::{TermId, TtyFlags};
        use bstr::BString;
        use rustix::io::{Errno, read};
        use std::os::fd::{AsFd, OwnedFd, RawFd};
        use std::sync::Arc;
        use tokio::task::{Id, LocalSet};
        use tokio::time::{Duration, timeout};

        /// Installs the real descriptor alias through identify, then requests ordinary native startup.
        fn opened_terminal() -> (RoleDriver, Arc<CoreState>, ClientKey, OwnedFd) {
            let owner = test_core();
            let core = owner.shared_state();
            crate::command::test_support::initialize_options(&core);
            // Avoid loading the user's configuration when identify publishes this fixture client.
            let key = register_test_client_with_flags(&core, b"tty-lifecycle", ClientFlags::EXIT);
            let (master, slave) = open_pty(None, None)
                .unwrap()
                .into_parts();
            crate::tty::driver::set_nonblocking(master.as_fd(), true).unwrap();
            let mut driver = RoleDriver::start(owner).unwrap();
            for (message_type, descriptor) in [
                (MessageType::MSG_IDENTIFY_STDIN, Some(Descriptor::owned(slave))),
                (MessageType::MSG_IDENTIFY_DONE, None),
            ] {
                let mut message = PeerMessage::from_parts(
                    PeerMessageHeader {
                        message_type: u32::from(message_type),
                        encoded_len: crate::ipc::codec::WIRE_HEADER_LEN as u32,
                        peer_id: 0,
                        process_id: 0,
                    },
                    Vec::new(),
                    descriptor,
                );
                crate::server::server_client_dispatch(
                    core.server_borrow(),
                    key,
                    Some(&mut message),
                    driver
                        .io_context()
                        .process_io(),
                );
            }
            let term = create_term(
                core.server_borrow(),
                key,
                b"lifecycle",
                &[BString::from(b"clear=clear"), BString::from(b"cup=cursor")],
            )
            .unwrap();
            core.client_borrow()
                .with_clients_mut(|clients| {
                    let tty = clients
                        .client_mut(key)
                        .unwrap()
                        .tty_mut();
                    tty.install_term(term);
                    tty.insert_flags(TtyFlags::OPENED);
                    tty.request_start();
                });
            assert_eq!(
                driver
                    .io_context()
                    .drive_tty(core.server_borrow(), key),
                TtyDriveOutcome::None
            );
            core.client_borrow()
                .with_clients(|clients| {
                    let tty = clients
                        .client(key)
                        .unwrap()
                        .tty();
                    assert_eq!(
                        tty.native()
                            .lifecycle(),
                        TtyNativeLifecycle::Active
                    );
                    assert!(
                        tty.flags()
                            .contains(TtyFlags::STARTED)
                    );
                });
            (driver, core, key, master)
        }

        /// A pending barrier must keep the same descriptor alias, term registration and open state.
        fn assert_retained(core: &CoreState, key: ClientKey, fd: RawFd, term: TermId) {
            assert_eq!(
                core.client_borrow()
                    .tty()
                    .terms_newest_first(),
                [term]
            );
            core.client_borrow()
                .with_clients(|clients| {
                    let client = clients
                        .client(key)
                        .unwrap();
                    assert_eq!(client.fd(), Some(fd));
                    assert_eq!(
                        client
                            .tty()
                            .term()
                            .term_id(),
                        Some(term)
                    );
                    assert!(
                        client
                            .tty()
                            .flags()
                            .contains(TtyFlags::OPENED)
                    );
                });
        }

        /// Separates physical task completion from the driver's observation of its join barrier.
        async fn join_terminal_task(driver: &mut RoleDriver, kind: IoTaskKind) -> (Id, IoTaskExit) {
            let mut io = driver.io_context();
            let (resources, _, _, tasks) = io.tty_task_parts();
            let (task, exit) = timeout(Duration::from_secs(2), tasks.join_next_with_id())
                .await
                .unwrap()
                .expect("terminal task")
                .expect("terminal task succeeded");
            let metadata = resources
                .task_metadata(task)
                .unwrap();
            assert_eq!(metadata.kind(), kind);
            (task, exit)
        }

        /// C tty.c:523-546 restores before freeing; native joins defer fd/term release and Closed notification.
        #[test]
        fn close_waits_for_restore_retirement_before_releasing_owners() {
            assert_stop_barrier(QuiesceIntent::Close);
        }

        /// C tty.c:453-519 stops without tty_close's term release at 535; native suspension retains fd and term.
        #[test]
        fn suspend_keeps_term_and_fd_after_restore_retirement() {
            assert_stop_barrier(QuiesceIntent::Suspend);
        }

        fn assert_stop_barrier(intent: QuiesceIntent) {
            let runtime = crate::runtime::build_current_thread().unwrap();
            runtime.block_on(LocalSet::new().run_until(async {
                let (mut driver, core, key, master) = opened_terminal();
                let mux = core.mux_borrow();
                let clients = core.client_borrow();
                let (fd, term, resource, source) = clients.with_clients_mut(|registry| {
                    let client = registry
                        .client_mut(key)
                        .unwrap();
                    let fd = client
                        .fd()
                        .unwrap();
                    let tty = client.tty_mut();
                    let term = tty
                        .term()
                        .term_id()
                        .unwrap();
                    let resource = tty
                        .native()
                        .resource()
                        .unwrap();
                    let source = tty
                        .native()
                        .source()
                        .unwrap();
                    if intent == QuiesceIntent::Close {
                        tty.request_close(
                            mux.deadlines(),
                            clients
                                .tty()
                                .tparm_variables(),
                            false,
                            ClientFlags::empty(),
                            true,
                        );
                    } else {
                        tty.stop(
                            mux.deadlines(),
                            clients
                                .tty()
                                .tparm_variables(),
                            false,
                            ClientFlags::empty(),
                        );
                    }
                    (fd, term, resource, source)
                });

                // Active transport still owes its join, so no restore or final cleanup is admitted.
                assert_eq!(
                    driver
                        .io_context()
                        .drive_tty(core.server_borrow(), key),
                    TtyDriveOutcome::None
                );
                assert_retained(&core, key, fd, term);
                let mut io = driver.io_context();
                assert!(
                    io.io()
                        .resources()
                        .has_task(source)
                );
                let (active, exit) = join_terminal_task(&mut driver, IoTaskKind::TtyActive).await;
                assert_eq!(
                    driver
                        .io_context()
                        .drive_tty(core.server_borrow(), key),
                    TtyDriveOutcome::None
                );
                assert_retained(&core, key, fd, term);
                {
                    let mut io = driver.io_context();
                    let io = io.io();
                    io.resources_mut()
                        .observe_task_exit(active, exit)
                        .unwrap();
                }

                // Restore runs with capabilities and the descriptor retained, including after completion.
                assert_eq!(
                    driver
                        .io_context()
                        .drive_tty(core.server_borrow(), key),
                    TtyDriveOutcome::None
                );
                assert_retained(&core, key, fd, term);
                let (restore, exit) = join_terminal_task(&mut driver, IoTaskKind::TtyRestore).await;
                let restored = timeout(Duration::from_secs(2), async {
                    let mut restored = Vec::new();
                    while restored.len() < b"clear".len() {
                        let mut bytes = [0; 32];
                        match read(master.as_fd(), &mut bytes) {
                            Ok(0) => panic!("restore PTY closed before controls arrived"),
                            Ok(length) => restored.extend_from_slice(&bytes[..length]),
                            Err(Errno::AGAIN) => tokio::task::yield_now().await,
                            Err(error) => panic!("restore PTY read: {error}"),
                        }
                    }
                    restored
                })
                .await
                .unwrap();
                assert_eq!(restored, b"clear");
                assert_eq!(
                    driver
                        .io_context()
                        .drive_tty(core.server_borrow(), key),
                    TtyDriveOutcome::None
                );
                assert_retained(&core, key, fd, term);
                {
                    let mut io = driver.io_context();
                    let io = io.io();
                    io.resources_mut()
                        .observe_task_exit(restore, exit)
                        .unwrap();
                }

                let outcome = driver
                    .io_context()
                    .drive_tty(core.server_borrow(), key);
                if intent == QuiesceIntent::Suspend {
                    assert_eq!(outcome, TtyDriveOutcome::Suspended);
                    assert_retained(&core, key, fd, term);
                    {
                        let mut context = driver.io_context();
                        let io = context.io();
                        assert_eq!(
                            io.resources()
                                .lifecycle(resource)
                                .unwrap(),
                            ResourceLifecycle::Suspended
                        );
                    }
                    clients.with_clients(|clients| {
                        let tty = clients
                            .client(key)
                            .unwrap()
                            .tty();
                        assert_eq!(
                            tty.native()
                                .lifecycle(),
                            TtyNativeLifecycle::Suspended
                        );
                    });
                    // Closing the suspended terminal must finally retire the retained registration.
                    clients.with_clients_mut(|registry| {
                        let tty = registry
                            .client_mut(key)
                            .unwrap()
                            .tty_mut();
                        tty.request_close(
                            mux.deadlines(),
                            clients
                                .tty()
                                .tparm_variables(),
                            false,
                            ClientFlags::empty(),
                            true,
                        );
                    });
                    assert_eq!(
                        driver
                            .io_context()
                            .drive_tty(core.server_borrow(), key),
                        TtyDriveOutcome::Closed {
                            notify_peer: true
                        }
                    );
                } else {
                    assert_eq!(
                        outcome,
                        TtyDriveOutcome::Closed {
                            notify_peer: true
                        }
                    );
                }
                {
                    let mut context = driver.io_context();
                    let io = context.io();
                    assert_eq!(
                        io.resources()
                            .lifecycle(resource)
                            .unwrap(),
                        ResourceLifecycle::Closed
                    );
                }
                assert!(
                    clients
                        .tty()
                        .terms_newest_first()
                        .is_empty()
                );
                clients.with_clients_mut(|clients| {
                    let client = clients
                        .client_mut(key)
                        .unwrap();
                    assert_eq!(client.fd(), None);
                    assert!(
                        !client
                            .tty()
                            .has_term()
                    );
                    assert!(
                        !client
                            .tty()
                            .flags()
                            .contains(TtyFlags::OPENED)
                    );
                    assert!(!TtyDriver::take_close_notification(client.tty_mut()));
                });
                assert_eq!(
                    driver
                        .io_context()
                        .drive_tty(core.server_borrow(), key),
                    TtyDriveOutcome::None,
                    "Closed notification replayed"
                );
                assert_eq!(read(master.as_fd(), &mut [0; 1]), Err(Errno::IO), "PTY slave root remained open");
            }));
        }
    }

    #[test]
    fn failed_driver_start_clears_pending_requests() {
        use super::{TtyDriveOutcome, TtyNativeLifecycle};
        use crate::app::driver::RoleDriver;
        use crate::client::test_support::register_test_client;
        use crate::kernel::identity::{IoEpoch, ResourceId};
        use crate::runtime::flow::{ResourceEpoch, TransportProgress};
        use crate::tty::TtyFlags;
        use std::rc::Rc;

        let runtime = crate::runtime::build_current_thread().expect("driver runtime");
        let _entered = runtime.enter();
        let owner = crate::app::core::test_support::test_core();
        let core = owner.shared_state();
        let key = register_test_client(&core, b"failed-start");
        core.client_borrow()
            .with_clients_mut(|clients| {
                let tty = clients
                    .client_mut(key)
                    .expect("registered client")
                    .tty_mut();
                let resource = ResourceId::new(1, 1).expect("resource identity");
                tty.native_mut()
                    .register(
                        ResourceEpoch::new(resource, IoEpoch::INITIAL),
                        Rc::new(TransportProgress::default()),
                    );
                tty.remove_flags(tty.flags());
                tty.insert_flags(TtyFlags::OPENED);
                tty.request_start();
                tty.set_pending_requests(true);
            });
        let mut driver = RoleDriver::start(owner).expect("role driver");
        assert_eq!(
            driver
                .io_context()
                .drive_tty(core.server_borrow(), key),
            TtyDriveOutcome::None
        );
        core.client_borrow()
            .with_clients(|clients| {
                let tty = clients
                    .client(key)
                    .expect("registered client")
                    .tty();
                assert!(!tty.pending_requests());
                assert_eq!(
                    tty.native()
                        .lifecycle(),
                    TtyNativeLifecycle::Idle
                );
                assert_eq!(
                    tty.native()
                        .stop_intent(),
                    Some(crate::runtime::QuiesceIntent::Close)
                );
            });
    }

    mod tty_transport {
        #[cfg(soma_internal_resource_probe)]
        use super::super::{TTY_READ_QUANTUM, write};
        use super::super::{TtyTransport, read};
        use crate::platform::pty::open_pty;
        use crate::runtime::build_current_thread;
        use crate::runtime::flow::{ResourceFlowProducer, TransportProgress, TryDataEntry, data_entry};
        #[cfg(soma_internal_resource_probe)]
        use crate::runtime::witness::live_counts;
        use crate::runtime::{IoResources, ModelLink, UnregisteredResource};
        use crate::tty::driver::{
            TtyDriverEvent, TtyOutputChunk, TtyOutputSender, set_nonblocking, tty_event_channel,
            tty_output_channel,
        };
        use rustix::io::Errno;
        use rustix::termios::{LocalModes, OptionalActions, tcgetattr, tcsetattr};
        use std::os::fd::{AsFd, OwnedFd};
        use std::rc::Rc;
        use tokio::sync::watch;
        use tokio::task::LocalSet;
        use tokio::time::{Duration, timeout};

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
                let (master, slave) = open_pty(None, None)
                    .expect("failed to open the TTY input PTY")
                    .into_parts();
                set_nonblocking(master.as_fd(), true).expect("failed to make the PTY master nonblocking");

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
            let (master, slave) = open_pty(None, None)
                .expect("failed to open the TTY output PTY")
                .into_parts();
            set_nonblocking(master.as_fd(), true).expect("failed to make the PTY master nonblocking");
            set_nonblocking(slave.as_fd(), true).expect("failed to make the PTY slave nonblocking");
            let mut termios = tcgetattr(slave.as_fd()).expect("failed to read PTY termios");
            termios
                .local_modes
                .remove(LocalModes::ICANON | LocalModes::ECHO);
            tcsetattr(slave.as_fd(), OptionalActions::Now, &termios)
                .expect("failed to put the PTY slave in raw mode");
            (master, slave)
        }

        /// Output the owner handed over stops being the owner's to see: the shared
        /// progress is the only thing still reporting it. A task that ends holding
        /// a half-written chunk with more queued behind it must therefore give up
        /// what it never wrote, or those bytes stay outstanding for the life of the
        /// resource and the owner keeps reporting payload nobody holds.
        #[test]
        fn a_cancelled_tty_task_retires_the_output_it_never_wrote() {
            assert_partial_output_retired(false);
        }

        /// C tty.c:530-535 frees pending output; forced native task abort must also settle every unwritten byte.
        #[test]
        fn an_aborted_tty_task_retires_current_and_queued_output() {
            assert_partial_output_retired(true);
        }

        fn assert_partial_output_retired(abort: bool) {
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

                if abort {
                    task.abort();
                } else {
                    cancel.send_replace(true);
                }
                drop(output);
                let joined = timeout(Duration::from_secs(5), task)
                    .await
                    .expect("the TTY task did not join");
                if abort {
                    let Err(error) = joined else {
                        panic!("aborted TTY task succeeded");
                    };
                    assert!(error.is_cancelled());
                } else {
                    joined.expect("the TTY task panicked");
                }

                let mut physical = 0;
                while let TryDataEntry::Ready(fact) = data_receiver.try_recv_entry() {
                    assert_eq!(fact.source(), source, "write progress came from another resource");
                    physical = fact
                        .physical_offset()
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
            assert_unpolled_output_retired(false);
        }

        /// C tty.c:530-535 frees output once; pre-poll native disposal must not double-count an earlier discard.
        #[test]
        fn discarded_output_dropped_before_the_first_poll_leaves_no_accounting_debt() {
            assert_unpolled_output_retired(true);
        }

        fn assert_unpolled_output_retired(discard_first: bool) {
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

                if discard_first {
                    assert_eq!(
                        progress
                            .discard_submitted()
                            .bytes,
                        4096 + 2048
                    );
                    assert_eq!(progress.outstanding(), 0);
                }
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
                assert_eq!(
                    progress
                        .discard_submitted()
                        .bytes,
                    512,
                    "retirement changed the next epoch's debt"
                );
                assert_eq!(progress.outstanding(), 0);
            }));
        }
    }
}
