//! Fixtures for tests that need the server's inputs.

use std::cell::RefCell;
use std::os::fd::OwnedFd;

use crate::client::test_support::ClientIoFixture;
use crate::client::test_support::client_registry;
use crate::config::options::{OPTIONS_TABLE, OptionDef, OptionEffects, OptionOwner, OptionScope};
use crate::control::ControlStore;
use crate::deadline::DeadlineOwner;
use crate::emulator::input::{InputOwner, InputParserHandle};
use crate::emulator::test_support::pane_screens::remove_flags;
use crate::format::{FormatFlags, FormatTag, FormatTree};
use crate::kernel::border::BoxLines;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::geometry::{Point, Size};
use crate::kernel::model_key::{ClientKey, PaneKey, SessionKey, WinLinkKey, WindowKey};
use crate::kernel::target::ResolvedTarget;
use crate::mux::MuxBorrow;
use crate::mux::layout::layout_floating_pane;
use crate::mux::session::SessionInit;
use crate::mux::test_support::{
    layout_tree, model_registry, pane as mux_pane, pane_records_mut, window as mux_window,
};
use crate::mux::window::{LayoutGeometry, PaneFlags};
use crate::queue::WaitState;
use crate::server::server_state::ServerState;
use crate::server::terminal_viewport;
use crate::server::window_menu::display_menu;
use crate::server::{ServerBorrow, ServerIo};
use crate::tmux_transport::{PeerId, Peers};
use crate::tty::driver::{TtyEventReceiver, TtyEventSender, tty_event_channel};
use crate::ui::overlay::menu::{Menu, MenuDisplayOptions, MenuFlags};
use crate::ui::test_support as U;
use crate::ui::test_support::UiFixture;
use bstr::BString;

/// The ui fixture's stores plus the three the server bundle adds (control state, wait-for state, server state).
/// Scenes are built with the real server use cases; the I/O half is the separate [`ServerIoFixture`].
pub struct ServerFixture {
    ui: UiFixture,
    controls: ControlStore,
    wait: WaitState,
    state: ServerState,
}

/// The outbound half a role driver holds beside the root: the client layer's peer table and process I/O, plus the
/// terminal event route. Separate from [`ServerFixture`] so a test holds the server bundle and the I/O view at once.
pub struct ServerIoFixture {
    clients: ClientIoFixture,
    tty_events: TtyEventSender,
    // Retain the receiving half so the terminal event route stays open.
    _tty_receiver: TtyEventReceiver,
}

impl ServerFixture {
    /// Fresh stores without option defaults, as an empty role root starts them.
    pub fn new() -> Self {
        Self {
            ui: UiFixture::new(),
            controls: ControlStore::new(),
            wait: WaitState::new(),
            state: ServerState::new(),
        }
    }

    /// The server bundle over this fixture's stores, assembled as the role root assembles it.
    pub fn borrow(&self) -> ServerBorrow<'_> {
        ServerBorrow::new(
            self.ui
                .borrow(),
            &self.controls,
            &self.wait,
            &self.state,
        )
    }

    /// The ui fixture below, for its client, mux and emulator steps.
    pub fn ui(&self) -> &UiFixture {
        &self.ui
    }
}

impl ServerIoFixture {
    /// An empty peer table and process I/O with a fresh terminal event route. No tasks are spawned.
    pub fn new() -> Self {
        let (tty_events, tty_receiver) = tty_event_channel();
        Self {
            clients: ClientIoFixture::new(),
            tty_events,
            _tty_receiver: tty_receiver,
        }
    }

