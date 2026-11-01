use bstr::{BStr, BString};
use soma_config::key_bindings::key_table_ref::KeyTableRef;
use soma_config::options::option_owner::OptionOwner;
use soma_kernel::client_flags::ClientFlags;
use soma_kernel::environment::environment::Environment;
use soma_kernel::error::Error;
use soma_kernel::model_key::{ClientKey, ClientPin, SessionKey};
use soma_kernel::target::ResolvedTarget;
use soma_mux::target_navigator::SessionChoice;
use soma_platform::defaults::PATH_BSHELL;
use soma_platform::log::log_bytes::LogBytes;
use soma_platform::shell::checkshell;
use soma_queue::queue_item_batch::cmdq_get_error;
use soma_text::c_string::c_string_bytes;
use soma_tmux_ipc::message;
use soma_tmux_ipc::outgoing::Outgoing;

use super::client::Client;
use super::client_borrow::ClientBorrow;
use super::client_keys::ClientKeys;
use super::client_targets::ClientTargets;

/// A peer frame was not queued; the caller decides whether to report or ignore the rejection.
#[derive(Debug)]
pub struct ClientSendFailed;

/// Short state access by client identity; closures may only inspect or commit fields, never re-enter.
pub struct ClientView<'a> {
    core: ClientBorrow<'a>,
    key: ClientKey,
}

/// Removes the listed owner, resets its live users, then releases it outside all registry borrows.
/// Single-key removal deliberately does not use this whole-table policy.
pub fn remove_key_table(core: ClientBorrow<'_>, name: &[u8]) {
    let Some(removed) = core
        .bindings()
        .take_table(name)
    else {
        return;
    };
    ClientView::reset_key_table_users(core, removed.lease());
    removed.release();
}

/// Port of `server_client_get_cwd()`: resolves raw cwd bytes in priority order:
/// the configuration client while loading, an unattached client's cwd, the
/// explicit session, the client's attached session, home, then `/`.
/// Missing/stale keys fall through; this performs no filesystem lookup.
pub fn server_client_get_cwd(
    core: ClientBorrow<'_>,
    client: Option<ClientKey>,
    session: Option<SessionKey>,
) -> BString {
    if !core
        .config()
        .is_finished()
        && let Some(cfg_client) = core
            .mux()
            .globals()
            .cfg_client()
    {
        let cwd = core.with_clients(|clients| {
            let client = clients.client(cfg_client)?;
            client
                .cwd()
                .map(BString::from)
        });
        if let Some(cwd) = cwd {
            return cwd;
        }
    }
    let cwd = core.with_registry_and_clients(|models, clients| {
        let client = client.and_then(|key| clients.client(key));
        if let Some(client) = client
            && client
                .session_key()
                .is_none()
            && let Some(cwd) = client.cwd()
        {
            return Some(BString::from(cwd));
        }
        if let Some(session) = session.and_then(|key| models.session(key))
            && let Some(cwd) = session.cwd()
        {
            return Some(BString::from(cwd));
        }
        let session = clients.client_session(models, client?.key()?);
        session?
            .cwd()
            .map(BString::from)
    });
    if let Some(cwd) = cwd {
        return cwd;
    }
    core.home()
        .get()
        .unwrap_or_else(|| BString::from(b"/"))
}

