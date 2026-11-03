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

use std::rc::Weak;
use std::time::Duration;
use std::{io, thread};

use rustix::termios::Termios;
use soma_resource::kind::Tty;
use soma_resource::port::Port;
use soma_resource::stream::BlockingMode;
use soma_terminfo::tparm::{Param, Variables, expand};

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
    port: Port<Tty>,
    plan: RestorePlan,
}

impl TtyRestore {
    /// Takes the terminal's stream and restore plan and snapshots the parameter variables.
    pub fn new(tty: &TtyState, port: Port<Tty>, plan: RestorePlan) -> Self {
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

    /// Reads the live size and restores termios before expanding CSR and writing the ordered reset controls, then
    /// makes the descriptor blocking again. A size or termios failure, or a stream already gone, stops at once. Uses
    /// the live role variables when available, otherwise the task's snapshot.
    pub async fn run(self) {
        // These two early returns deliberately preserve the fixed tmux order.
        let Some(Ok(winsize)) = self
            .port
            .terminal_size()
        else {
            return;
        };

        let saved = &self
            .plan
            .saved_termios;
        if !matches!(
            self.port
                .apply_termios(saved),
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
            self.write_raw(&expanded);
        }

        for control in self
            .plan
            .controls()
        {
            self.write_raw(control);
        }

        let _ = self
            .port
            .set_blocking_mode(BlockingMode::Blocking);
    }

    /// Writes a restore sequence with at most five partial-write attempts and 100 us waits on WouldBlock.
    /// Port of `tty_raw()`; zero progress, other errors, a stream gone or attempt exhaustion abandon the tail.
    fn write_raw(&self, mut bytes: &[u8]) {
        for _ in 0..TTY_RAW_ATTEMPTS {
            if bytes.is_empty() {
                break;
            }

            let Some(written) = self
                .port
                .write_immediate(bytes)
            else {
                break;
            };

            match written {
                Ok(0) => break,
                Ok(written) => bytes = &bytes[written..],
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    // Like C tty_raw's usleep(100), restore retries block for at most 0.5 ms per sequence.
                    thread::sleep(TTY_RAW_RETRY_DELAY);
                }
                Err(_) => break,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::os::fd::{AsFd, OwnedFd};
    use std::pin::Pin;
    use std::rc::Rc;
    use std::task::{Context, Poll};
    use std::{thread, time};

    use rustix::fs::{OFlags, fcntl_getfl};
    use rustix::io::{Errno, read};
    use rustix::termios::{LocalModes, SpecialCodeIndex, Termios, Winsize, tcgetattr};
    use soma_platform::pty::open_pty;
    use soma_resource::handle::Handle;
    use soma_resource::io::Io;
    use soma_resource::stream::Stream;
    use soma_runtime::stream::tty_stream::TtyStream;
    use soma_runtime::terminal;
    use soma_test_harness::local_runtime::{self, timeout};
    use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

    use super::*;
    use crate::test_fixtures::TtyFixture;

    /// A restore of a nonblocking PTY slave held as a terminal stream; the master reads what restoration writes.
    /// The stream handle must outlive the restore, which only borrows its descriptor.
    fn restore_fixture(fixture: &TtyFixture) -> (TtyRestore, OwnedFd, OwnedFd, Handle<Tty>) {
        let (master, slave) = open_pty(None, None)
            .expect("failed to open restore PTY")
            .into_parts();
        terminal::set_nonblocking(master.as_fd(), /* enabled */ true)
            .expect("failed to make PTY master nonblocking");
        terminal::set_nonblocking(slave.as_fd(), /* enabled */ true)
            .expect("failed to make PTY slave nonblocking");
        let saved_termios = tcgetattr(slave.as_fd()).expect("failed to read PTY termios");
        let descriptor = slave
            .try_clone()
            .expect("duplicate restore PTY");

        let io = Rc::new(Io::default());
        let stream = io.open::<Tty>(Box::new(TtyStream::new(slave).expect("failed to register restore PTY")));
        let restore = TtyRestore::new(
            fixture.state(),
            io.port(stream.reference()),
            RestorePlan::new(saved_termios, None, vec![b"restore-control".to_vec()]),
        );

        (restore, master, descriptor, stream)
    }

    /// The failing boundary in a restore stream, independent of the descriptor's validity.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum RestoreFailure {
        Size,
        Termios,
    }

    /// Observations retained by a test after restoration consumes its task.
    struct RestoreEffects {
        termios_attempts: usize,
        writes: Vec<Vec<u8>>,
        mode: BlockingMode,
    }

    /// Injects failures at the Stream boundary, not through a production restore parameter.
    struct FailingRestoreStream {
        failure: RestoreFailure,
        // The stream records effects while the test observes them after the task is consumed.
        effects: Rc<RefCell<RestoreEffects>>,
    }

    impl AsyncRead for FailingRestoreStream {
        fn poll_read(
            self: Pin<&mut Self>,
            _cx: &mut Context<'_>,
            _buf: &mut ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            panic!("restoration must not read the byte stream")
        }
    }

    impl AsyncWrite for FailingRestoreStream {
        fn poll_write(self: Pin<&mut Self>, _cx: &mut Context<'_>, _bytes: &[u8]) -> Poll<io::Result<usize>> {
            panic!("restoration must use immediate writes")
        }

        fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            panic!("restoration must not flush the byte stream")
        }

        fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            panic!("restoration must not shut down the byte stream")
        }
    }