    /// The server I/O view a role driver lends, without application state.
    pub fn io_context(&mut self) -> ServerIo<'_> {
        self.io_context_and_peers()
            .0
    }

    /// The server I/O view and the peer table at once, as the role driver splits them.
    pub fn io_context_and_peers(&mut self) -> (ServerIo<'_>, &mut Peers) {
        let (process, files, peers) = self
            .clients
            .parts();
        (ServerIo::new(process, &self.tty_events, files), peers)
    }

    /// Adopts a connected client socket the way the server adopts its starting client: the client layer's creation
    /// with its peer, then the server's presentation setup. Requires an entered runtime.
    pub fn connect(&mut self, server: &ServerFixture, fd: OwnedFd) -> ClientKey {
        let (mut io, peers) = self.io_context_and_peers();
        let key = crate::client::create_client_from_fd(
            server
                .borrow()
                .clients(),
            fd,
            peers,
            io.process_io(),
        );
        crate::server::client_lifecycle::initialize_view(server.borrow(), key);
        key
    }

    /// Identifies a registered client the way a client process with a terminal does (`MSG_IDENTIFY_STDIN` carrying
    /// `stdin`, then `MSG_IDENTIFY_DONE`), with the steps the connection's DONE runs in its order: commit the identity,
    /// install the terminal, resize, mark TERMINAL, client-created, paste expiry. Requires an entered runtime.
    ///
    /// # Panics
    /// Panics unless the client identifies as a terminal client with `EXIT` set: the connection then starts no
    /// configuration, which is the command layer's.
    pub fn identify_terminal(&mut self, server: &ServerFixture, key: ClientKey, stdin: OwnedFd) {
        use crate::client::{ClientIdentify, ClientView, IdentifiedClient};
        use crate::events::Notification;

        let server = server.borrow();
        let clients = server.clients();
        ClientIdentify::new(clients, key).stdin(Some(crate::runtime::witness::Descriptor::owned(stdin)));
        let view = ClientView::new(clients, key);
        let IdentifiedClient::Terminal(stdin) = ClientIdentify::new(clients, key).finish() else {
            panic!("the fixture identifies terminal clients only");
        };
        let mut io = self.io_context();
        let io = io.io();
        let terminal =
            crate::client::install_identified_terminal(&view, stdin, io).expect("fixture terminal opens");
        if let Some(terminal) = terminal {
            crate::server::client_terminal::resize(server, key, io.resources());
            terminal.finish(&view);
        }
        if view.read(|client| {
            client
                .flags()
                .intersects(ClientFlags::CONTROL | ClientFlags::TERMINAL)
        }) {
            crate::server::event_dispatch::fire(
                server,
                Notification::ClientCreated(crate::server::client_notification(server, key)),
            );
        }
        assert!(
            !crate::client::finish_identified_client(&view),
            "an identified fixture client without EXIT would start configuration"
        );
    }

    /// Writes only this peer's accepted output, as the role driver's `flush_peer` does for one peer.
    pub async fn flush_peer(&mut self, id: PeerId) -> std::io::Result<()> {
        self.clients
            .flush_outbound(id)
            .await
    }
}

/// The root `refresh_settings`: fills sparse emulator defaults, then runs the production maintenance path.
pub fn refresh_settings(server: ServerBorrow<'_>) {
    let mux = server.mux();
    // Step 1: sparse fixtures install only the options their original behavior test needed.
    for definition in OPTIONS_TABLE {
        if !definition
            .effects
            .contains(OptionEffects::EMULATOR_SETTINGS)
        {
            continue;
        }
        let (owner, store) = if definition
            .scope
            .contains(OptionScope::SERVER)
        {
            (
                OptionOwner::Global,
                mux.globals()
                    .global_options(),
            )
        } else {
            (
                OptionOwner::GlobalWindow,
                mux.globals()
                    .global_window_options(),
            )
        };
        let missing = server
            .formats()
            .options(owner)
            .with_entry(
                definition
                    .name
                    .as_bytes(),
                |entry| entry.is_none(),
            );
        if missing {
            store
                .borrow_mut()
                .set_default(definition, None);
        }
    }
    // Step 2: publish through the same global and per-pane fan-out as a production option commit.
    crate::server::option_changes::OptionChanges::new(server).refresh_emulator_settings();
}

/// The root `reply_parser`: registers a parser whose replies are retained for deterministic byte assertions.
pub fn reply_parser(server: ServerBorrow<'_>, owner: InputOwner) -> InputParserHandle {
    let handle = server.with_input(None, |input| InputParserHandle::new(input, owner));
    let emulator = server
        .ui()
        .emulator();
    emulator
        .with_input_parser(handle.owner(), crate::emulator::test_support::input::ReplyCapture::capture)
        .unwrap();
    handle
}

/// The root `registered_parser_count`: counts live parser registrations at a use-case boundary.
pub fn registered_parser_count(server: ServerBorrow<'_>) -> usize {
    server.with_input(None, |input| crate::emulator::test_support::input::parser_count(input.emulator()))
}