impl<'a> ClientView<'a> {
    /// Copies the live data segments without retaining a registry borrow.
    pub(crate) fn core(&self) -> ClientBorrow<'a> {
        self.core
    }

    /// Returns the client identity addressed by this view.
    pub(crate) fn key(&self) -> ClientKey {
        self.key
    }

    /// Binds a client identity to live data segments without retaining a client borrow.
    pub fn new(core: ClientBorrow<'a>, key: ClientKey) -> Self {
        Self {
            core,
            key,
        }
    }

    /// Retains client storage through a reentrant or deferred operation.
    pub fn retain(&self) {
        self.core
            .with_clients_mut(|clients| clients.pin_client(self.key))
            .unwrap_or_else(|_| soma_platform::fatalx!("failed to pin client"));
    }

    /// Releases a storage pin and queues reclamation only when the final owner has gone.
    pub fn release(&self) {
        self.release_client(self.key);
    }

    /// Consumes an explicitly owned pin, preserving the same reclamation boundary as `release`.
    pub fn release_pin(&self, pin: ClientPin) {
        self.core
            .pins()
            .release(pin);
    }

    /// Keeps logging, unpinning and deferred reclamation identical for both pin representations.
    fn release_client(&self, key: ClientKey) {
        self.release_pin(ClientPin::new(key));
    }

    /// Marks an open terminal dead before the server requests its close barrier.
    pub fn prepare_loss(&self) -> bool {
        self.update(|client| {
            let open = client
                .flags()
                .contains(ClientFlags::TERMINAL)
                && !client
                    .tty()
                    .native()
                    .is_closed();
            if open {
                client.mark_dead();
            }
            open
        })
    }

    /// Admits teardown once before any callback can re-enter the loss use case.
    pub fn begin_teardown(&self) -> bool {
        self.update(|client| {
            if client.teardown_started() {
                return false;
            }
            client
                .peer_identity_mut()
                .set_teardown_started();
            client.mark_dead();
            true
        })
    }

    /// Clears terminal identity after control/TTY stop has been requested.
    pub fn clear_loss_terminal(&self) {
        self.update(|client| {
            client
                .terminal_mut()
                .clear_ttyname();
            client
                .clipboard_panes_mut()
                .clear();
            client
                .terminal_mut()
                .clear_identity();
        });
    }

    /// Clears the environment, then removes and closes the live sender; the driver retires the socket at its next
    /// re-entry boundary. Loss step of `server_client_lost()`.
    ///
    /// # Panics
    /// Panics if the client has already lost its sender.
    pub fn close_loss_peer(&self) {
        let peer = self.update(|client| {
            client.set_environ(Environment::default());
            client
                .peer_identity_mut()
                .take_peer()
                .expect("live client is missing its peer")
        });
        peer.close();
    }

    /// Releases a client with no control barrier after closing its identified descriptors.
    pub fn release_loss_owner(&self) {
        self.update(|client| {
            client
                .identified()
                .replace_stdin(None);
            client
                .identified()
                .replace_stdout(None);
        });
        self.release();
    }

    /// Sends the detach command with the session's shell, preserving the two NUL-terminated wire strings.
    /// Port of `server_client_exec()`. Empty commands/missing clients are
    /// ignored; this queues MSG_EXEC and leaves actual execution to the peer role.
    pub fn exec(&self, command: &[u8]) {
        let command = c_string_bytes(command);
        if command.is_empty() {
            return;
        }
        let (session, peer) = {
            self.core
                .clients()
                .assert_registry_unborrowed();
            let clients = self
                .core
                .clients()
                .registry()
                .borrow();
            let Some(client) = clients.client(self.key) else {
                return;
            };
            (client.session_key(), client.peer_sender())
        };
        let owner = session.map_or(OptionOwner::GlobalSession, OptionOwner::Session);
        let mut shell = self
            .core
            .options()
            .at(owner)
            .string(b"default-shell");
        if !checkshell(&shell) {
            shell = BString::from(PATH_BSHELL.as_bytes());
        }
        let outgoing = message::lifecycle::Exec {
            command,
            shell: &shell,
        }
        .encode();
        if let Some(peer) = peer {
            let _ = peer.send(&outgoing, None);
        }
    }

    /// Resolves the session's default byte name; unattached clients and empty names use root.
    /// Port of `server_client_get_key_table()`; does not create or activate a table.
    pub fn default_key_table(&self) -> BString {
        let Some(session) = self.read(Client::session_key) else {
            return BString::from("root");
        };
        let name = self
            .core
            .options()
            .at(OptionOwner::Session(session))
            .string(b"key-table");
        if name.is_empty() { BString::from("root") } else { name }
    }

    /// Queues a command failure before requesting this client's exit.
    pub fn queue_command_error(&self, error: Error) {
        self.core
            .admission()
            .append(Some(self.key), cmdq_get_error(error));
        self.update(Client::request_exit);
    }

    /// Selects a named key table or resolves this client's session default before committing it.
    /// Port of `server_client_set_key_table()`: refreshes the table timestamp
    /// and releases the prior counted reference after acquiring the new one.
    pub fn set_key_table(&self, name: Option<&[u8]>) {
        let name = match name {
            Some(name) => BString::from(name),
            None => self.default_key_table(),
        };
        let table = ClientKeys::activate_table(
            self.core
                .bindings(),
            &name,
        );
        let previous = self.update(|client| client.set_key_table(table));
        if let Some(previous) = previous {
            previous.release();
        }
    }

    /// Returns active clients still using the removed table to their default after each lease recheck.
    /// The caller retains the removed table through the snapshot and all client updates.
    pub(crate) fn reset_key_table_users(core: ClientBorrow<'_>, table: &KeyTableRef) {
        let identity = table.identity();
        let clients = core.with_clients(|clients| clients.client_keys());
        for key in clients {
            let uses_table = core.with_clients(|clients| {
                clients
                    .client(key)
                    .and_then(|client| client.key_table())
                    .is_some_and(|client_table| {
                        client_table
                            .identity()
                            .ptr_eq(&identity)
                    })
            });
            if uses_table {
                ClientView::new(core, key).set_key_table(None);
            }
        }
    }

    /// Resolves the client's event target at the caller's preparation point, without acquiring payload pins.
    pub fn notification_target(&self) -> ResolvedTarget {
        let core = self.core;
        core.mux()
            .with_registry_and_pane_process(|models, processes| {
                core.with_clients(|clients| {
                    ClientTargets::new(models, processes, clients)
                        .client_target(Some(self.key), SessionChoice::MostRecent)
                })
            })
            .unwrap_or(ResolvedTarget::EMPTY)
    }

    /// A nonempty TMUX environment value is nested only when this client's tty matches a live pane.
    /// Port of `server_client_check_nested()`, comparing raw terminal-name bytes.
    pub fn is_nested(&self) -> bool {
        self.core
            .mux()
            .with_registry_and_pane_process(|models, processes| {
                self.core
                    .with_clients(|clients| {
                        let client = clients
                            .client(self.key)
                            .expect("nested-check client disappeared");
                        let Some(entry) = client
                            .environ()
                            .find(b"TMUX")
                        else {
                            return false;
                        };
                        let Some(value) = entry.value() else { return false };
                        if value.is_empty() {
                            return false;
                        }
                        models
                            .pane_keys()
                            .any(|key| {
                                models
                                    .pane(key)
                                    .expect("indexed pane disappeared");
                                let tty = processes
                                    .get(key)
                                    .map(|record| {
                                        record
                                            .process()
                                            .tty()
                                    })
                                    .unwrap_or(BStr::new(b""));
                                tty == client.tty_name()
                            })
                    })
            })
    }

    /// Commits named flags and reports whether control cursors need resetting before MSG_FLAGS.
    /// An established read-only flag cannot be cleared; unknown names are ignored.
    pub fn commit_flags(&self, flags: &[u8]) -> (u64, bool) {
        self.update(|client| {
            let mut reset_offsets = false;
            for entry in flags.split(|byte| *byte == b',') {
                let (remove, name) = match entry.strip_prefix(b"!") {
                    Some(name) => (true, name),
                    None => (false, entry),
                };
                let mut flag = if client
                    .flags()
                    .contains(ClientFlags::CONTROL)
                {
                    client.control_flag(name)
                } else {
                    ClientFlags::empty()
                };
                match name {
                    b"read-only" => flag = ClientFlags::READ_ONLY,
                    b"ignore-size" => flag = ClientFlags::IGNORE_SIZE,
                    b"no-detach-on-destroy" => flag = ClientFlags::NO_DETACH_ON_DESTROY,
                    _ => {}
                }
                if flag.is_empty() {
                    continue;
                }
                soma_platform::log_debug!(
                    "client {} set flag {}",
                    LogBytes::new(client.name()),
                    LogBytes::new(name)
                );
                if remove {
                    if client
                        .flags()
                        .contains(ClientFlags::READ_ONLY)
                    {
                        flag.remove(ClientFlags::READ_ONLY);
                    }
                    client.apply_flags(ClientFlags::empty(), flag);
                } else {
                    client.apply_flags(flag, ClientFlags::empty());
                }
                if flag == ClientFlags::CONTROL_NO_OUTPUT {
                    reset_offsets = true;
                }
            }
            (
                client
                    .flags()
                    .bits(),
                reset_offsets,
            )
        })
    }

    /// Reads client state during a short registry borrow; the closure must not re-enter the registry.
    pub fn read<R>(&self, read: impl FnOnce(&Client) -> R) -> R {
        self.core
            .clients()
            .assert_registry_unborrowed();
        let clients = self
            .core
            .clients()
            .registry()
            .borrow();
        read(
            clients
                .client(self.key)
                .expect("registered client disappeared"),
        )
    }

    /// Commits client state during a short registry borrow; effects must run after the closure returns.
    pub fn update<R>(&self, update: impl FnOnce(&mut Client) -> R) -> R {
        let mut clients = self
            .core
            .clients()
            .registry()
            .borrow_mut();
        update(
            clients
                .client_mut(self.key)
                .expect("registered client disappeared"),
        )
    }

    /// Tells the client process that its command attached it (`MSG_READY`); a failed send is the caller's to ignore.
    pub fn send_ready(&self) -> Result<(), ClientSendFailed> {
        self.send(&message::lifecycle::Ready.encode())
    }

    /// Queues one encoded protocol message after the client borrow ends; failure remains the caller's decision.
    pub fn send(&self, message: &Outgoing) -> Result<(), ClientSendFailed> {
        let peer = self
            .read(Client::peer_sender)
            .ok_or(ClientSendFailed)?;
        peer.send(message, None)
            .map_err(|_| ClientSendFailed)
    }
}

