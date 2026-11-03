//! The server's client terminals: per started terminal one read/write loop, a reader and a writer, and per stopping
//! terminal one restore task, all in the TTY phase.
//!
//! Upstream services a terminal through `tty_read_callback()` and `tty_write_callback()`; here the reader hands
//! each read to the key decoder and the writer follows write progress, while the rules stay with the client and its
//! terminal. The server's terminal step (`soma-server`'s `TtyLifecycle`) decides which tasks a terminal needs; the
//! pass here starts them.

use std::sync::{Arc, Weak};

use soma_client::key_event::from_terminal;
use soma_id::model_key::ClientKey;
use soma_interaction::key_dispatch::server_client_handle_key;
use soma_resource::kind::Tty;
use soma_resource::port::{Port, Read};
use soma_server::client_loss::server_client_lost;
use soma_tty::client_tty::tty_command_context::TtyOutputCommand;
use soma_tty::client_tty::tty_native::TtyTaskRequest;
use soma_tty::driver::tty_restore::TtyRestore;
use soma_turn::scope::Scope;

use crate::core::CoreState;
use crate::phases::TTY;

/// One terminal as its reader and writer see it; they hold the role root weakly so the terminal's task scope never
/// keeps the root alive.
pub(crate) struct TtySession {
    root: Weak<CoreState>,
    key: ClientKey,
}

impl TtySession {
    /// Starts the tasks each active client's terminal asks for: the read/write loop, reader and writer of a started
    /// terminal, or the restore task of a stopping one. The terminal owns them from then on.
    pub(crate) fn start_all(root: &Arc<CoreState>) {
        let spawner = root.spawner();
        let clients = root.client_borrow();
        for key in clients.with_clients(|registry| registry.client_keys()) {
            let request = clients.with_clients_mut(|registry| {
                registry
                    .client_mut(key)?
                    .tty_mut()
                    .native_mut()
                    .take_task_request()
            });
            let Some(request) = request else {
                continue;
            };
            let mut tasks = Scope::default();
            match request {
                TtyTaskRequest::Serve(port) => {
                    spawner.spawn_io_loop(
                        &mut tasks,
                        "tty-io",
                        TTY,
                        port.clone()
                            .io_loop(),
                    );
                    let reader = Self::new(root, key);
                    spawner.spawn(&mut tasks, "tty-read", TTY, reader.run_reader(port.clone()));
                    let writer = Self::new(root, key);
                    spawner.spawn(&mut tasks, "tty-write", TTY, writer.run_writer(port));
                }
                TtyTaskRequest::Restore(port, plan) => {
                    let restore = TtyRestore::new(clients.tty(), port, plan);
                    spawner.spawn(&mut tasks, "tty-restore", TTY, restore.run());
                }
            }
            clients.with_clients_mut(|registry| {
                if let Some(client) = registry.client_mut(key) {
                    client
                        .tty_mut()
                        .native_mut()
                        .adopt_tasks(tasks);
                }
            });
        }
    }

    /// Decodes and handles one key from the client's undecoded terminal input; false when no complete key is left.
    /// All input borrows end before the key is handled.
    pub(crate) fn next_key(core: &CoreState, client: ClientKey) -> bool {
        let Some(step) = core
            .server_borrow()
            .with_terminal_input(client, |input| input.prepare())
        else {
            return false;
        };
        let (event, drain) = step.into_parts();
        if let Some(event) = event {
            let _ = server_client_handle_key(core.command_borrow(), client, from_terminal(event), None);
        }
        core.server_borrow()
            .with_terminal_input(client, |input| input.finish(drain));
        true
    }

    fn new(root: &Arc<CoreState>, key: ClientKey) -> Self {
        Self {
            root: Arc::downgrade(root),
            key,
        }
    }

    /// tmux `tty_read_callback()`: each read's bytes move to the terminal's key input, which is decoded until no
    /// complete key is left. EOF or a read failure loses the client unless its terminal is already stopping.
    async fn run_reader(self, port: Port<Tty>) {
        loop {
            let read = port
                .read()
                .await;
            let Some(core) = self
                .root
                .upgrade()
            else {
                return;
            };
            if !matches!(read, Ok(Read::Data(_))) {
                self.lost(&core);
                return;
            }
            if !self.feed_input(&core, &port) {
                return;
            }
            while Self::next_key(&core, self.key) {}
        }
    }

    /// tmux `tty_write_callback()`: each write credits the last redraw's charge; a write when none was charged
    /// checks whether the terminal fell behind, blocking its output if so. A write failure ends the stream, which the
    /// reader reports.
    async fn run_writer(self, port: Port<Tty>) {
        loop {
            let Ok(bytes) = port
                .written()
                .await
            else {
                return;
            };
            let Some(core) = self
                .root
                .upgrade()
            else {
                return;
            };
            let check_block = core
                .client_borrow()
                .with_clients_mut(|registry| {
                    registry
                        .client_mut(self.key)
                        .map(|client| client.acknowledge_redraw(bytes))
                });
            match check_block {
                Some(true) => {
                    core.client_borrow()
                        .output()
                        .send(self.key, TtyOutputCommand::Block);
                }
                Some(false) => {}
                None => return,
            }
        }
    }

    /// Moves the stream's retained input to the client's terminal; false once the client is gone.
    fn feed_input(&self, core: &CoreState, port: &Port<Tty>) -> bool {
        let fed = port.with_unread(port.start(), |input| {
            core.client_borrow()
                .with_clients_mut(|registry| {
                    let client = registry.client_mut(self.key)?;
                    client
                        .tty_mut()
                        .feed_input(input);
                    Some(())
                })
        });
        port.consume(port.end());
        port.release_consumed_input();
        fed.is_some()
    }

