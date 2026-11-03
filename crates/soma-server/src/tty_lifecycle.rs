use soma_client::client_view::ClientView;
use soma_id::model_key::ClientKey;
use soma_tty::client_tty::tty_native::{TtyStart, TtyStop};

use super::server_borrow::ServerBorrow;
use crate::{client_appearance, client_terminal};

/// What one client's terminal step completed this turn, for the client loop to report to the client process.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TtyDriveOutcome {
    /// No suspend or close completed.
    None,
    /// The terminal is restored and kept for a later start.
    Suspended,
    /// The terminal is restored, released and closed.
    Closed {
        /// Whether the client must be told its terminal closed (`MSG_EXITED`).
        notify_peer: bool,
    },
}

/// One client's terminal lifecycle as the server drives it each turn: tmux `tty_start_tty()`, then the completion
/// of `tty_stop_tty()` and `tty_close()`. The tasks each state needs start in the role's TTY pass.
pub(crate) struct TtyLifecycle<'a> {
    server: ServerBorrow<'a>,
    key: ClientKey,
}

impl<'a> TtyLifecycle<'a> {
    pub(crate) fn new(server: ServerBorrow<'a>, key: ClientKey) -> Self {
        Self {
            server,
            key,
        }
    }

    /// Starts a requested terminal, then advances a requested stop. A failed start ends the step; the close it
    /// requested runs on the next one.
    pub(crate) fn drive(&self) -> TtyDriveOutcome {
        let client = self.client();
        // Step 1: start before stop, so a start and a stop requested in one turn both take effect in order.
        match client.update(|client| {
            client
                .tty_mut()
                .start_stream()
        }) {
            TtyStart::Started => self.started(),
            TtyStart::Failed => return TtyDriveOutcome::None,
            TtyStart::NotRequested => {}
        }
        // Step 2: a stop completes only once the terminal is restored.
        match client.update(|client| {
            client
                .tty_mut()
                .advance_stop()
        }) {
            None => TtyDriveOutcome::None,
            Some(TtyStop::Suspend) => TtyDriveOutcome::Suspended,
            Some(TtyStop::Close) => self.closed(),
        }
    }