#[cfg(test)]
mod tests {
    mod state_borrows {
        use std::panic::{AssertUnwindSafe, catch_unwind};

        use super::super::ClientView;
        use super::ClientFixture;

        #[test]
        fn shared_state_access_keeps_root_nested_read_assertions() {
            let fixture = ClientFixture::new();
            let key = fixture.client(b"control-ordering");
            let clients = fixture.borrow();
            clients.with_clients(|_| {
                let view = ClientView::new(clients, key);
                let root_read = catch_unwind(AssertUnwindSafe(|| clients.with_clients(|_| ())));
                let view_read = catch_unwind(AssertUnwindSafe(|| view.read(|_| ())));
                assert_eq!(root_read.is_err(), cfg!(debug_assertions));
                assert_eq!(view_read.is_err(), root_read.is_err());
            });
            ClientView::new(clients, key).update(|_| ());
        }

        #[test]
        fn exclusive_state_access_keeps_root_conflicts_and_drop_points() {
            let fixture = ClientFixture::new();
            let key = fixture.client(b"control-ordering");
            let client_pack = fixture.borrow();
            let view = ClientView::new(client_pack, key);
            client_pack.with_clients(|_| {
                let root_write = catch_unwind(AssertUnwindSafe(|| client_pack.with_clients_mut(|_| ())));
                let view_write = catch_unwind(AssertUnwindSafe(|| view.update(|_| ())));
                assert!(root_write.is_err());
                assert_eq!(view_write.is_err(), root_write.is_err());
            });
            let clients = client_pack.clients();
            view.update(|_| {
                assert!(
                    clients
                        .registry()
                        .try_borrow()
                        .is_err()
                );
            });
            client_pack.with_clients_mut(|_| ());
        }
    }

