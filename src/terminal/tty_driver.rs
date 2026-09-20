/****************************************************************************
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
 ************************************************************************* */

use std::ffi::CStr;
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
use crate::runtime::flow::{
    IoTaskExit, ResourceEpoch, ResourceFlowProducer, TaskResiduals, TerminalCause,
    TransportProgress, TtyChunkSequence,
};
use crate::runtime::io::{PollableTaskResource, TtyRestoreResource};
use crate::terminal::terminfo::tparm::{Param, expand};

const TTY_EVENT_CAPACITY: usize = 64;
pub(crate) const TTY_OUTPUT_CAPACITY: usize = 32;
const TTY_READ_QUANTUM: usize = 16 * 1024;
const TTY_RAW_ATTEMPTS: usize = 5;
const TTY_RAW_RETRY_DELAY: Duration = Duration::from_micros(100);

nix::ioctl_read_bad!(tty_get_winsize, TIOCGWINSZ, Winsize);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TtyTerminalCause {
    Eof,
    Cancelled,
    Failed(io::ErrorKind, Option<i32>),
}

pub(crate) enum TtyDriverEvent {
    Input {
        source: ResourceEpoch,
        bytes: Vec<u8>,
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

pub(crate) type TtyEventSender = mpsc::Sender<TtyDriverEvent>;
pub(crate) type TtyEventReceiver = mpsc::Receiver<TtyDriverEvent>;

pub(crate) fn tty_event_channel() -> (TtyEventSender, TtyEventReceiver) {
    mpsc::channel(TTY_EVENT_CAPACITY)
}

pub(crate) struct TtyOutputChunk {
    pub(crate) sequence: TtyChunkSequence,
    pub(crate) bytes: Vec<u8>,
}

pub(crate) type TtyOutputSender = mpsc::Sender<TtyOutputChunk>;
pub(crate) type TtyOutputReceiver = mpsc::Receiver<TtyOutputChunk>;

pub(crate) fn tty_output_channel() -> (TtyOutputSender, TtyOutputReceiver) {
    mpsc::channel(TTY_OUTPUT_CAPACITY)
}

pub(crate) struct TtyTransport {
    source: ResourceEpoch,
    resource: PollableTaskResource,
    output: TtyOutputReceiver,
    events: TtyEventSender,
    cancel: watch::Receiver<bool>,
    progress: Rc<TransportProgress>,
    producer: ResourceFlowProducer,
    current_write: Option<TtyOutputChunk>,
    pending_input: Option<Vec<u8>>,
}

enum TtyWake {
    Cancelled,
    InputPermit(Result<mpsc::OwnedPermit<TtyDriverEvent>, mpsc::error::SendError<()>>),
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
            if *self.cancel.borrow() {
                break TtyTerminalCause::Cancelled;
            }
            if self.current_write.as_ref().is_some_and(|chunk| {
                self.progress
                    .write_cursor(chunk.sequence)
                    .is_none_or(|cursor| cursor == chunk.bytes.len())
            }) {
                self.current_write = None;
            }

            let wants_read = self.pending_input.is_none();
            let wants_write = self.current_write.is_some();
            let events = self.events.clone();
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
                TtyWake::Output(Some(chunk)) => self.current_write = Some(chunk),
                TtyWake::Output(None) => break TtyTerminalCause::Cancelled,
                TtyWake::Read(ready) => match ready.and_then(|_| self.read_once()) {
                    Ok(Some(bytes)) => {
                        match self.events.try_send(TtyDriverEvent::Input {
                            source: self.source,
                            bytes,
                        }) {
                            Ok(()) => {}
                            Err(mpsc::error::TrySendError::Full(event)) => {
                                let TtyDriverEvent::Input { bytes, .. } = event else {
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
                        if matches!(
                            error.kind(),
                            io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                        ) => {}
                    Err(error) => break terminal_from_error(&error),
                },
                TtyWake::Write(ready) => match ready.and_then(|_| self.write_once()) {
                    Ok(0) => {}
                    Ok(bytes) => {
                        if self.producer.report_write(bytes).await.is_err() {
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
                        if matches!(
                            error.kind(),
                            io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                        ) => {}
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
            self.producer.read_fence(terminal),
            self.producer.write_fence(terminal),
            TaskResiduals::default(),
        )
    }

    fn read_once(&self) -> io::Result<Option<Vec<u8>>> {
        let mut bytes = vec![0; TTY_READ_QUANTUM];
        let mut readiness = self
            .resource
            .registration
            .try_io(Interest::READABLE, |lease| {
                read(lease, &mut bytes).map_err(errno_to_io)
            })?;
        if readiness == 0 {
            return Ok(None);
        }
        bytes.truncate(readiness);
        Ok(Some(bytes))
    }

    fn write_once(&mut self) -> io::Result<usize> {
        let chunk = self
            .current_write
            .as_ref()
            .expect("TTY writable branch without output");
        let Some(cursor) = self.progress.write_cursor(chunk.sequence) else {
            self.current_write = None;
            return Ok(0);
        };
        if cursor == chunk.bytes.len() {
            self.current_write = None;
            return Ok(0);
        }
        let written = self
            .resource
            .registration
            .try_io(Interest::WRITABLE, |lease| {
                write(lease, &chunk.bytes[cursor..]).map_err(errno_to_io)
            })?;
        if written == 0 {
            return Err(io::Error::new(
                io::ErrorKind::WriteZero,
                "TTY write made no progress",
            ));
        }
        if !self.progress.record_physical(chunk.sequence, written) {
            return Err(io::Error::other(
                "TTY write exceeded authoritative chunk cursor",
            ));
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
        self.restore().await;
        IoTaskExit::new(
            self.source,
            self.producer.read_fence(TerminalCause::Drained),
            self.producer.write_fence(TerminalCause::Drained),
            TaskResiduals::default(),
        )
    }

    async fn restore(&self) {
        // These two early returns deliberately preserve the fixed tmux order.
        let mut winsize = Winsize {
            ws_row: 0,
            ws_col: 0,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        if cfg!(test) && self.injects(RestoreFault::Winsize)
            || unsafe { tty_get_winsize(self.resource.as_fd().as_raw_fd(), &mut winsize) }.is_err()
        {
            return;
        }
        if cfg!(test) && self.injects(RestoreFault::Tcsetattr)
            || tcsetattr(
                self.resource.as_fd(),
                SetArg::TCSANOW,
                &self.plan.saved_termios,
            )
            .is_err()
        {
            return;
        }

        if let Some(format) = &self.plan.csr_format
            && let Some(expanded) = expand(
                format,
                &[
                    Param::Number(0),
                    Param::Number(i32::from(winsize.ws_row) - 1),
                ],
            )
        {
            let bytes = unsafe { CStr::from_ptr(expanded) }.to_bytes();
            write_restore(self.resource.as_fd(), bytes).await;
        }
        for control in &self.plan.controls {
            write_restore(self.resource.as_fd(), control).await;
        }
        let _ = set_nonblocking(self.resource.as_fd(), false);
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
    use nix::sys::termios::tcgetattr;
    use nix::unistd::read;

    use super::*;
    use crate::runtime::flow::{ResourceFlowProducer, data_entry};
    use crate::runtime::io::{IoResources, ModelLink, QuiesceIntent, UnregisteredResource};

    fn restore_fixture(fault: RestoreFault) -> (TtyRestore, OwnedFd) {
        let pty = openpty(None, None).expect("failed to open restore PTY");
        set_nonblocking(pty.master.as_fd(), true).expect("failed to make PTY master nonblocking");
        set_nonblocking(pty.slave.as_fd(), true).expect("failed to make PTY slave nonblocking");
        let saved_termios = tcgetattr(pty.slave.as_fd()).expect("failed to read PTY termios");

        let mut resources = IoResources::default();
        let resource = resources
            .try_register(UnregisteredResource::Fd(pty.slave), ModelLink::Role)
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

    fn assert_early_return_left_output_and_blocking_untouched(
        restore: &TtyRestore,
        master: &OwnedFd,
    ) {
        let flags = OFlag::from_bits_truncate(
            fcntl(restore.resource.as_fd(), FcntlArg::F_GETFL)
                .expect("failed to inspect restored descriptor flags"),
        );
        assert!(
            flags.contains(OFlag::O_NONBLOCK),
            "early return reached blocking restore"
        );
        let mut bytes = [0; 32];
        assert_eq!(
            read(master.as_fd(), &mut bytes),
            Err(Errno::EAGAIN),
            "early return wrote restore controls",
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn winsize_failure_returns_before_termios_controls_and_blocking() {
        let (restore, master) = restore_fixture(RestoreFault::Winsize);
        restore.restore().await;
        assert_early_return_left_output_and_blocking_untouched(&restore, &master);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn tcsetattr_failure_returns_before_controls_and_blocking() {
        let (restore, master) = restore_fixture(RestoreFault::Tcsetattr);
        restore.restore().await;
        assert_early_return_left_output_and_blocking_untouched(&restore, &master);
    }
}