    /// The terminal stream ended: unless a stop already asked for it, the client is lost (tmux's read callback
    /// calling `server_client_lost()`).
    fn lost(&self, core: &CoreState) {
        let stopping = core
            .client_borrow()
            .with_clients(|registry| {
                registry
                    .client(self.key)
                    .map(|client| {
                        client
                            .tty()
                            .native()
                            .stop_intent()
                            .is_some()
                    })
            });
        if stopping == Some(false) {
            server_client_lost(core.server_borrow(), self.key);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{ErrorKind, Read as _, Write as _};
    use std::os::unix::net::UnixStream;
    use std::rc::Rc;
    use std::time::Duration;

    use soma_client::client_flags::ClientFlags;
    use soma_resource::io::Io;
    use soma_resource::stream::BlockingMode;
    use soma_runtime::runtime_startup;
    use soma_runtime::stream::tty_stream::TtyStream;
    use soma_slots::slot_map::SlotMap;
    use soma_tty::client_tty::tty_native::TtyStart;
    use tokio::task::LocalSet;
    use tokio::{task, time};

    use super::*;
    use crate::core::test_support;
    use crate::driver::RoleDriver;
    use crate::test_fixtures::clients::register_test_client_with_flags;

    /// A session whose role is gone; its key comes from a throwaway map, since no step may reach a client.
    fn orphaned_session() -> TtySession {
        TtySession {
            root: Weak::new(),
            key: SlotMap::<ClientKey, ()>::new().insert(()),
        }
    }

    /// Without its role root, a reader and a writer end at their next step instead of keeping the terminal's task
    /// scope waiting.
    #[test]
    fn sessions_end_at_their_next_step_once_the_role_root_is_gone() {
        let runtime = runtime_startup::build_current_thread().unwrap();
        let local = LocalSet::new();
        runtime.block_on(local.run_until(async {
            // Given: a terminal stream served by its I/O loop.
            let (local_end, mut remote) = UnixStream::pair().unwrap();
            let io = Rc::new(Io::default());
            let handle = io.open::<Tty>(Box::new(TtyStream::new(local_end.into()).unwrap()));
            io.port(handle.reference())
                .set_blocking_mode(BlockingMode::Nonblocking)
                .unwrap()
                .unwrap();
            let port = io.port(handle.reference());
            let io_loop = task::spawn_local(
                port.clone()
                    .io_loop(),
            );

            // When: a read completes for the reader, and a write makes progress for the writer.
            remote
                .write_all(b"x")
                .unwrap();
            let read = time::timeout(Duration::from_secs(2), orphaned_session().run_reader(port.clone())).await;
            port.write(b"y");
            let written = time::timeout(Duration::from_secs(2), orphaned_session().run_writer(port)).await;

            // Then
            assert!(read.is_ok(), "the reader kept waiting without its root");
            assert!(written.is_ok(), "the writer kept waiting without its root");
            drop(handle);
            io_loop
                .await
                .unwrap();
        }));
    }

    /// tmux's write callback: a started terminal's tasks write its output, and the write credits the redraw that
    /// queued it; the terminal asks for its tasks only once.
    #[test]
    fn a_started_terminal_writes_its_output_and_the_writer_credits_the_redraw() {
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let local = LocalSet::new();
        let _local = local.enter();
        let owner = test_support::test_core();
        let core = owner.shared_state();
        let mut driver = RoleDriver::start(owner).unwrap();
        let key = register_test_client_with_flags(&core, b"tty-session", ClientFlags::TERMINAL);

        // Given: a started terminal on one end of a socket pair, with a charged redraw queued.
        let (terminal, mut peer) = UnixStream::pair().unwrap();
        peer.set_nonblocking(true)
            .unwrap();
        let stream = core
            .mux_borrow()
            .streams()
            .io()
            .open::<Tty>(Box::new(TtyStream::new(terminal.into()).unwrap()));
        let clients = core.client_borrow();
        clients.with_clients_mut(|registry| {
            let tty = registry
                .client_mut(key)
                .unwrap()
                .tty_mut();
            tty.native_mut()
                .register(stream);
            tty.request_start();
            assert_eq!(tty.start_stream(), TtyStart::Started);
        });
        clients
            .output()
            .send(key, TtyOutputCommand::Bytes(b"draw"));
        clients.with_clients_mut(|registry| {
            let client = registry
                .client_mut(key)
                .unwrap();
            assert_eq!(client.finish_redraw(), 4, "the redraw charged nothing");
            client
                .tty_mut()
                .submit_output();
        });

        // When
        TtySession::start_all(&core);
        let request = clients.with_clients_mut(|registry| {
            registry
                .client_mut(key)
                .unwrap()
                .tty_mut()
                .native_mut()
                .take_task_request()
                .is_some()
        });
        assert!(!request, "a served terminal asked for its tasks again");
        let mut received = Vec::new();
        runtime
            .block_on(local.run_until(time::timeout(Duration::from_secs(2), async {
                while received.len() < 4 {
                    driver
                        .process_turn()
                        .await
                        .unwrap();
                    driver.drain_phase(TTY);
                    let mut bytes = [0; 16];
                    match peer.read(&mut bytes) {
                        Ok(read) => received.extend_from_slice(&bytes[..read]),
                        Err(error) if error.kind() == ErrorKind::WouldBlock => {}
                        Err(error) => panic!("terminal peer read: {error}"),
                    }
                }
            })))
            .expect("the terminal's output never arrived");

        // Then
        assert_eq!(received, b"draw");
        let charge_cleared = clients.with_clients_mut(|registry| {
            registry
                .client_mut(key)
                .unwrap()
                .acknowledge_redraw(0)
        });
        assert!(charge_cleared, "the writer did not credit the redraw");
    }
}