    use bstr::BString;
    use soma_kernel::client_flags::ClientFlags;

    use super::ClientView;
    use crate::client::Client;
    use crate::test_fixtures::ClientFixture;

    mod references {
        use soma_kernel::model_key::ClientKey;

        use super::{Client, ClientFixture, ClientFlags};

        /// A detached client with the active-list owner's initial pin and no I/O resources.
        fn retained_client(fixture: &ClientFixture) -> ClientKey {
            let clients = fixture.borrow();
            clients.with_clients_mut(|clients| {
                let key = clients.insert_client(Client::empty());
                let client = clients
                    .client_mut(key)
                    .expect("new client disappeared");
                client.set_registry_identity(
                    fixture
                        .borrow()
                        .root(),
                    key,
                );
                assert!(clients.detach_client(key), "new client was not active");
                key
            })
        }

        /// Given a joined control close barrier, when completed, then exactly its owner pin is released.
        #[test]
        fn control_close_releases_only_the_barrier_pin() {
            // Given
            let fixture = ClientFixture::new();
            let key = retained_client(&fixture);
            fixture
                .borrow()
                .with_clients_mut(|clients| {
                    clients
                        .pin_client(key)
                        .expect("extra pin failed");
                    let client = clients
                        .client_mut(key)
                        .expect("client disappeared");
                    client.apply_flags(ClientFlags::CONTROL | ClientFlags::DEAD, ClientFlags::empty());
                    client
                        .peer_identity_mut()
                        .set_teardown_started();
                });

            // When
            fixture
                .borrow()
                .pins()
                .release_closed_control(key);

            // Then
            assert_eq!(
                fixture
                    .borrow()
                    .with_clients(|clients| clients.client_pins(key)),
                Some(1)
            );
            assert_eq!(
                fixture
                    .mux()
                    .deferred_frees()
                    .turn_cutoff(64),
                0,
                "barrier release reclaimed a retained client"
            );
        }
    }