    fn client(&self) -> ClientView<'a> {
        ClientView::new(
            self.server
                .clients(),
            self.key,
        )
    }

    /// The started terminal's raw mode and startup output, then its theme colours.
    fn started(&self) {
        client_terminal::start(self.server, self.key);
        client_appearance::update_theme_colours(
            self.server
                .formats(),
            self.key,
        );
    }

    /// Final cleanup of a closed terminal: forget the descriptor alias, retire timers and capabilities, then close
    /// the stream and clear keys and buffers.
    fn closed(&self) -> TtyDriveOutcome {
        let clients = self
            .server
            .clients();
        let timers = clients.tty_timers();
        let client = self.client();
        let (notify_peer, term) = client.update(|client| {
            client.forget_fd();
            let tty = client.tty_mut();
            (tty.take_close_notification(), tty.take_close_term(timers))
        });
        if let Some(term) = term {
            term.release(clients.tty());
        }
        client.update(|client| {
            client
                .tty_mut()
                .finish_close()
        });
        TtyDriveOutcome::Closed {
            notify_peer,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::fd::{AsFd, OwnedFd, RawFd};
    use std::time::Duration;

    use bstr::BString;
    use rustix::io::{Errno, read};
    use soma_client::client_flags::ClientFlags;
    use soma_platform::pty::open_pty;
    use soma_runtime::terminal;
    use soma_test_harness::local_runtime as task;
    use soma_test_harness::local_runtime::{run_local, timeout};
    use soma_tty::client_tty::tty::TtyFlags;
    use soma_tty::client_tty::tty_native::{TtyNativeLifecycle, TtyTaskRequest};
    use soma_tty::driver::tty_restore::TtyRestore;
    use soma_tty::term_id::TermId;
    use soma_turn::scheduler::{Phase, Scheduler};
    use soma_turn::scope::Scope;

    use super::*;
    use crate::client_terminal::create_term;
    use crate::test_fixtures as S;

    /// The phase the test's role TTY pass runs restore tasks in.
    const TTY: Phase = Phase::new(0);

    /// A client identified with a PTY slave as its terminal, opened and started; returns the master end.
    fn started_terminal() -> (S::ServerFixture, ClientKey, OwnedFd) {
        let fixture = S::ServerFixture::new();
        S::install_non_command_defaults(
            fixture
                .borrow()
                .mux()
                .globals(),
        );
        // EXIT keeps identify from loading the user's configuration.
        let key = fixture
            .ui()
            .client_with(b"tty-lifecycle", ClientFlags::EXIT, None);
        let (master, slave) = open_pty(None, None)
            .unwrap()
            .into_parts();
        terminal::set_nonblocking(master.as_fd(), /* enabled */ true).unwrap();
        fixture.identify_terminal(key, slave);
        let term = create_term(
            fixture.borrow(),
            key,
            b"lifecycle",
            &[BString::from(b"clear=clear"), BString::from(b"cup=cursor")],
        )
        .unwrap();
        fixture
            .borrow()
            .clients()
            .with_clients_mut(|clients| {
                let tty = clients
                    .client_mut(key)
                    .unwrap()
                    .tty_mut();
                tty.install_term(term);
                tty.insert_flags(TtyFlags::OPENED);
                tty.request_start();
            });
        assert_eq!(TtyLifecycle::new(fixture.borrow(), key).drive(), TtyDriveOutcome::None);
        fixture
            .borrow()
            .clients()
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
        (fixture, key, master)
    }

    /// A stop in progress keeps the descriptor alias, the registered capabilities and the open state.
    fn assert_retained(server: ServerBorrow<'_>, key: ClientKey, fd: RawFd, term: TermId) {
        assert_eq!(
            server
                .clients()
                .tty()
                .terms_newest_first(),
            [term]
        );
        server
            .clients()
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

    /// Starts the restore task the stopped terminal asks for, as the role's TTY pass does.
    fn start_restore(server: ServerBorrow<'_>, key: ClientKey, scheduler: &Scheduler) {
        let clients = server.clients();
        let request = clients.with_clients_mut(|clients| {
            clients
                .client_mut(key)
                .unwrap()
                .tty_mut()
                .native_mut()
                .take_task_request()
        });
        let Some(TtyTaskRequest::Restore(port, plan)) = request else {
            panic!("a stopping terminal asked for no restore task");
        };
        let mut tasks = Scope::default();
        scheduler
            .spawner()
            .spawn(&mut tasks, "tty-restore", TTY, TtyRestore::new(clients.tty(), port, plan).run());
        clients.with_clients_mut(|clients| {
            clients
                .client_mut(key)
                .unwrap()
                .tty_mut()
                .native_mut()
                .adopt_tasks(tasks)
        });
    }

    /// Reads what restoration wrote to the terminal.
    async fn restored_bytes(master: &OwnedFd, length: usize) -> Vec<u8> {
        timeout(Duration::from_secs(2), async {
            let mut restored = Vec::new();
            while restored.len() < length {
                let mut bytes = [0; 32];
                match read(master.as_fd(), &mut bytes) {
                    Ok(0) => panic!("restore PTY closed before controls arrived"),
                    Ok(length) => restored.extend_from_slice(&bytes[..length]),
                    Err(Errno::AGAIN) => task::yield_now().await,
                    Err(error) => panic!("restore PTY read: {error}"),
                }
            }
            restored
        })
        .await
        .unwrap()
    }

    /// tmux `tty_close()` restores before freeing: the descriptor and capabilities are released, and the client told,
    /// only once the restore task has finished.
    #[test]
    fn close_waits_for_restore_before_releasing_owners() {
        assert_stop(TtyStop::Close);
    }

    /// tmux `tty_stop_tty()` restores without `tty_close()`'s release: a suspended terminal keeps its descriptor and
    /// capabilities, and a later close releases them without restoring again.
    #[test]
    fn suspend_keeps_term_and_fd_after_restore() {
        assert_stop(TtyStop::Suspend);
    }

    fn assert_stop(intent: TtyStop) {
        run_local(|| async {
            // Given: a started terminal asked to stop.
            let (core, key, master) = started_terminal();
            let mut scheduler = Scheduler::new(1);
            let clients = core
                .borrow()
                .clients();
            let (fd, term) = clients.with_clients_mut(|registry| {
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
                let variables = clients
                    .tty()
                    .tparm_variables();
                match intent {
                    TtyStop::Close => tty.request_close(clients.tty_timers(), variables, false, false, true),
                    TtyStop::Suspend => tty.stop(clients.tty_timers(), variables, false, false),
                }
                (fd, term)
            });
            let lifecycle = TtyLifecycle::new(core.borrow(), key);

            // When: the stop is driven before and while the restore task runs.
            assert_eq!(lifecycle.drive(), TtyDriveOutcome::None, "a stop completed before restoring");
            assert_retained(core.borrow(), key, fd, term);
            start_restore(core.borrow(), key, &scheduler);
            assert_eq!(lifecycle.drive(), TtyDriveOutcome::None, "a stop completed while restoring");
            assert_retained(core.borrow(), key, fd, term);
            scheduler.begin_turn();
            scheduler.drain(TTY, 1);
            assert_eq!(restored_bytes(&master, b"clear".len()).await, b"clear");

            // Then
            let outcome = lifecycle.drive();
            if intent == TtyStop::Suspend {
                assert_eq!(outcome, TtyDriveOutcome::Suspended);
                assert_retained(core.borrow(), key, fd, term);
                clients.with_clients_mut(|registry| {
                    let tty = registry
                        .client_mut(key)
                        .unwrap()
                        .tty_mut();
                    assert!(
                        !tty.flags()
                            .contains(TtyFlags::STARTED)
                    );
                    assert_eq!(
                        tty.native()
                            .lifecycle(),
                        TtyNativeLifecycle::Suspended
                    );
                    tty.request_close(
                        clients.tty_timers(),
                        clients
                            .tty()
                            .tparm_variables(),
                        false,
                        false,
                        true,
                    );
                });
                assert_eq!(
                    lifecycle.drive(),
                    TtyDriveOutcome::Closed {
                        notify_peer: true
                    },
                    "closing a suspended terminal restored it again"
                );
            } else {
                assert_eq!(
                    outcome,
                    TtyDriveOutcome::Closed {
                        notify_peer: true
                    }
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
                let tty = client.tty_mut();
                assert!(!tty.has_term());
                assert!(
                    !tty.flags()
                        .contains(TtyFlags::OPENED)
                );
                assert!(!tty.take_close_notification());
            });
            assert_eq!(lifecycle.drive(), TtyDriveOutcome::None, "the close was reported twice");
            assert_eq!(read(master.as_fd(), &mut [0; 1]), Err(Errno::IO), "the PTY slave stayed open");
        })
        .unwrap();
    }
}
