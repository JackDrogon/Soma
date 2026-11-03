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
use std::rc::Weak;

use rustix::io::write;
use rustix::termios::{OptionalActions, Termios, Winsize};
use soma_platform::termios::apply_termios;
use soma_resource::kind::Fd;
use soma_resource::port::Port;
use soma_terminfo::tparm::{Param, Variables, expand};
use tokio::time::{Duration, sleep};

use super::terminal_modes::{set_nonblocking, terminal_size};
use crate::tty_state::TtyState;

const TTY_RAW_ATTEMPTS: usize = 5;
const TTY_RAW_RETRY_DELAY: Duration = Duration::from_micros(100);

/// Owned saved termios, optional scroll-region format and ordered terminal-reset control bytes.
/// Prepared before quiescence so restoration does not need the client that requested suspend/close.
pub struct RestorePlan {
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

/// The task restoring a stopped terminal (the tail of tmux `tty_stop_tty()`), writing straight to its descriptor
/// while no read/write loop runs. It holds the role's parameter variables weakly with a snapshot to fall back on, so
/// it never keeps the role alive.
pub struct TtyRestore {
    live_variables: Weak<Variables>,
    variables: Variables,
    port: Port<Fd>,
    plan: RestorePlan,
}

impl TtyRestore {
    /// Takes the terminal's stream and restore plan and snapshots the parameter variables.
    pub fn new(tty: &TtyState, port: Port<Fd>, plan: RestorePlan) -> Self {
        Self {
            live_variables: tty.weak_tparm_variables(),
            // Restoration can outlive the role. After shutdown no other tty can read its writes.
            variables: Variables::new(
                tty.tparm_variables()
                    .get(),
            ),
            port,
            plan,
        }
    }

    /// Restores the terminal as far as it can; like tmux, a failure silently ends restoration.
    pub async fn run(self) {
        self.restore(terminal_size, |fd, termios| apply_termios(fd, OptionalActions::Now, termios))
            .await;
    }