    mod peer_send {
        use soma_tmux_ipc::message;

        use super::{ClientFixture, ClientView};

        /// Given a registered client without a peer, when a frame is sent, then sending fails.
        #[test]
        fn missing_peer_refused() {
            // Given
            let fixture = ClientFixture::new();
            let client = fixture.client(b"no-peer");

            // When / Then
            assert!(
                ClientView::new(fixture.borrow(), client)
                    .send(&message::lifecycle::Ready.encode())
                    .is_err()
            );
        }
    }

    mod nesting {
        use soma_kernel::model_key::ClientKey;

        use super::{BString, ClientFixture, ClientView};
        use crate::client_borrow::ClientBorrow;
        use crate::client_messages::ClientIdentify;

        fn identify_environment(clients: ClientBorrow<'_>, key: ClientKey, entry: &[u8]) {
            let field = soma_tmux_ipc::message::identify::IdentifyEnviron::decode(entry).unwrap();
            ClientIdentify::new(clients, key).environ(field.entry);
        }

        /// Given a raw-byte tty shared with a pane, when nesting is checked, then only indexed panes count.
        #[test]
        fn a_matching_indexed_pane_requires_nonempty_tmux() {
            use soma_mux::window::panes::Panes;
            use soma_runtime::runtime_startup;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = ClientFixture::new();
            let key = fixture.client(b"control-ordering");
            let client = ClientView::new(fixture.borrow(), key);
            client.update(|client| {
                client
                    .terminal_mut()
                    .set_ttyname(BString::from(b"/dev/pts/\xff"))
            });
            let session = fixture.session(b"nested");
            let link = fixture.link_window(session, 0, b"nested");
            let pane = fixture
                .mux()
                .with_registry(|models| {
                    let window = models
                        .winlink(link)
                        .unwrap()
                        .window_key()
                        .unwrap();
                    models
                        .window(window)
                        .unwrap()
                        .active_key()
                        .unwrap()
                });
            fixture
                .mux()
                .with_pane_process_mut(pane, |record| {
                    record
                        .process_mut()
                        .set_tty(BString::from(b"/dev/pts/\xff"))
                })
                .unwrap();

            // When / Then
            assert!(!client.is_nested(), "matching tty without TMUX was nested");
            identify_environment(fixture.borrow(), key, b"TMUX=socket,42,0\0");
            assert!(client.is_nested(), "matching raw tty was not nested");
            identify_environment(fixture.borrow(), key, b"TMUX=\0");
            assert!(!client.is_nested(), "empty TMUX was nested");
            identify_environment(fixture.borrow(), key, b"TMUX=socket,42,0\0");
            Panes::new(fixture.mux()).detach_destroyed_pane(pane);
            assert!(!client.is_nested(), "detached pane storage was nested");
        }

