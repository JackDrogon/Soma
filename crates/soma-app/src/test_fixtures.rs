use std::io::Write;
use std::os::fd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync;
use std::time::Duration;

use soma_client::client_messages::ClientIdentify;
use soma_client::lifecycle;
use soma_command::command_borrow::CommandBorrow;
use soma_command::configuration::startup::start_cfg;
use soma_command::parser::command_parse_input::CommandParseInput;
use soma_command::parser::entry::parse_config;
use soma_command::queue::queues::cmdq_next;
use soma_config::config_globals::ConfigGlobals;
use soma_config::options::option_def::OptionDef;
use soma_config::options::option_store::OptionStore;
use soma_config::options::schema::OptionScope;
use soma_config::options::table::OPTIONS_TABLE;
use soma_kernel::error::{NumberRefusal, Result as KernelResult};
use soma_kernel::geometry::Size;
use soma_kernel::model_key::{ClientKey, PaneKey, SessionKey, WinLinkKey, WindowKey};
use soma_language::cmd_list::CmdList;
use soma_language::cmd_parse_flags::CmdParseFlags;
use soma_mux::layout::layout_arguments::LayoutArguments;
use soma_mux::layout::layout_tree::{allocate_tiled_split, parse_tiled_split};
use soma_mux::mux_borrow::MuxBorrow;
use soma_mux::session::sessions::SessionInit;
use soma_mux::spawn::flags::SpawnFlags;
use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;
use soma_runtime::runtime_startup;
use soma_runtime::witness::descriptor::Descriptor;
use soma_server::server_io::ServerIo;
use soma_server::{client_lifecycle, layout_fix, pane_create, session_lifecycle, window_lifecycle};
use soma_slots::key::Key;
use soma_test_harness::child_test;
use soma_text::c_string::c_string_bytes;
use soma_tmux_ipc::frame::FrameHeader;
use soma_tmux_transport::peer_message::PeerMessage;
use soma_tty::term::TermCaps;
use tokio::runtime::{Handle, Runtime};
use tokio::time;

use crate::core::CoreState;
#[cfg(soma_internal_resource_probe)]
use crate::core_owner::CoreOwner;
use crate::driver::{IoState, RoleDriver};