    /// Reads the live size and restores termios before expanding CSR and writing the ordered reset controls, then
    /// makes the descriptor blocking again. A size or termios failure, or a stream already gone, stops at once. Uses
    /// the live role variables when available, otherwise the task's snapshot.
    async fn restore(
        &self,
        get_size: impl FnOnce(BorrowedFd<'_>) -> Option<Winsize>,
        set_termios: impl FnOnce(BorrowedFd<'_>, &Termios) -> io::Result<()>,
    ) {
        // These two early returns deliberately preserve the fixed tmux order.
        let Some(Some(winsize)) = self
            .port
            .with_fd(get_size)
        else {
            return;
        };
        let saved = &self
            .plan
            .saved_termios;
        if !matches!(
            self.port
                .with_fd(|fd| set_termios(fd, saved)),
            Some(Ok(()))
        ) {
            return;
        }

        let expanded = self
            .plan
            .csr_format()
            .and_then(|format| {
                let live = self
                    .live_variables
                    .upgrade();
                let variables = live
                    .as_deref()
                    .unwrap_or(&self.variables);
                expand(variables, format, &[Param::Number(0), Param::Number(i32::from(winsize.ws_row) - 1)])
            });
        if let Some(expanded) = expanded {
            self.write_raw(&expanded)
                .await;
        }
        for control in self
            .plan
            .controls()
        {
            self.write_raw(control)
                .await;
        }
        let _ = self
            .port
            .with_fd(|fd| set_nonblocking(fd, false));
    }

    /// Writes a restore sequence with at most five partial-write attempts and 100 us waits on WouldBlock.
    /// Port of `tty_raw()`; zero progress, other errors, a stream gone or attempt exhaustion abandon the tail.
    async fn write_raw(&self, mut bytes: &[u8]) {
        for _ in 0..TTY_RAW_ATTEMPTS {
            if bytes.is_empty() {
                break;
            }
            let Some(written) = self
                .port
                .with_fd(|fd| write(fd, bytes).map_err(io::Error::from))
            else {
                break;
            };
            match written {
                Ok(0) => break,
                Ok(written) => bytes = &bytes[written..],
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => sleep(TTY_RAW_RETRY_DELAY).await,
                Err(_) => break,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::fd::{AsFd, OwnedFd};
    use std::rc::Rc;
    use std::{thread, time};

    use rustix::fs::{OFlags, fcntl_getfl};
    use rustix::io::{Errno, read};
    use rustix::termios::{LocalModes, SpecialCodeIndex, Termios, tcgetattr, tcsetattr};
    use soma_platform::pty::open_pty;
    use soma_resource::handle::Handle;
    use soma_resource::io::Io;
    use soma_runtime::stream::tty_stream::TtyStream;
    use tokio::time::timeout;

    use super::{
        Fd, OptionalActions, RestorePlan, TtyRestore, apply_termios, io, set_nonblocking, terminal_size,
    };
    use crate::test_fixtures::TtyFixture;

    /// A restore of a nonblocking PTY slave held as a terminal stream; the master reads what restoration writes.
    /// The stream handle must outlive the restore, which only borrows its descriptor.
    fn restore_fixture(fixture: &TtyFixture) -> (TtyRestore, OwnedFd, Handle<Fd>) {
        let (master, slave) = open_pty(None, None)
            .expect("failed to open restore PTY")
            .into_parts();
        set_nonblocking(master.as_fd(), true).expect("failed to make PTY master nonblocking");
        set_nonblocking(slave.as_fd(), true).expect("failed to make PTY slave nonblocking");
        let saved_termios = tcgetattr(slave.as_fd()).expect("failed to read PTY termios");

        let io = Rc::new(Io::default());
        let stream = io.open::<Fd>(Box::new(TtyStream::new(slave).expect("failed to register restore PTY")));
        let restore = TtyRestore::new(
            fixture.state(),
            io.port(stream.reference()),
            RestorePlan::new(saved_termios, None, vec![b"restore-control".to_vec()]),
        );
        (restore, master, stream)
    }

    /// The restored descriptor's file status flags.
    fn flags(restore: &TtyRestore) -> OFlags {
        restore
            .port
            .with_fd(|fd| fcntl_getfl(fd))
            .expect("restore stream is gone")
            .expect("failed to inspect restored descriptor flags")
    }

    /// The restored descriptor's terminal settings.
    fn termios(restore: &TtyRestore) -> Termios {
        restore
            .port
            .with_fd(|fd| tcgetattr(fd))
            .expect("restore stream is gone")
            .expect("failed to read restored termios")
    }

    fn assert_early_return_left_output_and_blocking_untouched(restore: &TtyRestore, master: &OwnedFd) {
        assert!(flags(restore).contains(OFlags::NONBLOCK), "early return reached blocking restore");
        let mut bytes = [0; 32];
        assert_eq!(read(master.as_fd(), &mut bytes), Err(Errno::AGAIN), "early return wrote restore controls",);
    }

    mod restore_variables {
        use std::time;

        use tokio::task;

        use super::*;
        use crate::term::{TermCaps, TtyCode};

        /// A restore plan whose CSR reads and writes uppercase variables through real capability expansion.
        fn variable_restore(fixture: &TtyFixture) -> (TtyRestore, OwnedFd, Handle<Fd>) {
            let (mut restore, master, stream) = restore_fixture(fixture);
            restore.plan = RestorePlan::new(
                restore
                    .plan
                    .saved_termios
                    .clone(),
                Some(b"%gA%d,%p1%d,%p2%d%{123}%PA".to_vec()),
                Vec::new(),
            );
            (restore, master, stream)
        }

        /// Collects the short CSR write from a nonblocking PTY without assuming a single read.
        async fn assert_restored_bytes(restore: &TtyRestore, master: &OwnedFd, expected: &[u8]) {
            restore
                .restore(terminal_size, |fd, termios| apply_termios(fd, OptionalActions::Now, termios))
                .await;
            let output = timeout(time::Duration::from_secs(2), async {
                let mut output = Vec::new();
                while output.len() < expected.len() {
                    let mut bytes = [0; 64];
                    match read(master.as_fd(), &mut bytes) {
                        Ok(length) => output.extend_from_slice(&bytes[..length]),
                        Err(Errno::AGAIN) => task::yield_now().await,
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
            let fixture = TtyFixture::new();
            let (restore, master, _stream) = variable_restore(&fixture);
            let mut term = TermCaps::new(b"live", None);
            term.apply(b"setaf=%p1%PA:setab=%p1%Pa%gA%d", true);
            // When
            assert!(
                term.string_i(
                    fixture
                        .state()
                        .tparm_variables(),
                    TtyCode::TTYC_SETAF,
                    91
                )
                .is_empty()
            );
            assert_restored_bytes(&restore, &master, b"91,0,-1").await;
            // Then
            assert_eq!(
                term.string_i(
                    fixture
                        .state()
                        .tparm_variables(),
                    TtyCode::TTYC_SETAB,
                    0
                ),
                b"123",
                "CSR did not commit its uppercase write"
            );
        }

        /// Given a restore created before shutdown, when the role disappears, then CSR retains its saved variables.
        #[tokio::test(flavor = "current_thread")]
        async fn restore_keeps_variables_after_role_shutdown() {
            // Given
            let fixture = TtyFixture::new();
            let mut term = TermCaps::new(b"shutdown", None);
            term.apply(b"setaf=%p1%PA", true);
            assert!(
                term.string_i(
                    fixture
                        .state()
                        .tparm_variables(),
                    TtyCode::TTYC_SETAF,
                    41
                )
                .is_empty()
            );
            let (restore, master, _stream) = variable_restore(&fixture);
            // When
            drop(fixture);
            // Then
            assert_restored_bytes(&restore, &master, b"41,0,-1").await;
        }
    }

    /// Given a restore plan, when applied to a PTY, then CSR precedes byte-exact controls and blocking is restored.
    #[tokio::test(flavor = "current_thread")]
    async fn successful_restore_keeps_control_order_bytes_and_saved_termios() {
        // Given
        let fixture = TtyFixture::new();
        let (mut restore, master, _stream) = restore_fixture(&fixture);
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
        let deadline = time::Instant::now() + time::Duration::from_secs(2);
        while output.len() < expected.len() && time::Instant::now() < deadline {
            let mut bytes = [0; 64];
            match read(master.as_fd(), &mut bytes) {
                Ok(length) => output.extend_from_slice(&bytes[..length]),
                Err(Errno::AGAIN) => thread::sleep(time::Duration::from_millis(1)),
                Err(error) => panic!("restore output: {error}"),
            }
        }
        assert_eq!(output, expected);
        assert_eq!(format!("{:?}", termios(&restore)), format!("{saved_termios:?}"));
        assert!(!flags(&restore).contains(OFlags::NONBLOCK));
    }

    /// Given saved settings and a changed live terminal, when restored, then modes and control codes revert exactly.
    #[tokio::test(flavor = "current_thread")]
    async fn saved_settings_replace_changed_modes_and_control_codes() {
        // Given
        let fixture = TtyFixture::new();
        let (restore, _master, _stream) = restore_fixture(&fixture);
        let saved = restore
            .plan
            .saved_termios
            .clone();
        let mut changed = saved.clone();
        changed
            .local_modes
            .toggle(LocalModes::ECHO);
        changed.special_codes[SpecialCodeIndex::VERASE] = 0x08;
        restore
            .port
            .with_fd(|fd| tcsetattr(fd, OptionalActions::Now, &changed))
            .unwrap()
            .unwrap();
        let altered = termios(&restore);
        assert_ne!(format!("{altered:?}"), format!("{saved:?}"), "fixture did not change terminal settings");
        // When
        restore
            .restore(terminal_size, |fd, settings| apply_termios(fd, OptionalActions::Now, settings))
            .await;
        // Then
        let restored = termios(&restore);
        assert_eq!(format!("{restored:?}"), format!("{saved:?}"), "saved termios was not restored");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn winsize_failure_returns_before_termios_controls_and_blocking() {
        let fixture = TtyFixture::new();
        let (restore, master, _stream) = restore_fixture(&fixture);
        restore
            .restore(|_| None, |_, _| panic!("winsize failure must skip tcsetattr"))
            .await;
        assert_early_return_left_output_and_blocking_untouched(&restore, &master);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn tcsetattr_failure_returns_before_controls_and_blocking() {
        let fixture = TtyFixture::new();
        let (restore, master, _stream) = restore_fixture(&fixture);
        restore
            .restore(terminal_size, |_, _| Err(io::ErrorKind::InvalidInput.into()))
            .await;
        assert_early_return_left_output_and_blocking_untouched(&restore, &master);
    }
}