        /// Given missing, cleared, empty and nonempty TMUX values without a matching pane, then none is nested.
        #[test]
        fn environment_alone_does_not_imply_a_nested_client() {
            use soma_runtime::runtime_startup;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = ClientFixture::new();
            let key = fixture.client(b"control-ordering");
            let client = ClientView::new(fixture.borrow(), key);
            client.update(|client| {
                client
                    .terminal_mut()
                    .set_ttyname(BString::from(b"/dev/pts/\xff"))
            });

            // When / Then
            assert!(!client.is_nested(), "missing TMUX was nested");
            // Identify cannot transmit a cleared entry; this is the owning type's environment invariant.
            client.update(|client| {
                client
                    .environ_mut()
                    .clear(b"TMUX")
            });
            assert!(!client.is_nested(), "cleared TMUX was nested");
            for entry in [b"TMUX=\0".as_slice(), b"TMUX=socket,42,0\0"] {
                identify_environment(fixture.borrow(), key, entry);
                assert!(!client.is_nested(), "TMUX {entry:?} was nested without a pane");
            }
        }
    }

    mod key_tables {
        use super::{Client, ClientFixture, ClientFlags, ClientView};
        use crate::client_view::remove_key_table;

        /// C server-client.c:118,136–147: an unattached client's default is root, without invalidating a retained table.
        #[test]
        fn default_table_returns_to_root_without_invalidating_the_previous_table() {
            // Given
            let fixture = ClientFixture::new();
            let key = fixture.client(b"keys");
            let client = ClientView::new(fixture.borrow(), key);
            client.set_key_table(Some(b"custom-\xff"));
            let previous = client
                .read(Client::key_table_ref)
                .expect("custom table missing");
            // When
            client.set_key_table(None);
            // Then
            let current = client
                .read(Client::key_table_ref)
                .expect("default table missing");
            assert_eq!(
                current
                    .table()
                    .name(),
                b"root",
                "default table changed"
            );
            assert_eq!(
                previous
                    .table()
                    .name(),
                b"custom-\xff",
                "snapshot changed"
            );
            assert_eq!(
                current
                    .table()
                    .name(),
                client
                    .default_key_table()
                    .as_slice(),
                "root was not the default"
            );
        }

        /// C server-client.c:118,136–147: session default names preserve bytes and an empty name selects root.
        #[test]
        fn session_default_preserves_non_utf8_bytes_and_empty_means_root() {
            use soma_config::options;
            // Given
            let fixture = ClientFixture::new();
            let session = fixture.session(b"keys");
            let globals = fixture
                .mux()
                .globals();
            globals
                .global_session_options()
                .borrow_mut()
                .set_default(options::option_def::OptionDef::find(b"key-table").unwrap(), None);
            let key = fixture.client_with(b"keys", ClientFlags::empty(), Some(session));
            let client = ClientView::new(fixture.borrow(), key);
            for (name, expected) in [(b"default-\xff".as_slice(), b"default-\xff".as_slice()), (b"", b"root")] {
                globals
                    .global_session_options()
                    .borrow_mut()
                    .set_string(b"key-table", name, false);
                // When
                client.set_key_table(None);
                // Then
                let table = client
                    .read(Client::key_table_ref)
                    .unwrap();
                assert_eq!(
                    table
                        .table()
                        .name(),
                    expected,
                    "default name {name:?}"
                );
            }
        }

        /// C key-bindings.c:328–340: whole-table removal resets only active users and may recreate their default name.
        #[test]
        fn removing_a_table_resets_only_active_users_and_can_recreate_its_default() {
            use soma_config::{key_bindings, options};
            let fixture = ClientFixture::new();
            let clients = fixture.borrow();
            let session = fixture.session(b"keys");
            let globals = fixture
                .mux()
                .globals();
            globals
                .global_session_options()
                .borrow_mut()
                .set_default(options::option_def::OptionDef::find(b"key-table").unwrap(), None);
            globals
                .global_session_options()
                .borrow_mut()
                .set_string(b"key-table", b"removed-\xff", false);
            let attached = fixture.client_with(b"attached", ClientFlags::empty(), Some(session));
            let root = fixture.client(b"root");
            let other = fixture.client(b"other");
            let detached = fixture.client(b"detached");
            for key in [attached, root, detached] {
                ClientView::new(clients, key).set_key_table(Some(b"removed-\xff"));
            }
            let attached = ClientView::new(clients, attached);
            let root = ClientView::new(clients, root);
            let other = ClientView::new(clients, other);
            other.set_key_table(Some(b"other-\xfe"));
            let removed = attached
                .read(Client::key_table_ref)
                .unwrap();
            let unchanged = other
                .read(Client::key_table_ref)
                .unwrap();
            assert!(clients.with_clients_mut(|clients| clients.detach_client(detached)));

            remove_key_table(clients, b"removed-\xff");

            let recreated = attached
                .read(Client::key_table_ref)
                .unwrap();
            assert_eq!(
                recreated
                    .table()
                    .name(),
                b"removed-\xff"
            );
            assert!(!recreated.ptr_eq(&removed), "default reused the removed table");
            assert!(
                recreated.ptr_eq(
                    &key_bindings::key_table_ref::KeyTableRef::lookup(
                        clients.bindings(),
                        b"removed-\xff",
                        false
                    )
                    .unwrap()
                )
            );
            assert_eq!(
                root.read(Client::key_table_ref)
                    .unwrap()
                    .table()
                    .name(),
                b"root"
            );
            assert!(
                other
                    .read(Client::key_table_ref)
                    .unwrap()
                    .ptr_eq(&unchanged)
            );
            assert!(
                ClientView::new(clients, detached)
                    .read(Client::key_table_ref)
                    .unwrap()
                    .ptr_eq(&removed)
            );
        }