/// Builds the root `PaneFixture` scene, leaving option ownership and output transcripts to its caller.
pub fn build_pane_scene(server: ServerBorrow<'_>, client_count: usize) -> (PaneKey, Vec<ClientKey>) {
    let mux = server.mux();
    let globals = mux.globals();
    for definition in OPTIONS_TABLE {
        // Command defaults parse aliases and would re-enter the borrowed option store.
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
    globals
        .global_session_options()
        .borrow_mut()
        .set_number(b"status", 0);
    let window = crate::server::window_lifecycle::create_window(server, 20, 5, 0, 0);
    let pane = crate::server::pane_create::add_pane(server, window, None, 0, Default::default());
    crate::server::layout_fix::init(server, window, pane);
    let session = crate::server::session_lifecycle::create_session(
        server,
        SessionInit {
            prefix: None,
            name: Some(b"input-fixture"),
            cwd: None,
            environment: Box::default(),
            options: Box::new(crate::config::options::OptionStore::new(Some(OptionScope::SESSION))),
            termios: None,
        },
    );
    let link = crate::server::session_links::attach(server, session, window, 0).unwrap();
    mux.with_registry_mut(|registry| {
        registry
            .session_mut(session)
            .unwrap()
            .set_current_key(Some(link));
    });
    let clients: Vec<_> = (0..client_count)
        .map(|_| {
            let key = U::register_client(server.ui(), b"input-fixture", ClientFlags::TERMINAL, Some(session));
            let mut term = Box::new(crate::tty::test_support::term_caps::unregistered(b"test"));
            for capability in [
                b"cup=C%i%p1%d;%p2%d;".as_slice(),
                b"el=E",
                b"sgr0=Z",
                b"setaf=F%p1%d;",
                b"Sync=S%p1%d;",
                b"smcup=A",
                b"rmcup=a",
            ] {
                term.apply(capability, false);
            }
            server
                .clients()
                .with_clients_mut(|clients| {
                    let client = clients
                        .client_mut(key)
                        .unwrap();
                    let tty = client.tty_mut();
                    tty.set_size(
                        Size {
                            width: 20,
                            height: 5,
                        },
                        tty.cell_pixels(),
                    );
                    tty.install_term(term);
                });
            // The viewport covers the whole terminal; the redraw it requests has already run.
            terminal_viewport::update_client(server, key);
            server
                .clients()
                .with_clients_mut(|clients| {
                    clients
                        .client_mut(key)
                        .unwrap()
                        .apply_flags(ClientFlags::empty(), ClientFlags::ALL_REDRAW);
                });
            key
        })
        .collect();
    let parser = reply_parser(server, InputOwner::Pane(pane));
    mux.with_registry_and_screens_mut(|registry, screens| {
        let previous = screens
            .get_mut(pane)
            .unwrap()
            .install_input_parser(parser);
        assert!(previous.is_none());
        let pane = registry
            .pane_mut(pane)
            .unwrap();
        remove_flags(
            screens
                .get_mut(pane.model_key())
                .unwrap(),
            crate::emulator::pane_screens::ScreenFlags::REDRAW,
        );
    });
    (pane, clients)
}

/// Releases the root `PaneFixture` scene's parser and clients, preserving its parser-count checks.
pub fn release_pane_scene(server: ServerBorrow<'_>, pane: PaneKey, clients: &[ClientKey]) {
    let before = registered_parser_count(server);
    let parser = server
        .mux()
        .with_registry_and_screens_mut(|_, screens| {
            screens
                .get_mut(pane)
                .unwrap()
                .take_input_parser()
        });
    let expected = before - usize::from(parser.is_some());
    if let Some(parser) = parser {
        server.with_input(Some(pane), |input| parser.release(input));
    }
    assert_eq!(registered_parser_count(server), expected);
    for &client in clients {
        let owner = server
            .clients()
            .with_clients_mut(|clients| {
                assert!(clients.detach_client(client));
                assert_eq!(client_registry::unpin_client(clients, client), Ok(0));
                clients
                    .remove_client(client)
                    .unwrap()
            });
        drop(owner);
    }
}

/// The root `PaneFixture` over a server fixture, with cumulative in-memory terminal transcripts.
pub struct PaneFixture {
    options: ScreenOptions,
    pane: PaneKey,
    clients: Vec<ClientKey>,
    transcripts: RefCell<Vec<Vec<u8>>>,
}

impl PaneFixture {
    /// Builds the root pane scene with `client_count` terminal clients.
    pub fn new(client_count: usize) -> Self {
        let options = ScreenOptions::install();
        let (pane, clients) = build_pane_scene(
            options
                .fixture()
                .borrow(),
            client_count,
        );
        Self {
            options,
            pane,
            clients,
            transcripts: RefCell::new(vec![Vec::new(); client_count]),
        }
    }

    /// The server fixture that replaces the root fixture's `core()`.
    pub fn fixture(&self) -> &ServerFixture {
        self.options
            .fixture()
    }

    /// The scene's pane, as in the root fixture.
    pub fn pane(&self) -> PaneKey {
        self.pane
    }

    /// Parses bytes through the production pane-input path, as in the root fixture.
    pub fn parse(&self, bytes: &[u8]) {
        crate::server::pane_input::parse_buffer(
            self.fixture()
                .borrow(),
            self.pane,
            bytes,
        );
    }

    /// Takes the pane parser's captured replies, as in the root fixture.
    pub fn replies(&self) -> Vec<u8> {
        let server = self
            .fixture()
            .borrow();
        let owner = server
            .mux()
            .with_registry_and_screens(|_, screens| {
                screens
                    .get(self.pane)
                    .unwrap()
                    .input_parser_owner()
                    .unwrap()
            });
        let emulator = server
            .ui()
            .emulator();
        emulator
            .with_input_parser(owner, crate::emulator::test_support::input::ReplyCapture::take_replies)
            .unwrap()
    }

    /// Flushes the client's output and returns its cumulative transcript, as in the root fixture.
    pub fn tty_bytes(&self, index: usize) -> Vec<u8> {
        let written = client_tty::tty_bytes(
            self.fixture()
                .borrow()
                .clients(),
            self.clients[index],
        );
        let mut transcripts = self
            .transcripts
            .borrow_mut();
        transcripts[index].extend_from_slice(&written);
        transcripts[index].clone()
    }
}

impl Drop for PaneFixture {
    fn drop(&mut self) {
        release_pane_scene(
            self.fixture()
                .borrow(),
            self.pane,
            &self.clients,
        );
    }
}

/// The root `ScreenOptions` over a fresh server fixture, without the root's process-wide message lock.
pub struct ScreenOptions {
    fixture: ServerFixture,
}

impl ScreenOptions {
    /// Installs the root fixture's message-limit default and value, then the extended-keys default.
    pub fn install() -> Self {
        let fixture = ServerFixture::new();
        let globals = fixture
            .borrow()
            .mux()
            .globals();
        let global_options = globals.global_options();
        let definition = OptionDef::find(b"message-limit").expect("message-limit is a known option");
        global_options
            .borrow_mut()
            .set_default(definition, None);
        global_options
            .borrow_mut()
            .set_number(b"message-limit", 1000);
        let definition = OptionDef::find(b"extended-keys").expect("extended-keys is a known option");
        global_options
            .borrow_mut()
            .set_default(definition, None);
        Self {
            fixture,
        }
    }

    /// The server fixture that replaces the root fixture's `core()`.
    pub fn fixture(&self) -> &ServerFixture {
        &self.fixture
    }
}

/// The root `split_window`: sparse pane IDs 3/7, a horizontal split and the left pane active.
pub fn split_window(server: ServerBorrow<'_>, sx: u32, sy: u32) -> (WindowKey, PaneKey, PaneKey) {
    use crate::mux::test_support::{lay_out_split, pane_window, skip_pane_ids};

    let window_key = pane_window(
        server.mux(),
        Size {
            width: sx,
            height: sy,
        },
    );
    let [left, right] = [(); 2].map(|_| {
        server
            .mux()
            .with_registry_mut(skip_pane_ids);
        crate::server::pane_create::add_pane(
            server,
            window_key,
            None,
            0,
            crate::mux::spawn::SpawnFlags::FULLSIZE,
        )
    });
    server
        .mux()
        .with_registry_mut(|registry| lay_out_split(registry, window_key, [left, right], sx, sy));
    crate::server::layout_fix::fix_panes(server, window_key, None);
    (window_key, left, right)
}

/// The root `add_float`: a floating leaf above `after`, raised over a zoomed pane.
pub fn add_float(server: ServerBorrow<'_>, window: WindowKey, after: PaneKey) -> PaneKey {
    let pane = crate::server::pane_create::add_pane(server, window, Some(after), 0, Default::default());
    let cell = server
        .mux()
        .with_registry_mut(|registry| {
            layout_floating_pane(
                registry
                    .window_mut(window)
                    .unwrap(),
                None,
                LayoutGeometry {
                    sx: 18,
                    sy: 6,
                    xoff: 4,
                    yoff: 2,
                },
            )
        });
    crate::server::layout_fix::assign_pane(server, window, cell, pane, false);
    server
        .mux()
        .with_registry_mut(|registry| {
            registry
                .pane_mut(pane)
                .unwrap()
                .insert_flags(PaneFlags::FLOATOVERZOOM);
            registry
                .window_mut(window)
                .unwrap()
                .move_pane_in_z_order(pane, 0);
        });
    pane
}

/// The root `window_with_pane`: a server-created 80×24 window and one pane, without a process record.
pub fn window_with_pane(server: ServerBorrow<'_>) -> (WindowKey, PaneKey) {
    let mux = server.mux();
    let globals = mux.globals();
    for name in
        [b"pane-scrollbars".as_slice(), b"pane-scrollbars-position", b"monitor-silence", b"monitor-activity"]
    {
        globals
            .global_window_options()
            .borrow_mut()
            .set_default(OptionDef::find(name).unwrap(), None);
    }
    globals
        .global_options()
        .borrow_mut()
        .set_default(OptionDef::find(b"extended-keys").unwrap(), None);
    let window = crate::server::window_lifecycle::create_window(server, 80, 24, 0, 0);
    let pane = mux.with_registry_and_screens_mut(|registry, records| {
        let settings = crate::mux::emulator_settings::default_emulator_settings().window_defaults;
        let (pane, screens, _, _) = mux_pane::new(mux, window, 80, 24, settings);
        let pane = pane_records_mut::create_pane(registry, pane);
        records
            .register(pane, screens)
            .unwrap();
        let window = registry
            .window_mut(window)
            .unwrap();
        window.insert_pane_at(0, 0, pane);
        let root = layout_tree::create(window.layout_mut(), None);
        window
            .layout_mut()
            .set_size(root, 80, 24, 0, 0);
        layout_tree::make_leaf(window.layout_mut(), root, pane);
        mux_window::set_layout_root(window, Some(root));
        registry
            .pane_mut(pane)
            .unwrap()
            .set_layout_cell(Some(root));
        pane
    });
    server
        .ui()
        .panes()
        .register(pane);
    (window, pane)
}

/// The root `install_menu`: displays a menu for a new client and observes its completion.
pub fn install_menu(server: ServerBorrow<'_>, window: WindowKey, callback: menu_probe::Observer) {
    let client = U::register_client(server.ui(), b"menu-lifecycle", ClientFlags::empty(), None);
    let target = ResolvedTarget {
        window: Some(window),
        ..ResolvedTarget::ZEROED
    };
    assert_eq!(
        display_menu(
            server,
            Menu::new(
                server
                    .mux()
                    .widths(),
                b"lifecycle"
            ),
            client,
            MenuDisplayOptions {
                flags: MenuFlags::empty(),
                starting_choice: -1,
                event: None,
                position: Point::default(),
                lines: BoxLines::BOX_LINES_SINGLE,
                styles: [None; 3],
                target: Some(&target),
                callback: Some(menu_probe::completion(callback)),
            },
        ),
        Some(())
    );
}

/// The root `client_tty` fixtures over server inputs, with the same shared terminal transport registration.
pub mod client_tty {
    use crate::client::ClientBorrow;
    use crate::deadline::DeadlineOwner;
    use crate::kernel::client_flags::ClientFlags;
    use crate::kernel::model_key::ClientKey;
    use crate::runtime::flow::TransportProgress;
    use crate::runtime::test_support;
    use crate::server::test_support::ServerFixture;
    use crate::tty::Tty;
    use std::rc::Rc;

    /// The root `client_tty::Fixture`, with a server fixture replacing the root owner.
    pub struct Fixture {
        fixture: ServerFixture,
        tty: Box<Tty>,
        client: ClientKey,
    }

    impl Fixture {
        /// Builds the root fixture's registered client and standalone terminal on a fresh server fixture.
        pub fn new() -> Self {
            let fixture = ServerFixture::new();
            let key = crate::ui::test_support::register_client(
                fixture
                    .borrow()
                    .ui(),
                b"tty-deadline-test",
                ClientFlags::empty(),
                None,
            );
            let tty = connected_tty(
                fixture
                    .borrow()
                    .clients(),
                key,
            );
            Self {
                fixture,
                tty,
                client: key,
            }
        }

        /// The server fixture that replaces the root fixture's `core()`.
        pub fn fixture(&self) -> &ServerFixture {
            &self.fixture
        }

        /// The registered client identity, as in the root fixture.
        pub fn client_key(&self) -> ClientKey {
            self.client
        }

        /// Lends the fixture and standalone terminal together, as the root fixture's `with_tty` does.
        pub fn with_tty<R>(&mut self, use_tty: impl FnOnce(&ServerFixture, &mut Tty) -> R) -> R {
            use_tty(&self.fixture, &mut self.tty)
        }

        /// The standalone terminal, as in the root fixture.
        pub fn tty(&self) -> &Tty {
            &self.tty
        }

        /// Lends registered terminal fields for setup and assertions, as in the root fixture.
        pub fn with_registered_tty<R>(&self, use_tty: impl FnOnce(&mut Tty) -> R) -> R {
            self.fixture
                .borrow()
                .clients()
                .with_clients_mut(|clients| {
                    use_tty(
                        clients
                            .client_mut(self.client)
                            .unwrap()
                            .tty_mut(),
                    )
                })
        }

        /// The terminal deadline owner, as in the root fixture.
        pub fn owner(&self) -> DeadlineOwner {
            self.tty
                .native()
                .deadline_owner()
                .expect("test TTY has no resource epoch")
        }
    }

    /// The root fixture's terminal construction: both terminals share the same identity and resource epoch.
    pub fn connected_tty(clients: ClientBorrow<'_>, key: ClientKey) -> Box<Tty> {
        let handle = clients.root();
        let mut tty = Box::new(crate::tty::test_support::tty::new());
        tty.set_client_identity(handle, key);
        let resource = test_support::resource(1);
        let source = test_support::resource_epoch(resource, test_support::INITIAL_EPOCH);
        let progress = Rc::new(TransportProgress::default());
        tty.native_mut()
            .register(source, Rc::clone(&progress));
        clients.with_clients_mut(|clients| {
            let terminal = clients
                .client_mut(key)
                .unwrap()
                .tty_mut();
            terminal.set_client_identity(handle, key);
            terminal
                .native_mut()
                .register(source, progress);
        });
        tty
    }

    /// The root `client_tty::tty_bytes`: flushes queued output outside the registry borrow.
    pub fn tty_bytes(clients: ClientBorrow<'_>, key: ClientKey) -> Vec<u8> {
        crate::tty::test_support::flush_output(|submit| {
            clients.with_clients_mut(|clients| {
                let client = clients
                    .client_mut(key)
                    .expect("TTY output client");
                submit(client.tty_mut())
            })
        })
    }
}

/// The root `formats::tree`: a targetless tree over the server's live presentation inputs.
pub fn format_tree(server: ServerBorrow<'_>) -> Box<FormatTree<'_>> {
    FormatTree::new_no_jobs(server.formats(), None, None, FormatTag::None, FormatFlags::empty())
}

/// The root `control` fixtures over the server's client views and control store.
pub mod control {
    use crate::kernel::client_flags::ClientFlags;
    use crate::kernel::model_key::ClientKey;
    use crate::server::ServerBorrow;

    /// The root `control::queued_client`: a registered client whose output waits behind one pane block.
    pub fn queued_client(server: ServerBorrow<'_>) -> ClientKey {
        let key = crate::ui::test_support::register_client(
            server.ui(),
            b"control-ordering",
            ClientFlags::empty(),
            None,
        );
        crate::control::test_support::install_queued(server.control(), key);
        key
    }

    /// The root `control::replies`: queued reply bytes in public protocol production order.
    pub fn replies(server: ServerBorrow<'_>, client: ClientKey) -> Vec<Vec<u8>> {
        crate::control::test_support::reply_lines(
            server.clients(),
            server
                .control()
                .store(),
            client,
        )
    }
}

/// The root `clients::session`: a named registered session with status and locking disabled.
pub fn session(server: ServerBorrow<'_>, name: &[u8]) -> SessionKey {
    let mut options = Box::new(crate::config::options::OptionStore::new(Some(OptionScope::SESSION)));
    options.set_number(b"status", 0);
    options.set_number(b"lock-after-time", 0);
    let key = crate::server::session_lifecycle::create_session(
        server,
        SessionInit {
            prefix: None,
            name: Some(name),
            cwd: None,
            environment: Box::default(),
            options,
            termios: None,
        },
    );
    server
        .mux()
        .with_registry_mut(|registry| model_registry::unpin_session(registry, key))
        .unwrap();
    key
}

/// The root `RegisteredSession` release: removes its deadline, pins and storage in that order.
pub fn release_session(mux: MuxBorrow<'_>, key: SessionKey) {
    mux.deadlines()
        .remove_owner(DeadlineOwner::Session(key));
    let _ = mux.with_registry_mut(|registry| {
        while let Some(pins) = model_registry::session_pins(registry, key) {
            if pins == 0 {
                break;
            }
            model_registry::unpin_session(registry, key).expect("failed to release test session pin");
        }
        model_registry::remove_session(registry, key)
    });
}

/// The root `RegisteredSession` over an owned server fixture, with the same release on drop.
pub struct RegisteredSession {
    fixture: ServerFixture,
    session_key: SessionKey,
}

impl RegisteredSession {
    /// Registers the root fixture's session with `attached` clients on a fresh server fixture.
    pub fn new(attached: u32) -> Self {
        let fixture = ServerFixture::new();
        let key = crate::mux::test_support::insert_session(
            fixture
                .borrow()
                .mux(),
            attached,
        );
        Self {
            fixture,
            session_key: key,
        }
    }

    /// The server fixture that replaces the root fixture's `core()`.
    pub fn fixture(&self) -> &ServerFixture {
        &self.fixture
    }

    /// The registered session identity, as in the root fixture.
    pub fn key(&self) -> SessionKey {
        self.session_key
    }
}

impl Drop for RegisteredSession {
    fn drop(&mut self) {
        release_session(
            self.fixture
                .borrow()
                .mux(),
            self.session_key,
        );
    }
}

/// The terminal-reply-only form of the root `terminal_input_next`, without command-layer key dispatch.
pub fn terminal_input_next(server: ServerBorrow<'_>, client: ClientKey) -> bool {
    let Some(step) = server.with_terminal_input(client, |input| input.prepare()) else {
        return false;
    };
    let (event, drain) = step.into_parts();
    assert!(
        event.is_none(),
        "server fixtures feed terminal replies, not keys: key dispatch is the command layer's"
    );
    server.with_terminal_input(client, |input| input.finish(drain));
    true
}

/// The command-layer root `window` fixture: a registered window with non-command option defaults installed.
pub fn window(server: ServerBorrow<'_>, size: Size) -> WindowKey {
    crate::config::test_support::install_non_command_defaults(
        server
            .mux()
            .globals(),
    );
    crate::server::window_lifecycle::create_window(server, size.width, size.height, 0, 0)
}

/// The command-layer root `link_window`: three indexed panes, first active and second remembered as last.
pub fn link_window(server: ServerBorrow<'_>, session: SessionKey, index: i32, name: &[u8]) -> WinLinkKey {
    let window = window(
        server,
        Size {
            width: 80,
            height: 24,
        },
    );
    let mut previous = None;
    for _ in 0..3 {
        previous = Some(crate::server::pane_create::add_pane(server, window, previous, 0, Default::default()));
    }
    server
        .mux()
        .with_registry_mut(|registry| {
            let state = registry
                .window_mut(window)
                .unwrap();
            state.rename(BString::from(name));
            state
                .options_mut()
                .set_number(b"pane-base-index", 1);
            state
                .options_mut()
                .set_number(b"pane-border-status", 0);
            let first = state.panes()[0];
            let second = state.panes()[1];
            state.set_active(Some(first));
            crate::mux::test_support::window::last_panes_mut(state).push(second);
        });
    let link = crate::server::session_links::attach(server, session, window, index).unwrap();
    server
        .mux()
        .with_registry_mut(|registry| {
            let owner = registry
                .session_mut(session)
                .unwrap();
            if owner
                .current_key()
                .is_none()
            {
                owner.set_current_key(Some(link));
            }
        });
    link
}

/// Editor completion observers: ui stores a probe's observer type-erased, and the server's editor completion (and
/// command's delivery) runs it with the server's inputs, so the observer's type lives here.
pub mod editor_probe {
    use crate::server::ServerBorrow;
    use crate::ui::pane::EditorContinuation;
    use crate::ui::pane::editor_completion::probe::EditorProbe;

    /// The completion observer an editor probe carries: the completing role's server inputs and the editor's bytes.
    pub type Observer = Box<dyn FnOnce(ServerBorrow<'_>, Vec<u8>)>;

    /// A probe completion running `callback` once with the delivered bytes.
    pub fn completion(callback: impl FnOnce(ServerBorrow<'_>, Vec<u8>) + 'static) -> EditorContinuation {
        let observer: Observer = Box::new(callback);
        EditorContinuation::Probe(EditorProbe::new(Box::new(observer)))
    }

    /// Runs an editor probe's observer.
    ///
    /// # Panics
    /// Panics if the probe was not built by `completion`: a completion without an observer would silently drop the
    /// test's observation.
    pub fn run(server: ServerBorrow<'_>, bytes: Vec<u8>, probe: EditorProbe) {
        let Ok(observer) = probe
            .into_inner()
            .downcast::<Observer>()
        else {
            panic!("editor probe without a server observer");
        };
        observer(server, bytes);
    }
}

/// Menu completion observers: ui stores a probe's observer type-erased, and command's key dispatch runs it with the
/// server's inputs, so the observer's type lives here.
pub mod menu_probe {
    use crate::kernel::key::Key;
    use crate::server::ServerBorrow;
    use crate::ui::overlay::MenuContinuation;
    use crate::ui::overlay::probe::MenuProbe;
    use std::any::Any;

    /// The completion observer a menu probe carries: the selection's server inputs (`None` on cancellation), row
    /// index and key.
    pub type Observer = Box<dyn FnOnce(Option<ServerBorrow<'_>>, u32, Key)>;

    /// A probe completion running `callback` once, on selection or on cancellation.
    pub fn completion(callback: impl FnOnce(Option<ServerBorrow<'_>>, u32, Key) + 'static) -> MenuContinuation {
        let observer: Observer = Box::new(callback);
        MenuContinuation::Probe(MenuProbe::new(Box::new(observer), cancel))
    }

    /// Runs a selected menu's observer with the dispatching role's server inputs.
    ///
    /// # Panics
    /// Panics if the probe was not built by `completion`: a selection without an observer would silently drop the
    /// test's observation.
    pub fn run(server: ServerBorrow<'_>, probe: MenuProbe, index: u32, key: Key) {
        observer(probe.into_inner())(Some(server), index, key);
    }

    /// The cancellation ui runs: the observer sees no server, the out-of-range index and no key.
    fn cancel(observer: Box<dyn Any>) {
        self::observer(observer)(None, u32::MAX, Key::NONE);
    }

    /// Recovers the observer `completion` stored.
    fn observer(stored: Box<dyn Any>) -> Observer {
        match stored.downcast::<Observer>() {
            Ok(observer) => *observer,
            Err(_) => panic!("menu probe without a server observer"),
        }
    }
}

/// Synchronous event observers, run by `event_dispatch::fire` with the dispatching role's server inputs.
pub mod probe {
    use crate::events::probe::Probe;
    use crate::events::{Notification, SinkKind};
    use crate::server::ServerBorrow;
    use std::ops::Deref;

    /// One synchronous notification together with its role's live server inputs.
    /// Borrows both for one sink invocation; callbacks may re-enter dispatch because no registry borrow is held.
    pub struct EventContext<'a> {
        server: ServerBorrow<'a>,
        notification: &'a Notification,
    }

    impl<'a> EventContext<'a> {
        /// Copies this invocation's borrowed inputs without retaining an owner or borrowing a store.
        pub fn server(&self) -> ServerBorrow<'a> {
            self.server
        }
    }

    impl Deref for EventContext<'_> {
        type Target = Notification;

        fn deref(&self) -> &Self::Target {
            self.notification
        }
    }

    /// The observer a probe sink built by `sink` carries.
    type Observer = Box<dyn for<'a> Fn(&EventContext<'a>)>;

    /// Wraps a synchronous test observer as a typed event recipient.
    pub fn sink(callback: impl for<'c> Fn(&EventContext<'c>) + 'static) -> SinkKind {
        let observer: Observer = Box::new(callback);
        SinkKind::Probe(Probe::new(observer))
    }

    /// Runs a probe sink's observer for one notification.
    ///
    /// # Panics
    /// Panics if the probe was not built by `sink`: a dispatched probe without an observer would silently drop the
    /// test's observation.
    pub(crate) fn run(server: ServerBorrow<'_>, notification: &Notification, probe: &Probe) {
        let Some(observer) = probe.get::<Observer>() else {
            panic!("probe sink without a server observer");
        };
        observer(&EventContext {
            server,
            notification,
        });
    }
}

/// The terminal reset snapshot, whose type is private to the client terminal use cases, and a named forwarder to
/// the server-only terminal discovery.
pub mod client_terminal {
    use crate::kernel::model_key::ClientKey;
    use crate::server::ServerBorrow;
    use crate::tty::term::TermCaps;
    use bstr::BString;

    pub use crate::server::client_terminal::test_hooks::ResetProbe;

    /// Discovers capabilities from identified client data (`create_term`).
    pub fn create_term(
        server: ServerBorrow<'_>,
        key: ClientKey,
        name: &[u8],
        capabilities: &[BString],
    ) -> crate::kernel::error::Result<Box<TermCaps>> {
        crate::server::client_terminal::create_term(server, key, name, capabilities)
    }
}

/// Named forwarders to the wait-for release steps only the server calls.
pub mod wait_release {
    use crate::kernel::model_key::ClientKey;
    use crate::server::ServerBorrow;

    /// The wait-for cleanup of a lost client: its event waiters first, then its channel items.
    pub fn client_lost(server: ServerBorrow<'_>, client: ClientKey) {
        crate::server::wait_release::client_lost(server, client);
    }
}

/// Named forwarders to the client loss use cases, whose module is private to the server.
pub mod client_loss {
    use crate::kernel::model_key::ClientKey;
    use crate::server::ServerBorrow;

    /// `server_client_lost`.
    pub fn server_client_lost(server: ServerBorrow<'_>, key: ClientKey) {
        crate::server::client_loss::server_client_lost(server, key);
    }

    /// The configuration wait of a lost client (`cfg_client_lost`).
    pub fn cfg_client_lost(server: ServerBorrow<'_>, key: ClientKey) {
        crate::server::client_loss::cfg_client_lost(server, key);
    }
}

/// Named forwarder to the client loop's exit check, whose module is private to the server.
pub mod client_loop {
    use crate::kernel::model_key::ClientKey;
    use crate::server::ServerBorrow;

    /// `server_client_check_exit`.
    pub fn check_exit(server: ServerBorrow<'_>, key: ClientKey, force: bool) {
        crate::server::client_loop::check_exit(server, key, force);
    }
}

/// Named forwarder to the wait-for event sink's execution, whose module is private to the server.
pub mod wait_events {
    use crate::events::Notification;
    use crate::kernel::queue_item::QueueItemId;
    use crate::server::ServerBorrow;

    /// Runs the wait-for sink of `item` for one notification.
    pub fn handle(server: ServerBorrow<'_>, notification: &Notification, item: QueueItemId) {
        crate::server::wait_events::handle(server, notification, item);
    }
}

/// Named forwarders to window lifecycle steps only the server calls.
pub mod window_lifecycle {
    use crate::kernel::model_key::PaneKey;
    use crate::server::ServerBorrow;

    /// `window_pane_destroy` for one pane.
    pub fn destroy_pane(server: ServerBorrow<'_>, pane: PaneKey) {
        crate::server::window_lifecycle::destroy_pane(server, pane);
    }

    /// Frees every mode of one pane, as pane destruction does.
    pub fn free_pane_modes(server: ServerBorrow<'_>, pane: PaneKey) {
        crate::server::window_lifecycle::free_pane_modes(server, pane);
    }
}

/// Named forwarder to the editor abandonment only the server calls.
pub mod pane_editor {
    use crate::kernel::model_key::PaneKey;
    use crate::server::ServerBorrow;

    /// Abandons the pane's editor, as pane destruction does.
    pub fn abandon_editor(server: ServerBorrow<'_>, pane: PaneKey) {
        crate::server::pane_editor::abandon_editor(server, pane);
    }
}

/// Named forwarder to the server I/O view's terminal resource split.
pub mod server_io {
    use crate::runtime::IoResources;
    use crate::runtime::flow::{DataEntrySender, IoTaskExit};
    use crate::server::ServerIo;
    use crate::tty::driver::TtyEventSender;
    use tokio::task::JoinSet;

    /// Splits terminal resources, routes and supervision (`ServerIo::tty_task_parts`).
    pub fn tty_task_parts<'s>(
        io: &'s mut ServerIo<'_>,
    ) -> (&'s mut IoResources, &'s TtyEventSender, &'s DataEntrySender, &'s mut JoinSet<IoTaskExit>) {
        io.tty_task_parts()
    }
}

/// Asserts that no event dispatch is in progress: a sink added and removed now is destroyed at once.
pub fn assert_idle_dispatch(events: crate::events::Events<'_>) {
    let owner = std::rc::Rc::new(());
    let released = std::rc::Rc::downgrade(&owner);
    let sink = events.add_sink(
        b"idle-dispatch-probe",
        probe::sink(move |_| {
            let _keep_owner = &owner;
        }),
    );
    events.remove_sink(sink);
    assert!(
        released
            .upgrade()
            .is_none(),
        "an active dispatch deferred sink destruction"
    );
}