    impl Stream for FailingRestoreStream {
        fn terminal_size(&self) -> io::Result<Winsize> {
            match self.failure {
                RestoreFailure::Size => Err(io::ErrorKind::InvalidInput.into()),
                RestoreFailure::Termios => Ok(Winsize {
                    ws_row: 0,
                    ws_col: 0,
                    ws_xpixel: 0,
                    ws_ypixel: 0,
                }),
            }
        }

        fn apply_termios(&self, _settings: &Termios) -> io::Result<()> {
            self.effects
                .borrow_mut()
                .termios_attempts += 1;

            Err(io::ErrorKind::InvalidInput.into())
        }

        fn write_immediate(&self, bytes: &[u8]) -> io::Result<usize> {
            self.effects
                .borrow_mut()
                .writes
                .push(bytes.to_vec());

            Ok(bytes.len())
        }

        fn set_blocking_mode(&self, mode: BlockingMode) -> io::Result<()> {
            self.effects
                .borrow_mut()
                .mode = mode;

            Ok(())
        }
    }

    impl FailingRestoreStream {
        /// Uses real saved settings but scripts the control boundary under test.
        fn open(
            fixture: &TtyFixture,
            failure: RestoreFailure,
        ) -> (TtyRestore, Handle<Tty>, Rc<RefCell<RestoreEffects>>) {
            let (_master, slave) = open_pty(None, None)
                .expect("saved restore settings")
                .into_parts();
            let saved = tcgetattr(&slave).expect("read saved settings");
            let effects = Rc::new(RefCell::new(RestoreEffects {
                termios_attempts: 0,
                writes: Vec::new(),
                mode: BlockingMode::Nonblocking,
            }));
            let io = Rc::new(Io::default());

            let stream = io.open::<Tty>(Box::new(Self {
                failure,
                effects: Rc::clone(&effects),
            }));
            let restore = TtyRestore::new(
                fixture.state(),
                io.port(stream.reference()),
                RestorePlan::new(saved, None, vec![b"restore-control".to_vec()]),
            );

            (restore, stream, effects)
        }
    }

    fn assert_early_return_left_output_and_blocking_untouched(effects: &RestoreEffects) {
        assert_eq!(effects.mode, BlockingMode::Nonblocking, "early return reached blocking restore");
        assert!(
            effects
                .writes
                .is_empty(),
            "early return wrote restore controls"
        );
    }

    mod restore_variables {
        use soma_test_harness::local_runtime as task;

        use super::*;
        use crate::term::{TermCaps, TtyCode};