        /// C key-bindings.c:288,328: removing the last single binding does not reset clients, unlike removing the table.
        #[test]
        fn removing_the_last_binding_keeps_clients_on_the_unlisted_table() {
            use std::rc::Rc;

            use soma_config::key_bindings::key_table_ref::KeyTableRef;
            use soma_kernel::key::key::Key;
            use soma_language::cmd_list::CmdList;

            let fixture = ClientFixture::new();
            let clients = fixture.borrow();
            let client_key = fixture.client(b"single-key");
            let client = ClientView::new(clients, client_key);
            let key = Key::from_char('x');
            clients
                .bindings()
                .add(
                    &fixture
                        .screen_resources()
                        .characters,
                    b"single-key",
                    key,
                    None,
                    false,
                    Some(Rc::new(CmdList::new(
                        clients
                            .queue()
                            .list_groups(),
                        fixture
                            .mux()
                            .widths(),
                    ))),
                );
            client.set_key_table(Some(b"single-key"));
            let previous = client
                .read(Client::key_table_ref)
                .unwrap();

            clients
                .bindings()
                .remove_binding(
                    &fixture
                        .screen_resources()
                        .characters,
                    b"single-key",
                    key,
                );

            assert!(KeyTableRef::lookup(clients.bindings(), b"single-key", false).is_none());
            assert!(
                previous
                    .table()
                    .bindings()
                    .is_empty()
            );
            assert!(
                client
                    .read(Client::key_table_ref)
                    .unwrap()
                    .ptr_eq(&previous)
            );
            let recreated = KeyTableRef::lookup(clients.bindings(), b"single-key", true).unwrap();
            assert!(!recreated.ptr_eq(&previous));
            remove_key_table(clients, b"single-key");
            assert!(
                client
                    .read(Client::key_table_ref)
                    .unwrap()
                    .ptr_eq(&previous)
            );

            client.set_key_table(Some(b"whole-table"));
            remove_key_table(clients, b"whole-table");
            assert_eq!(
                client
                    .read(Client::key_table_ref)
                    .unwrap()
                    .table()
                    .name(),
                b"root"
            );
        }

        /// C key-bindings.c:337: a retained removed allocation must not reset a client using its same-name replacement.
        #[test]
        fn resetting_removed_table_users_compares_allocation_not_name() {
            let fixture = ClientFixture::new();
            let key = fixture.client(b"same-name");
            let client = ClientView::new(fixture.borrow(), key);
            client.set_key_table(Some(b"same-name"));
            let removed = client
                .read(Client::key_table_ref)
                .unwrap();
            remove_key_table(fixture.borrow(), b"same-name");
            client.set_key_table(Some(b"same-name"));
            let recreated = client
                .read(Client::key_table_ref)
                .unwrap();
            assert!(!recreated.ptr_eq(&removed));

            ClientView::reset_key_table_users(fixture.borrow(), &removed);

            assert!(
                client
                    .read(Client::key_table_ref)
                    .unwrap()
                    .ptr_eq(&recreated)
            );
        }
    }
}
