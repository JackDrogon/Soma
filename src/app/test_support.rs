use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::net::UnixStream;
use std::rc::Weak;
use std::time::Duration;

use crate::app::CoreOwner;
use crate::app::core::CoreState;
use crate::app::driver::RoleDriver;
use crate::app::role::server::tests::message::MessageFixture;
use crate::config::options::OptionDef;
use crate::deadline::{DeadlineKind, DeadlineOwner};
use crate::kernel::geometry::Size;
use crate::kernel::model_key::{ClientKey, PaneKey, SessionKey, WindowKey};
use crate::runtime::NativeEndpoint;
use crate::server::test_support as S;
use crate::ui::pane::prompt::PanePrompt;
use crate::ui::prompt::PromptContinuation;
use crate::ui::test_support as U;

type EndpointEdit<'a> = &'a mut (dyn FnMut(&mut NativeEndpoint) + 'a);

/// Read fixture bytes through a real peer and the ordinary endpoint service, without routing owner callbacks.
pub(crate) async fn receive_input(
    driver: &mut RoleDriver,
    mut with_endpoint: impl FnMut(EndpointEdit<'_>),
    peer: &mut UnixStream,
    bytes: &[u8],
) {
    let mut expected_length = bytes.len();
    with_endpoint(&mut |endpoint| {
        expected_length += endpoint
            .ingress()
            .len()
    });
    peer.write_all(bytes)
        .expect("fixture input");
    with_endpoint(&mut |endpoint| {
        let mut io = driver.io_context();
        let (resources, ready) = io
            .io()
            .resources_and_endpoint_ready();
        endpoint.open(resources, ready);
    });
    for _ in 0..16 {
        let mut received = 0;
        with_endpoint(&mut |endpoint| {
            received = endpoint
                .ingress()
                .len()
        });
        if received == expected_length {
            return;
        }
        tokio::time::timeout(Duration::from_millis(250), driver.wait_for_progress())
            .await
            .expect("fixture endpoint made no progress")
            .expect("fixture endpoint progress");
        driver.dispatch_endpoint_turn(|_, source| {
            with_endpoint(&mut |endpoint| {
                if endpoint.is_source(source) {
                    let _ = endpoint.service();
                }
            });
        });
    }
    with_endpoint(&mut |endpoint| {
        assert_eq!(
            endpoint
                .ingress()
                .len(),
            expected_length,
            "fixture input was not read"
        );
    });
}

/// Completes one production terminal-input protocol step with command dispatch between prepare and drain.
pub(crate) fn terminal_input_next(
    core: &super::core::CoreState,
    client: crate::kernel::model_key::ClientKey,
) -> bool {
    let Some(step) = core
        .server_borrow()
        .with_terminal_input(client, |input| input.prepare())
    else {
        return false;
    };
    let (event, drain) = step.into_parts();
    if let Some(event) = event {
        let event = crate::client::from_terminal(event);
        let _ = crate::command::interaction::key_dispatch::server_client_handle_key(
            core.command_borrow(),
            client,
            event,
            None,
        );
    }
    core.server_borrow()
        .with_terminal_input(client, |input| input.finish(drain));
    true
}

pub(crate) use crate::ui::test_support::prompt_release_witness;

/// Connects a client over `fd` the way the server adopts its starting client's socket, with the server's complete
/// presentation setup, so a test in any context can drive a real peer while only the driver holds the transport.
pub(crate) fn connect_client(
    core: &super::core::CoreState,
    driver: &mut super::driver::RoleDriver,
    fd: std::os::fd::OwnedFd,
) -> crate::kernel::model_key::ClientKey {
    super::role::server::adopt_client_socket(core, driver, fd)
}

/// A driver I/O owner constructed around an isolated production role root.
#[cfg(soma_internal_resource_probe)]
pub(crate) fn io_state(owner: crate::app::CoreOwner) -> super::driver::IoState {
    super::driver::IoState::new(owner)
}

/// Completes sparse fixture option stores, then uses the real maintenance path after direct test edits.
/// Production commits use `OptionChanges::push`; tests never refresh inside parsing or writing.
pub(crate) fn refresh_settings(core: &crate::app::core::CoreState) {
    S::refresh_settings(core.server_borrow());
}

/// Counts live parser registrations, including owners no longer held by a pane or mode.
///
/// # Panics
/// Panics if a parser is currently being dispatched; call only at use-case boundaries.
pub(crate) fn registered_parser_count(core: &crate::app::core::CoreState) -> usize {
    S::registered_parser_count(core.server_borrow())
}

/// A real pane, layout and attached clients with deterministic terminal capabilities.
pub(crate) struct PaneFixture {
    options: ScreenOptions,
    pane: PaneKey,
    clients: Vec<ClientKey>,
    output: Vec<File>,
}

impl PaneFixture {
    pub(crate) fn new(client_count: usize) -> Self {
        let options = ScreenOptions::install();
        let core = options.core();
        let (pane, clients) = S::build_pane_scene(core.server_borrow(), client_count);
        let directory = soma_test_harness::repo_root().join("_ref/tmp");
        std::fs::create_dir_all(&directory).expect("TTY fixture output directory");
        let output = (0..client_count)
            .map(|index| {
                let path = directory.join(format!("pane-tty-{}-{index}.log", std::process::id()));
                let mut options = OpenOptions::new();
                options
                    .create_new(true)
                    .read(true)
                    .write(true);
                let file = options
                    .open(&path)
                    .expect("TTY fixture output file");
                std::fs::remove_file(path).expect("unlink owned TTY fixture output");
                file
            })
            .collect();
        Self {
            options,
            pane,
            clients,
            output,
        }
    }

    pub(crate) fn core(&self) -> &CoreOwner {
        self.options
            .core()
    }
    pub(crate) fn pane(&self) -> PaneKey {
        self.pane
    }

    pub(crate) fn parse(&self, bytes: &[u8]) {
        crate::server::pane_input::parse_buffer(
            self.core()
                .server_borrow(),
            self.pane,
            bytes,
        );
    }

    pub(crate) fn replies(&self) -> Vec<u8> {
        let core = self.core();
        let owner = core
            .mux_borrow()
            .with_registry_and_screens(|_, screens| {
                screens
                    .get(self.pane)
                    .unwrap()
                    .input_parser_owner()
                    .unwrap()
            });
        let emulator = core
            .ui_borrow()
            .emulator();
        emulator
            .with_input_parser(owner, crate::emulator::test_support::input::ReplyCapture::take_replies)
            .unwrap()
    }

    pub(crate) fn tty_bytes(&self, index: usize) -> Vec<u8> {
        let written = client_tty::tty_bytes(self.core(), self.clients[index]);
        // Preserve the fixture's cumulative transcript even though the real transport drains its queue.
        let mut output = &self.output[index];
        output
            .seek(SeekFrom::End(0))
            .expect("append TTY transcript");
        output
            .write_all(&written)
            .expect("record written TTY bytes");
        output
            .rewind()
            .expect("rewind TTY transcript");
        let mut bytes = Vec::new();
        output
            .read_to_end(&mut bytes)
            .expect("read TTY transcript");
        bytes
    }
}

impl Drop for PaneFixture {
    fn drop(&mut self) {
        S::release_pane_scene(
            self.options
                .core()
                .server_borrow(),
            self.pane,
            &self.clients,
        );
    }
}

/// Exclusive use of the process-wide message log needed by screen tests.
pub(crate) struct ScreenOptions {
    _log: MessageFixture,
}

impl ScreenOptions {
    pub(crate) fn install() -> Self {
        let log = MessageFixture::new(1000);
        let definition = OptionDef::find(b"extended-keys").expect("extended-keys is a known option");
        let globals = log
            .core()
            .mux_borrow()
            .globals();
        let global_options = globals.global_options();
        global_options
            .borrow_mut()
            .set_default(definition, None);
        Self {
            _log: log,
        }
    }

    pub(crate) fn core(&self) -> &crate::app::CoreOwner {
        self._log
            .core()
    }
}

/// A pane with production identity, model and deadline ownership in a one-pane window, with its UI companion.
pub(crate) fn pane(core: &crate::app::core::CoreState, size: Size) -> PaneKey {
    crate::ui::test_support::pane(core.ui_borrow(), size)
}

/// A registered horizontal split with sparse pane IDs 3/7 and the left pane active, built through the server's pane
/// creation and layout use cases (`mux::test_support::MuxFixture::split_window` builds the same model from mux steps).
pub(crate) fn split_window(
    core: &crate::app::core::CoreState,
    sx: u32,
    sy: u32,
) -> (WindowKey, PaneKey, PaneKey) {
    S::split_window(core.server_borrow(), sx, sy)
}

/// A server-created 80x24 window holding one pane in a single-leaf layout, with the pane's screens and UI companion
/// but no process record.
pub(crate) fn window_with_pane(core: &CoreState) -> (WindowKey, PaneKey) {
    S::window_with_pane(core.server_borrow())
}

/// Displays a menu targeting `window` for a new test client through the server's menu use case; `callback` observes
/// its completion.
pub(crate) fn install_menu(
    core: &CoreState,
    window: WindowKey,
    callback: crate::server::test_support::menu_probe::Observer,
) {
    S::install_menu(core.server_borrow(), window, callback);
}

/// Installs a prompt with `callbacks` on the pane, replacing any prompt it already has.
pub(crate) fn install_prompt_callbacks(core: &CoreState, key: PaneKey, callbacks: PromptContinuation) {
    U::install_prompt_callbacks(core.ui_borrow(), key, callbacks);
}

/// Installs an unformatted prompt with `callbacks` on a pane that has none, returning a witness of its shared data.
pub(crate) fn install_prompt_callbacks_witness(
    core: &CoreState,
    pane: PaneKey,
    callbacks: PromptContinuation,
) -> Weak<PanePrompt> {
    U::install_prompt_callbacks_witness(core.ui_borrow(), pane, callbacks)
}

/// A session with attachment and lock-order state on a shared root, released with its deadlines and pins on drop.
pub(crate) struct RegisteredSession {
    core: std::sync::Arc<crate::app::core::CoreState>,
    session_key: SessionKey,
}

impl RegisteredSession {
    pub(crate) fn new(attached: u32) -> Self {
        let core = crate::app::core::test_support::shared_core();
        let key = crate::mux::test_support::insert_session(core.mux_borrow(), attached);
        Self {
            core,
            session_key: key,
        }
    }

    /// Shares the fixture's core ownership without extending a borrow of the fixture.
    pub(crate) fn shared_core(&self) -> std::sync::Arc<crate::app::core::CoreState> {
        std::sync::Arc::clone(&self.core)
    }

    pub(crate) fn key(&self) -> SessionKey {
        self.session_key
    }

    pub(crate) fn owner(&self) -> DeadlineOwner {
        DeadlineOwner::Session(self.session_key)
    }

    pub(crate) fn is_armed(&self) -> bool {
        let mux = self
            .core
            .mux_borrow();
        mux.deadlines()
            .is_armed(self.owner(), DeadlineKind::SessionLock)
    }
}

impl Drop for RegisteredSession {
    fn drop(&mut self) {
        S::release_session(
            self.core
                .mux_borrow(),
            self.session_key,
        );
    }
}

/// A root with one registered client whose terminal shares its transport registration with a standalone `Tty`:
/// the scene for tests of client output, terminal input and terminal lifecycle use cases above the tty layer.
pub(crate) mod client_tty {
    use crate::app::core::test_support::test_core;
    use crate::app::test_support::clients::register_test_client;
    use crate::app::{CoreOwner, core::CoreState};
    use crate::kernel::model_key::ClientKey;
    use crate::tty::Tty;

    pub(crate) struct Fixture {
        core: CoreOwner,
        // The standalone terminal sharing the client terminal's transport registration, kept for the fixture's life.
        _tty: Box<Tty>,
        client: ClientKey,
    }

    impl Fixture {
        pub(crate) fn new() -> Self {
            let core = test_core();
            let key = register_test_client(&core, b"tty-deadline-test");
            let tty = crate::server::test_support::client_tty::connected_tty(core.client_borrow(), key);
            Self {
                core,
                _tty: tty,
                client: key,
            }
        }

        pub(crate) fn core(&self) -> &CoreOwner {
            &self.core
        }

        pub(crate) fn client_key(&self) -> ClientKey {
            self.client
        }

        /// Borrows registered terminal fields for key/deadline setup and state assertions only.
        pub(crate) fn with_registered_tty<R>(&self, use_tty: impl FnOnce(&mut Tty) -> R) -> R {
            self.core
                .client_borrow()
                .with_clients_mut(|clients| {
                    use_tty(
                        clients
                            .client_mut(self.client)
                            .unwrap()
                            .tty_mut(),
                    )
                })
        }
    }

    /// Flushes a registered client's queued bytes through the production transport, outside the registry borrow.
    pub(crate) fn tty_bytes(core: &CoreState, key: ClientKey) -> Vec<u8> {
        crate::server::test_support::client_tty::tty_bytes(core.client_borrow(), key)
    }
}

/// Root-bound control fixtures: a registered client (with its ui view) whose replies queue, and reading them back.
pub(crate) mod control {
    use crate::app::core::CoreState;
    use crate::kernel::model_key::ClientKey;

    /// A registered control client whose output waits behind one pane block.
    pub(crate) fn queued_client(core: &CoreState) -> ClientKey {
        crate::server::test_support::control::queued_client(core.server_borrow())
    }
}

/// Root-bound client fixtures: registering a client with its ui view, a registered session, and the client view's
/// appearance and status deadlines.
pub(crate) mod clients {
    use crate::app::core::CoreState;
    use crate::kernel::client_flags::ClientFlags;
    use crate::kernel::model_key::{ClientKey, SessionKey};

    /// Registers a named client whose terminal and owner share the same stable identity.
    pub(crate) fn register_test_client(core: &CoreState, name: &[u8]) -> ClientKey {
        register_test_client_with_flags(core, name, ClientFlags::empty())
    }

    /// Registers a named client with caller-selected initial flags and no session.
    pub(crate) fn register_test_client_with_flags(
        core: &CoreState,
        name: &[u8],
        flags: ClientFlags,
    ) -> ClientKey {
        register_test_client_with_flags_and_session(core, name, flags, None)
    }

    /// Registers a client with explicit flags and attachment, preserving byte names and TTY identity.
    pub(crate) fn register_test_client_with_flags_and_session(
        core: &CoreState,
        name: &[u8],
        flags: ClientFlags,
        session: Option<SessionKey>,
    ) -> ClientKey {
        register_client(core.ui_borrow(), name, flags, session)
    }

    pub(crate) use crate::ui::test_support::register_client;

    /// A named registered session with status and locking disabled, created through the safe domain API.
    pub(crate) fn session(core: &CoreState, name: &[u8]) -> SessionKey {
        crate::server::test_support::session(core.server_borrow(), name)
    }
}

#[cfg(test)]
mod tests {
    mod client_fixture {
        use super::super::clients;
        use crate::client::test_support::ClientFixture;
        use crate::config::options::OptionOwner;
        use crate::kernel::client_flags::ClientFlags;

        /// Given the same names, flags and attachment, the client layer's fixture and the root fixtures (which also
        /// register a ui view and create the session through the server use case) leave equal client records and
        /// equal sessions: name, id, status and lock options, attachment count and pins.
        #[test]
        fn client_fixture_records_match_the_root_fixture_records() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let fixture = ClientFixture::new();
            let flags = ClientFlags::CONTROL | ClientFlags::READ_ONLY;

            // When
            let root_session = clients::session(&core, b"compare-\xff");
            let fixture_session = fixture.session(b"compare-\xff");
            let root_clients = [
                clients::register_test_client(&core, b"plain"),
                clients::register_test_client_with_flags_and_session(
                    &core,
                    b"client-\xfe",
                    flags,
                    Some(root_session),
                ),
            ];
            let fixture_clients =
                [fixture.client(b"plain"), fixture.client_with(b"client-\xfe", flags, Some(fixture_session))];

            // Then
            assert_eq!(fixture_session, root_session, "session keys diverged");
            let session_facts = |mux: crate::mux::MuxBorrow<'_>,
                                 options: crate::mux::options::OptionViews<'_>| {
                let (name, id, attached, pins) = mux.with_registry(|registry| {
                    let session = registry
                        .session(root_session)
                        .unwrap();
                    (
                        session
                            .name()
                            .to_owned(),
                        session.id(),
                        session.attached(),
                        crate::mux::test_support::model_registry::session_pins(registry, root_session),
                    )
                });
                let owner = options.at(OptionOwner::Session(root_session));
                (name, id, attached, pins, owner.number(b"status"), owner.number(b"lock-after-time"))
            };
            assert_eq!(
                session_facts(
                    fixture.mux(),
                    fixture
                        .mux_fixture()
                        .option_views()
                ),
                session_facts(core.mux_borrow(), core.option_views()),
            );
            assert_eq!(fixture_clients, root_clients, "client keys diverged");
            let client_facts = |clients: crate::client::ClientBorrow<'_>| {
                clients.with_clients(|registry| {
                    root_clients.map(|key| {
                        let client = registry
                            .client(key)
                            .unwrap();
                        (
                            client
                                .name()
                                .to_vec(),
                            client.flags(),
                            client.session_key(),
                            client.last_session_key(),
                            client
                                .registry_identity()
                                .1,
                            registry.client_pins(key),
                        )
                    })
                })
            };
            assert_eq!(client_facts(fixture.borrow()), client_facts(core.client_borrow()));
        }
    }

    mod pane_fixture {
        use crate::emulator::screen_write::ScreenWriter;
        use crate::kernel::model_key::PaneKey;
        use crate::ui::UiBorrow;

        /// The pane's model, its session's current link, the clients' terminal state and the pane's screen flags and
        /// parser, as either fixture leaves them.
        fn facts(ui: UiBorrow<'_>, pane: PaneKey) -> impl PartialEq + std::fmt::Debug {
            let mux = ui.mux();
            let model = mux.with_registry(|registry| {
                let owner = registry
                    .pane(pane)
                    .unwrap();
                let window = owner
                    .window_key()
                    .unwrap();
                let session = registry
                    .session_key_by_name(b"input-fixture")
                    .unwrap();
                let link = registry
                    .session(session)
                    .unwrap()
                    .current_key()
                    .unwrap();
                let link = registry
                    .winlink(link)
                    .unwrap();
                (owner.size(), owner.position(), window, link.window_key(), link.index())
            });
            let clients = ui
                .clients()
                .with_clients(|clients| {
                    clients
                        .clients()
                        .map(|client| {
                            let tty = client.tty();
                            (client.flags(), client.session_key(), tty.size(), tty.viewport())
                        })
                        .collect::<Vec<_>>()
                });
            let store = mux.screens();
            let parser = store.with_pane(pane, |screens| {
                screens
                    .input_parser_owner()
                    .is_some()
            });
            (pane, model, clients, store.flags(pane), parser)
        }

        /// Writes a character through the pane writer, which reaches each client through its `cup` capability.
        fn put_char(ui: UiBorrow<'_>, pane: PaneKey) {
            ui.with_pane_writer(pane, |borrow| {
                let mut writer = ScreenWriter::start_moved(borrow, pane);
                writer.cursor_move(Some(3), Some(2), false);
                writer.put_char(&crate::kernel::cell::GRID_DEFAULT_CELL, b'x');
                writer.finish();
            });
        }

        /// Given the root `PaneFixture` and the ui layer's, which start with the same pane, link, client terminals,
        /// screen flags and parser, when each pane writer writes a character, then both clients receive the same
        /// non-empty bytes.
        #[test]
        fn ui_pane_fixture_matches_the_root_pane_fixture() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let root = super::super::PaneFixture::new(1);
            let ui = crate::ui::test_support::PaneFixture::new(1);
            assert_eq!(
                facts(
                    ui.ui()
                        .borrow(),
                    ui.pane()
                ),
                facts(
                    root.core()
                        .ui_borrow(),
                    root.pane()
                )
            );

            // When
            put_char(
                root.core()
                    .ui_borrow(),
                root.pane(),
            );
            put_char(
                ui.ui()
                    .borrow(),
                ui.pane(),
            );

            // Then
            let bytes = root.tty_bytes(0);
            assert!(!bytes.is_empty(), "the write reached no client");
            assert_eq!(ui.tty_bytes(0), bytes);
        }
    }

    mod registered_session {
        use super::super::RegisteredSession;
        use crate::deadline::{DeadlineKind, DeadlineOwner};
        use crate::mux::session::Sessions;

        /// Given an armed registered session, when its fixture drops, then the deadline and storage disappear.
        #[test]
        fn dropping_a_registered_session_releases_its_deadline_and_storage() {
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let fixture = RegisteredSession::new(1);
            let core = fixture.shared_core();
            let mux = core.mux_borrow();
            let key = fixture.key();
            crate::mux::test_support::sessions::sync_lock(&Sessions::new(mux), key, 30);
            assert!(fixture.is_armed(), "session lock was not armed");

            // When
            drop(fixture);

            // Then
            assert!(
                !mux.deadlines()
                    .is_armed(DeadlineOwner::Session(key), DeadlineKind::SessionLock),
                "lock survived drop"
            );
            mux.with_registry(|registry| {
                assert!(
                    registry
                        .session(key)
                        .is_none(),
                    "session storage survived drop"
                );
            });
        }
    }
}