type EndpointEdit<'a> = &'a mut (dyn FnMut(&mut NativeEndpoint) + 'a);

/// Receives a frame through the real transport, also when the caller is already in a role runtime.
pub(crate) fn received_message(
    header: FrameHeader,
    payload: &[u8],
    descriptor: Option<Descriptor<fd::OwnedFd>>,
) -> PeerMessage {
    use std::future::poll_fn;
    use std::io::IoSlice;
    use std::mem::MaybeUninit;
    use std::os::fd::AsFd;
    use std::thread;

    use rustix::net::{SendAncillaryBuffer, SendAncillaryMessage, SendFlags, sendmsg};
    use soma_runtime::io_resources::io_resources::IoResources;
    use soma_runtime::native_endpoint::endpoint_ready_queue::EndpointReadyQueue;
    use soma_test_harness::local_runtime;
    use soma_tmux_transport::peers::Peers;

    thread::scope(|scope| {
        scope
            .spawn(|| {
                local_runtime::run_local(|| async {
                    let (socket, peer) = UnixStream::pair().unwrap();
                    peer.set_write_timeout(Some(Duration::from_secs(2)))
                        .unwrap();
                    let ready = sync::Arc::new(EndpointReadyQueue::default());
                    let mut resources = IoResources::default();
                    let mut peers = Peers::new(sync::Arc::clone(&ready));
                    let receiver = peers
                        .add_peer_fd(socket.into(), &mut resources)
                        .unwrap();
                    let encoded = header.encode(payload.len(), descriptor.is_some());
                    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
                    let mut ancillary = SendAncillaryBuffer::new(&mut space);
                    let descriptors = descriptor
                        .as_ref()
                        .map(|descriptor| [descriptor.as_fd()]);
                    if let Some(descriptors) = descriptors.as_ref() {
                        assert!(ancillary.push(SendAncillaryMessage::ScmRights(descriptors)));
                    }
                    assert_eq!(
                        sendmsg(
                            &peer,
                            &[IoSlice::new(&encoded), IoSlice::new(payload)],
                            &mut ancillary,
                            SendFlags::empty()
                        )
                        .unwrap(),
                        encoded.len() + payload.len()
                    );
                    time::timeout(Duration::from_secs(2), async {
                        loop {
                            poll_fn(|context| ready.poll_ready(context)).await;
                            let _ = ready.pop();
                            peers
                                .read_peer(receiver.id())
                                .unwrap();
                            if let Some(message) = peers
                                .next_frame(receiver.id())
                                .unwrap()
                            {
                                break message;
                            }
                        }
                    })
                    .await
                    .expect("fixture frame was not received")
                })
                .unwrap()
            })
            .join()
            .unwrap()
    })
}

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
        time::timeout(Duration::from_millis(250), driver.wait_for_progress())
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

/// Connects a client over `fd` the way the server adopts its starting client's socket, with the server's complete
/// presentation setup, so a test in any context can drive a real peer while only the driver holds the transport.
pub(crate) fn connect_client(core: &CoreState, driver: &mut RoleDriver, fd: fd::OwnedFd) -> ClientKey {
    super::role::server::adopt_client_socket(core, driver, fd)
}

/// A driver I/O owner constructed around an isolated production role root.
#[cfg(soma_internal_resource_probe)]
pub(crate) fn io_state(owner: CoreOwner) -> IoState {
    IoState::new(owner)
}

/// A pane with production identity, model and deadline ownership in a one-pane window, with its UI companion.
pub(crate) fn pane(core: &CoreState, size: Size) -> PaneKey {
    let window = window(core, size);
    let pane = pane_create::add_pane(core.server_borrow(), window, None, 0, SpawnFlags::empty());
    layout_fix::init(core.server_borrow(), window, pane);
    pane
}

/// A registered horizontal split with the left pane active, built through production pane and layout operations.
pub(crate) fn split_window(core: &CoreState, sx: u32, sy: u32) -> (WindowKey, PaneKey, PaneKey) {
    let window = window(
        core,
        Size {
            width: sx,
            height: sy,
        },
    );
    let server = core.server_borrow();
    let left = pane_create::add_pane(server, window, None, 0, SpawnFlags::empty());
    layout_fix::init(server, window, left);
    let split = parse_tiled_split(core.mux_borrow(), &HalfSplit, window, left, SpawnFlags::HORIZONTAL)
        .expect("fixture split geometry");
    let cell = allocate_tiled_split(core.mux_borrow(), window, left, split).expect("fixture split fits");
    let right = pane_create::add_pane(server, window, Some(left), 0, SpawnFlags::empty());
    layout_fix::assign_pane(server, window, cell, right, false);
    (window, left, right)
}

/// The production split parser receives no explicit size, so it chooses its normal half split.
struct HalfSplit;

impl LayoutArguments for HalfSplit {
    fn has_flag(&self, _: u8) -> bool {
        false
    }
    fn percentage(&self, _: u8, _: i64, _: i64, _: i64) -> Result<i64, NumberRefusal> {
        unreachable!("half split has no size argument")
    }
    fn number(&self, _: u8, _: i64, _: i64) -> Result<i64, NumberRefusal> {
        unreachable!("half split has no percentage argument")
    }
}

/// Installs non-command schema defaults without requiring the command parser.
pub(crate) fn install_non_command_defaults(globals: &ConfigGlobals) {
    for definition in OPTIONS_TABLE {
        if definition
            .kind
            .is_command()
        {
            continue;
        }
        let store = if definition
            .scope
            .contains(OptionScope::SERVER)
        {
            globals.global_options()
        } else if definition
            .scope
            .contains(OptionScope::SESSION)
        {
            globals.global_session_options()
        } else {
            globals.global_window_options()
        };
        store
            .borrow_mut()
            .set_default(definition, None);
    }
}

/// Creates a real window with its presentation companion and inherited defaults.
pub(crate) fn window(core: &CoreState, size: Size) -> WindowKey {
    install_non_command_defaults(
        core.mux_borrow()
            .globals(),
    );
    window_lifecycle::create_window(core.server_borrow(), size.width, size.height, 0, 0)
}

/// Completes empty startup through the production startup queue.
pub(crate) fn finish_loading(command: CommandBorrow<'_>, io: &mut ServerIo<'_>) {
    let globals = command
        .mux()
        .globals();
    globals
        .global_options()
        .borrow_mut()
        .set_default(OptionDef::find(b"history-file").unwrap(), None);
    start_cfg(command);
    cmdq_next(command, None, io);
    if let Some(client) = globals.cfg_client() {
        cmdq_next(command, Some(client), io);
    }
    assert!(
        command
            .clients()
            .config()
            .is_finished(),
        "config completion did not run"
    );
}

/// Keeps fixture callers on the production schema while avoiding command parsing under an option borrow.
pub(crate) fn initialize_options(mux: MuxBorrow<'_>) {
    install_non_command_defaults(mux.globals());
}

/// Issues an identity from a real slot store for tests of queues and companion maps.
pub(crate) fn issued_key<K: Key>(slot: u32, generation: u32) -> K {
    use soma_slots::slot_map::SlotMap;

    let mut store = SlotMap::<K, ()>::new();
    for _ in 1..slot {
        store.insert(());
    }
    let mut key = store.insert(());
    for _ in 1..generation {
        store
            .remove(key)
            .unwrap();
        key = store.insert(());
    }
    key
}

/// Creates a named three-pane window and attaches it through the server use case.
pub(crate) fn link_window(core: &CoreState, session: SessionKey, index: i32, name: &[u8]) -> WinLinkKey {
    use bstr::BString;
    use soma_server::{pane_selection, session_links};

    let (window, first, second) = split_window(core, 80, 24);
    pane_create::add_pane(core.server_borrow(), window, Some(second), 0, SpawnFlags::empty());
    core.mux_borrow()
        .with_registry_mut(|registry| {
            let window = registry
                .window_mut(window)
                .unwrap();
            window.rename(BString::from(name));
            window
                .options_mut()
                .set_number(b"pane-base-index", 1);
        });
    pane_selection::set_active_pane(core.server_borrow(), window, second, false);
    pane_selection::set_active_pane(core.server_borrow(), window, first, false);
    let link = session_links::attach(core.server_borrow(), session, window, index).unwrap();
    let has_current = core
        .mux_borrow()
        .with_registry(|registry| {
            registry
                .session(session)
                .unwrap()
                .current_key()
                .is_some()
        });
    if !has_current {
        session_links::set_current(core.server_borrow(), session, Some(link));
    }
    link
}

/// Creates a terminal owner through the same discovery boundary used by the server.
pub(crate) fn create_term(
    core: &CoreState,
    key: ClientKey,
    name: &[u8],
    capabilities: &[bstr::BString],
) -> KernelResult<Box<TermCaps>> {
    use soma_tty::term::{TermDiscoveryInput, tty_term_create};

    core.client_borrow()
        .with_clients_mut(|clients| {
            let client = clients
                .client_mut(key)
                .unwrap();
            tty_term_create(
                core.client_borrow()
                    .tty(),
                client.terminal_mut(),
                TermDiscoveryInput {
                    client_name: name,
                    name,
                    capabilities,
                    colorterm: None,
                    configured_features: Vec::new(),
                    overrides: Vec::new(),
                },
            )
            .term
        })
}

/// A unique directory for a test-owned configuration file.
pub(crate) fn config_scratch_directory(name: &str) -> PathBuf {
    use std::{fs, process};

    let path = child_test::repo_root()
        .join("_ref/tmp")
        .join(format!("{name}-{}", process::id()));
    fs::create_dir_all(&path).unwrap();
    path
}

/// Parses one command group through the public configuration parser.
pub(crate) mod parser {
    use std::rc::Rc;

    use soma_kernel::error::Result;

    use super::{CmdList, CmdParseFlags, CommandBorrow, CommandParseInput, c_string_bytes, parse_config};

    pub(crate) fn parse(
        command: CommandBorrow<'_>,
        text: &[u8],
        input: Option<&mut CommandParseInput>,
    ) -> Result<Rc<CmdList>> {
        let mut default_input = CommandParseInput::default();
        let input = input.unwrap_or(&mut default_input);
        input
            .flags
            .insert(CmdParseFlags::ONE_GROUP);
        parse_config(command, c_string_bytes(text), input)
    }
}

/// A registered client's decoder backed by a real resource registration, without a second terminal owner.
pub(crate) mod client_tty {
    use std::os::unix::net::UnixStream;

    use bstr::BString;
    use soma_handlers::table;
    use soma_kernel::geometry::Size;
    use soma_kernel::model_key::ClientKey;
    use soma_runtime::io_resources::io_resources::UnregisteredResource;
    use soma_server::event_dispatch;
    use soma_server::event_dispatch::SinkExecutor;
    use soma_tty::client_tty::tty::Tty;
    use soma_tty::keys::key_trie::KeyTrie;

    use crate::core::test_support::{tables_core, test_core};
    use crate::core_owner::CoreOwner;
    use crate::driver::IoState;
    use crate::test_fixtures;
    use crate::test_fixtures::clients::register_test_client;

    /// Owns the client root and its transport resources for synchronous decoder tests.
    pub(crate) struct Fixture {
        io: IoState,
        peers: Vec<UnixStream>,
        core: CoreOwner,
        client: ClientKey,
    }

    impl Fixture {
        /// Builds the terminal through capability discovery and a real descriptor registration.
        pub(crate) fn new() -> Self {
            Self::with_sinks(&event_dispatch::SINKS)
        }

        /// Uses the supplied event recipients while retaining the production command executor.
        pub(crate) fn with_sinks(sinks: &'static SinkExecutor) -> Self {
            let core = tables_core(&table::EXECUTOR, sinks);
            test_fixtures::initialize_options(core.mux_borrow());
            let key = register_test_client(&core, b"tty-deadline-test");
            let term = test_fixtures::create_term(
                &core,
                key,
                b"input-test",
                &[BString::from(b"clear=clear"), BString::from(b"cup=cursor")],
            )
            .unwrap();
            let trie = KeyTrie::for_terminal(
                core.format_borrow()
                    .characters(),
                Vec::new(),
                &term,
            );
            core.client_borrow()
                .with_clients_mut(|clients| {
                    let tty = clients
                        .client_mut(key)
                        .unwrap()
                        .tty_mut();
                    tty.install_term(term);
                    tty.replace_key_trie(trie);
                    tty.set_size(
                        Size {
                            width: 80,
                            height: 24,
                        },
                        Size::default(),
                    );
                });
            let mut fixture = Self {
                io: IoState::new(test_core()),
                peers: Vec::new(),
                core,
                client: key,
            };
            fixture.replace_terminal();
            fixture
        }

        /// Borrows the client's root without transferring transport ownership.
        pub(crate) fn core(&self) -> &CoreOwner {
            &self.core
        }

        /// Returns the identity allocated by the real client registry.
        pub(crate) fn client_key(&self) -> ClientKey {
            self.client
        }

        /// Installs a fresh terminal epoch while retaining the old descriptor until fixture teardown.
        pub(crate) fn replace_terminal(&mut self) {
            let (terminal, peer) = UnixStream::pair().unwrap();
            self.peers
                .push(peer);
            let mut io = self
                .io
                .context();
            let resources = io
                .io()
                .resources_mut();
            let resource = resources
                .try_register(UnregisteredResource::fd(terminal.into()))
                .unwrap();
            let source = resources
                .source(resource)
                .unwrap();
            let progress = resources
                .transport_progress(resource)
                .unwrap();
            self.with_registered_tty(|tty| {
                tty.native_mut()
                    .register(source, progress)
            });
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
}

/// Root-bound control fixtures: a registered client (with its ui view) whose replies queue, and reading them back.
pub(crate) mod control {
    use soma_control::control_clients::ControlClients;
    use soma_kernel::model_key::ClientKey;

    use crate::core::CoreState;
    use crate::test_fixtures::clients::register_test_client;

    /// A registered client with a real control transport state and no identified descriptors.
    pub(crate) fn queued_client(core: &CoreState) -> ClientKey {
        let key = register_test_client(core, b"control-ordering");
        ControlClients::new(core.control_borrow())
            .context(key)
            .start();
        key
    }
}

/// Root-bound client fixtures: registering a client with its ui view, a registered session, and the client view's
/// appearance and status deadlines.
pub(crate) mod clients {
    use soma_kernel::client_flags::ClientFlags;
    use soma_kernel::model_key::{ClientKey, SessionKey};

    use super::{
        ClientIdentify, Handle, IoState, OptionScope, OptionStore, Runtime, SessionInit, UnixStream,
        client_lifecycle, lifecycle, runtime_startup, session_lifecycle,
    };
    use crate::core::{CoreState, test_support};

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
        let runtime = Handle::try_current()
            .err()
            .map(|_| runtime_startup::build_current_thread().expect("fixture runtime"));
        let _entered = runtime
            .as_ref()
            .map(Runtime::enter);
        // Only the I/O facilities are borrowed: the client is registered in the caller's real root.
        let mut io = IoState::new(test_support::test_core());
        let (socket, peer) = UnixStream::pair().expect("fixture client socket");
        let (mut context, peers) = io.context_and_peers();
        let key =
            lifecycle::create_client_from_fd(core.client_borrow(), socket.into(), peers, context.process_io());
        client_lifecycle::initialize_view(core.server_borrow(), key);
        let identity = ClientIdentify::new(core.client_borrow(), key);
        identity.ttyname(name);
        let _ = identity.finish();
        core.client_borrow()
            .with_registry_and_clients_mut(|models, clients| {
                let client = clients
                    .client_mut(key)
                    .unwrap();
                client.apply_flags(flags, client.flags() & !flags);
                client.set_session(session.map(|key| {
                    models
                        .session(key)
                        .expect("fixture session is registered")
                }));
            });
        drop(peer);
        key
    }

    /// A named registered session with status and locking disabled, created through the safe domain API.
    pub(crate) fn session(core: &CoreState, name: &[u8]) -> SessionKey {
        let mut options = Box::new(OptionStore::new(Some(OptionScope::SESSION)));
        options.set_number(b"status", 0);
        options.set_number(b"lock-after-time", 0);
        let key = session_lifecycle::create_session(
            core.server_borrow(),
            SessionInit {
                prefix: None,
                name: Some(name),
                cwd: None,
                environment: Box::default(),
                options,
                termios: None,
            },
        );
        // Keep the production creation pin; dropping the test root owns final disposal.
        key
    }
}

#[cfg(test)]
mod tests {
    mod registered_session {
        /// Releasing the last session owner removes its deadline and storage.
        #[test]
        fn dropping_a_registered_session_releases_its_deadline_and_storage() {
            use soma_deadline::deadline_kind::DeadlineKind;
            use soma_deadline::deadline_owner::DeadlineOwner;
            use soma_runtime::runtime_startup;
            use soma_server::{session_lifecycle, session_links};
            use tokio::time::Instant;

            use crate::core::test_support;
            use crate::test_fixtures;
            use crate::test_fixtures::clients;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let core = test_support::test_core();
            let mux = core.mux_borrow();
            let key = clients::session(&core, b"owned-session");
            let window = test_fixtures::window(&core, Default::default());
            let link = session_links::attach(core.server_borrow(), key, window, 0).unwrap();
            mux.with_registry_mut(|registry| {
                registry
                    .session_mut(key)
                    .unwrap()
                    .set_current_key(Some(link))
            });
            let deadlines = mux.deadlines();
            deadlines.arm(
                DeadlineOwner::Session(key),
                DeadlineKind::SessionLock,
                deadlines.new_deadline_order(),
                Instant::now(),
            );
            assert!(
                deadlines.is_armed(DeadlineOwner::Session(key), DeadlineKind::SessionLock),
                "session lock was not armed"
            );

            // When
            session_links::destroy(core.server_borrow(), key, false, "test owner");
            session_lifecycle::reclaim_session(core.server_borrow(), key);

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