        /// A restore plan whose CSR reads and writes uppercase variables through real capability expansion.
        fn variable_restore(fixture: &TtyFixture) -> (TtyRestore, OwnedFd, Handle<Tty>) {
            let (mut restore, master, _descriptor, stream) = restore_fixture(fixture);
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
        async fn assert_restored_bytes(restore: TtyRestore, master: &OwnedFd, expected: &[u8]) {
            restore
                .run()
                .await;

            let output = timeout(Duration::from_secs(2), async {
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
        #[test]
        fn restore_shares_live_role_variables() {
            local_runtime::run_local(|| async {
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
                assert_restored_bytes(restore, &master, b"91,0,-1").await;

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
            })
            .unwrap();
        }

        /// Given a restore created before shutdown, when the role disappears, then CSR retains its saved variables.
        #[test]
        fn restore_keeps_variables_after_role_shutdown() {
            local_runtime::run_local(|| async {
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
                assert_restored_bytes(restore, &master, b"41,0,-1").await;
            })
            .unwrap();
        }
    }

    /// Given a restore plan, when applied to a PTY, then CSR precedes byte-exact controls and blocking is restored.
    #[test]
    fn successful_restore_keeps_control_order_bytes_and_saved_termios() {
        local_runtime::run_local(|| async {
            // Given
            let fixture = TtyFixture::new();
            let (mut restore, master, descriptor, _stream) = restore_fixture(&fixture);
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
                .run()
                .await;

            // Then
            // Each control is its own write to the slave, and the PTY may hand them to the
            // nonblocking master in pieces; collect until the expected bytes or a deadline.
            let expected = b"csr(0,-1)first\0second\xff";
            let mut output = Vec::new();
            let deadline = time::Instant::now() + Duration::from_secs(2);

            while output.len() < expected.len() && time::Instant::now() < deadline {
                let mut bytes = [0; 64];
                match read(master.as_fd(), &mut bytes) {
                    Ok(length) => output.extend_from_slice(&bytes[..length]),
                    Err(Errno::AGAIN) => thread::sleep(Duration::from_millis(1)),
                    Err(error) => panic!("restore output: {error}"),
                }
            }

            assert_eq!(output, expected);
            assert_eq!(format!("{:?}", tcgetattr(&descriptor).unwrap()), format!("{saved_termios:?}"));
            assert!(
                !fcntl_getfl(&descriptor)
                    .unwrap()
                    .contains(OFlags::NONBLOCK)
            );
        })
        .unwrap();
    }

    /// Given saved settings and a changed live terminal, when restored, then modes and control codes revert exactly.
    #[test]
    fn saved_settings_replace_changed_modes_and_control_codes() {
        local_runtime::run_local(|| async {
            // Given
            let fixture = TtyFixture::new();
            let (restore, _master, descriptor, _stream) = restore_fixture(&fixture);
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
                .apply_termios(&changed)
                .unwrap()
                .unwrap();
            let altered = tcgetattr(&descriptor).unwrap();
            assert_ne!(format!("{altered:?}"), format!("{saved:?}"), "fixture did not change terminal settings");

            // When
            restore
                .run()
                .await;

            // Then
            let restored = tcgetattr(&descriptor).unwrap();
            assert_eq!(format!("{restored:?}"), format!("{saved:?}"), "saved termios was not restored");
        })
        .unwrap();
    }

    #[test]
    fn winsize_failure_returns_before_termios_controls_and_blocking() {
        local_runtime::run_local(|| async {
            let fixture = TtyFixture::new();
            let (restore, _stream, effects) = FailingRestoreStream::open(&fixture, RestoreFailure::Size);

            restore
                .run()
                .await;

            let effects = effects.borrow();
            assert_eq!(effects.termios_attempts, 0, "winsize failure must skip tcsetattr");
            assert_early_return_left_output_and_blocking_untouched(&effects);
        })
        .unwrap();
    }

    #[test]
    fn tcsetattr_failure_returns_before_controls_and_blocking() {
        local_runtime::run_local(|| async {
            let fixture = TtyFixture::new();
            let (restore, _stream, effects) = FailingRestoreStream::open(&fixture, RestoreFailure::Termios);

            restore
                .run()
                .await;

            let effects = effects.borrow();
            assert_eq!(effects.termios_attempts, 1);
            assert_early_return_left_output_and_blocking_untouched(&effects);
        })
        .unwrap();
    }
}
