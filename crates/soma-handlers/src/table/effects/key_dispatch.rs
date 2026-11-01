//! `interaction::key_dispatch` rules witnessed through real command effects.

use bstr::BString;
use soma_client::client_view::ClientView;
use soma_kernel::model_key::ClientKey;
use soma_tty::client_terminal::ClientTerminal;
use soma_tty::term::{TermDiscoveryInput, tty_term_create};

use crate::test_fixtures::CommandFixture;

/// Builds terminal capabilities through the public identification boundary.
fn install_terminal(core: &CommandFixture, client: ClientKey) {
    let capabilities =
        [BString::from("clear=clear"), BString::from("cup=C%i%p1%d;%p2%d;"), BString::from("Sync=S%p1%d;")];
    let mut terminal = ClientTerminal::new();
    let term = tty_term_create(
        core.client_borrow()
            .tty(),
        &mut terminal,
        TermDiscoveryInput {
            client_name: b"dispatch",
            name: b"test",
            capabilities: &capabilities,
            colorterm: None,
            configured_features: Vec::new(),
            overrides: Vec::new(),
        },
    )
    .term
    .unwrap();
    ClientView::new(core.client_borrow(), client).update(|client| {
        client
            .tty_mut()
            .install_term(term)
    });
}

mod binding_dispatch {
    use std::rc::Rc;

    use soma_client::client_view::remove_key_table;
    use soma_config::options::option_owner::OptionOwner;
    use soma_kernel::client_flags::ClientFlags;
    use soma_kernel::key::key::Key;
    use soma_language::cmd_list::CmdList;

    use super::install_terminal;
    use crate::table;
    use crate::test_fixtures::CommandFixture;

    /// C server-client.c:1507,1530 and key-bindings.c:173,336-340: dispatch pins the table only while it runs, so a
    /// table removed afterwards is freed (its attached user reset first) while the queue alone keeps the commands.
    #[test]
    fn dispatch_releases_a_retired_table_but_keeps_its_queued_commands() {
        use soma_client::client_view::ClientView;
        use soma_command::parser;
        use soma_command::queue::queues::cmdq_next;
        use soma_interaction::continuations;
        use soma_kernel::key_event::KeyEvent;
        use soma_queue::continuation::Continuation;
        use soma_runtime::runtime_startup;
        use soma_server::{layout_fix, pane_create, session_links, window_lifecycle};

        use crate::test_fixtures as command_test_support;
        use crate::test_fixtures::root::clients as test_fixtures;

        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = Rc::new(CommandFixture::with_executor(&table::EXECUTOR));
        let core = owner.shared_state();
        let mut driver = command_test_support::IoFixture::start(owner).unwrap();
        let clients = core.client_borrow();
        command_test_support::initialize_options(core.mux_borrow());
        let session = test_fixtures::session(&core, b"dispatch-pin");
        let window = window_lifecycle::create_window(core.server_borrow(), 20, 5, 0, 0);
        let pane = pane_create::add_pane(core.server_borrow(), window, None, 0, Default::default());
        layout_fix::init(core.server_borrow(), window, pane);
        let link = session_links::attach(core.server_borrow(), session, window, 0).unwrap();
        // Client-relative command targets require both the session's current link and the window's active pane.
        core.mux_borrow()
            .with_registry_mut(|models| {
                models
                    .window_mut(window)
                    .unwrap()
                    .set_active(Some(pane));
                models
                    .session_mut(session)
                    .unwrap()
                    .set_current_key(Some(link));
            });
        let client = test_fixtures::register_test_client_with_flags_and_session(
            &core,
            b"dispatch-pin",
            ClientFlags::ATTACHED,
            Some(session),
        );
        install_terminal(&core, client);
        let key = Key::from_char('x');
        let list =
            parser::entry::parse(core.command_borrow(), b"set-option -g @dispatch-hit yes", None).unwrap();
        let commands = Rc::downgrade(&list);
        clients
            .bindings()
            .add(
                core.format_borrow()
                    .characters(),
                b"dispatch-pin",
                key,
                None,
                false,
                Some(list),
            );
        // An undispatched binding has no queue owner: its lifetime witnesses the table's release.
        let unused = Rc::new(CmdList::new(
            clients
                .queue()
                .list_groups(),
            core.mux_borrow()
                .widths(),
        ));
        clients
            .bindings()
            .add(
                core.format_borrow()
                    .characters(),
                b"dispatch-pin",
                Key::from_char('y'),
                None,
                false,
                Some(Rc::clone(&unused)),
            );
        let allocation = Rc::downgrade(&unused);
        drop(unused);
        ClientView::new(clients, client).set_key_table(Some(b"dispatch-pin"));
        // The anchor carries the invoking client, as the production key callback's queue item does.
        let item = clients
            .admission()
            .append(Some(client), command_test_support::empty_command(core.client_borrow()));

        continuations::dispatch(
            core.command_borrow(),
            item,
            Continuation::DispatchKey {
                event: KeyEvent {
                    client: Some(client),
                    key,
                    ..Default::default()
                },
            },
            &mut driver.io_context(),
        )
        .unwrap();

        // The binding returned the client to its default table, so the removed table has no user left.
        assert!(
            allocation
                .upgrade()
                .is_some(),
            "the key table registry still owns the table"
        );
        remove_key_table(clients, b"dispatch-pin");
        assert!(
            allocation
                .upgrade()
                .is_none(),
            "dispatch released every temporary table pin"
        );
        assert_eq!(commands.strong_count(), 1, "the queue, not the freed table, retains the commands");
        assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 2);
        assert_eq!(
            core.options(OptionOwner::GlobalSession)
                .string(b"@dispatch-hit"),
            b"yes"
        );
        assert!(
            commands
                .upgrade()
                .is_none()
        );
    }
}

mod dispatch_witnesses {
    use std::os::unix::net::UnixStream;

    use soma_client::client_view::ClientView;
    use soma_command::queue::queues::cmdq_next;
    use soma_config::options::schema::OptionScope;
    use soma_config::options::table::OPTIONS_TABLE;
    use soma_interaction::key_dispatch::server_client_handle_key;
    use soma_kernel::border::BoxLines;
    use soma_kernel::client_flags::ClientFlags;
    use soma_kernel::geometry::{Point, Size};
    use soma_kernel::key::key::Key;
    use soma_kernel::key_event::KeyEvent;
    use soma_kernel::model_key::{ClientKey, PaneKey, WindowKey};
    use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;
    use soma_server::window_menu::display_menu as menu_display;
    use soma_server::{layout_fix, pane_create, session_links, terminal_viewport, window_lifecycle};
    use soma_ui::overlay::menu::{Menu, MenuDisplayOptions, MenuFlags, MenuItemSpec};

    use super::install_terminal;
    use crate::test_fixtures::CommandFixture;
    use crate::test_fixtures::root::clients as test_fixtures;

    /// Installs the non-command defaults needed by dispatch and its focus/redraw effects.
    fn default_options(core: &CommandFixture) {
        let globals = core
            .mux_borrow()
            .globals();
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

    /// Creates an attached input target with real geometry and the non-command option defaults.
    fn attached_target(core: &CommandFixture) -> (WindowKey, PaneKey, ClientKey) {
        default_options(core);
        let mux = core.mux_borrow();
        let window = window_lifecycle::create_window(core.server_borrow(), 20, 5, 0, 0);
        let pane = pane_create::add_pane(core.server_borrow(), window, None, 0, Default::default());
        layout_fix::init(core.server_borrow(), window, pane);
        mux.with_registry_mut(|models| {
            models
                .window_mut(window)
                .unwrap()
                .set_active(Some(pane))
        });
        let session = test_fixtures::session(core, b"dispatch");
        let link = session_links::attach(core.server_borrow(), session, window, 0).unwrap();
        mux.with_registry_mut(|models| {
            models
                .session_mut(session)
                .unwrap()
                .set_current_key(Some(link))
        });
        let client = test_fixtures::register_test_client_with_flags_and_session(
            core,
            b"dispatch",
            ClientFlags::TERMINAL,
            Some(session),
        );
        ClientView::new(core.client_borrow(), client).update(|client| {
            client
                .tty_mut()
                .set_size(
                    Size {
                        width: 20,
                        height: 5,
                    },
                    Size::default(),
                );
        });
        install_terminal(core, client);
        terminal_viewport::update_client(core.server_borrow(), client);
        ClientView::new(core.client_borrow(), client).set_key_table(None);
        (window, pane, client)
    }

    /// Retains a real application sink so capture and queued forwarding have observable byte counts.
    fn application_sink(core: &CommandFixture, pane: PaneKey) -> UnixStream {
        let (writer, reader) = UnixStream::pair().unwrap();
        core.mux_borrow()
            .with_pane_process_mut(pane, |record| {
                record
                    .io_mut()
                    .install_endpoint(NativeEndpoint::create(writer.into(), true, true));
            });
        reader
    }

    mod key_tables {
        use std::os::unix::net::UnixStream;
        use std::rc::Rc;

        use jiff::Timestamp;
        use soma_client::client_view::ClientView;
        use soma_command::parser;
        use soma_command::queue::queues::cmdq_next;
        use soma_config::options::option_owner::OptionOwner;
        use soma_deadline::deadline_kind::DeadlineKind;
        use soma_deadline::deadline_owner::DeadlineOwner;
        use soma_interaction::continuations;
        use soma_kernel::client_flags::ClientFlags;
        use soma_kernel::key::key::Key;
        use soma_kernel::key_event::KeyEvent;
        use soma_kernel::model_key::{ClientKey, PaneKey};
        use soma_kernel::queue_item::QueueFlow;
        use soma_queue::continuation::Continuation;
        use soma_runtime::runtime_startup;

        use super::{application_sink, attached_target};
        use crate::test_fixtures::{CommandFixture, IoFixture};
        use crate::{table, test_fixtures as command_test_support};

        struct DispatchFixture {
            core: Rc<CommandFixture>,
            driver: IoFixture,
            pane: PaneKey,
            client: ClientKey,
            _application: UnixStream,
        }

        /// Reuses the attached target and keeps its endpoint alive without servicing away pending bytes.
        fn with_dispatch(test: impl FnOnce(&mut DispatchFixture)) {
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let owner = Rc::new(CommandFixture::with_executor(&table::EXECUTOR));
            let core = owner.shared_state();
            let driver = IoFixture::start(owner).unwrap();
            let (_, pane, client) = attached_target(&core);
            let application = application_sink(&core, pane);
            let globals = core
                .mux_borrow()
                .globals();
            let options = globals.global_session_options();
            options
                .borrow_mut()
                .set_number(b"assume-paste-time", 0);
            options
                .borrow_mut()
                .set_number(b"repeat-time", 500);
            options
                .borrow_mut()
                .set_number(b"initial-repeat-time", 0);
            options
                .borrow_mut()
                .set_string(b"@hit", b"none", false);
            let server_options = globals.global_options();
            server_options
                .borrow_mut()
                .set_number(b"prefix-timeout", 0);
            test(&mut DispatchFixture {
                core,
                driver,
                pane,
                client,
                _application: application,
            });
        }

        impl DispatchFixture {
            fn view(&self) -> ClientView<'_> {
                ClientView::new(
                    self.core
                        .client_borrow(),
                    self.client,
                )
            }

            fn session_number(&self, name: &[u8], value: i64) {
                let globals = self
                    .core
                    .mux_borrow()
                    .globals();
                let options = globals.global_session_options();
                options
                    .borrow_mut()
                    .set_number(name, value);
            }

            fn bind(&self, table: &[u8], key: Key, repeat: bool, hit: &str) {
                let command = format!("set-option -g @hit {hit}");
                let list = parser::entry::parse(
                    self.core
                        .command_borrow(),
                    command.as_bytes(),
                    None,
                )
                .unwrap();
                let bindings = self
                    .core
                    .client_borrow()
                    .bindings();
                bindings.add(
                    self.core
                        .format_borrow()
                        .characters(),
                    table,
                    key,
                    None,
                    repeat,
                    Some(list),
                );
            }

            fn expire_prefix(&self) {
                let globals = self
                    .core
                    .mux_borrow()
                    .globals();
                let options = globals.global_options();
                options
                    .borrow_mut()
                    .set_number(b"prefix-timeout", 1);
                self.view()
                    .set_key_table(Some(b"prefix"));
                self.view()
                    .read(|client| {
                        let table = client
                            .key_table()
                            .unwrap()
                            .table();
                        table.set_activity_time(Timestamp::UNIX_EPOCH);
                    });
            }

            fn dispatch(&mut self, key: Key) {
                self.dispatch_event(KeyEvent {
                    key,
                    ..Default::default()
                });
            }

            /// Runs the key through the queue's `DispatchKey` continuation, as the production queue does.
            fn dispatch_event(&mut self, mut event: KeyEvent) {
                let admission = self
                    .core
                    .client_borrow()
                    .admission();
                let item = admission.append(
                    Some(self.client),
                    command_test_support::empty_command(
                        self.core
                            .client_borrow(),
                    ),
                );
                event.client = Some(self.client);
                let command = self
                    .core
                    .command_borrow();
                assert_eq!(
                    continuations::dispatch(
                        command,
                        item,
                        Continuation::DispatchKey {
                            event,
                        },
                        &mut self
                            .driver
                            .io_context(),
                    )
                    .unwrap(),
                    QueueFlow::Normal
                );
            }

            fn assert_outcome(&mut self, table: &[u8], repeating: bool, hit: &[u8], bytes: usize, queued: u32) {
                self.view()
                    .read(|client| {
                        let selected = client
                            .key_table()
                            .unwrap()
                            .table();
                        assert_eq!(selected.name(), table);
                        assert_eq!(
                            client
                                .flags()
                                .contains(ClientFlags::REPEAT),
                            repeating
                        );
                    });
                assert_eq!(
                    self.core
                        .mux_borrow()
                        .with_pane_process(self.pane, |record| {
                            let endpoint = record
                                .io()
                                .endpoint()
                                .unwrap();
                            endpoint.pending_write_bytes()
                        }),
                    Some(bytes),
                    "unexpected bytes forwarded to the application"
                );
                assert_eq!(
                    self.core
                        .options(OptionOwner::GlobalSession)
                        .string(b"@hit"),
                    b"none",
                    "binding commands must be queued, not run inline"
                );
                assert_eq!(
                    cmdq_next(
                        self.core
                            .command_borrow(),
                        Some(self.client),
                        &mut self
                            .driver
                            .io_context()
                    ),
                    1 + queued,
                    "expected the anchor plus the selected binding only"
                );
                assert_eq!(
                    self.core
                        .options(OptionOwner::GlobalSession)
                        .string(b"@hit"),
                    hit
                );
            }
        }

        #[test]
        fn expired_prefix_retries_the_key_in_the_default_table() {
            with_dispatch(|fixture| {
                // Given conflicting bindings and an expired prefix table.
                let key = Key::from_char('x');
                fixture.bind(b"prefix", key, false, "prefix");
                fixture.bind(b"root", key, false, "root");
                fixture.expire_prefix();

                // When
                fixture.dispatch(key);

                // Then
                fixture.assert_outcome(b"root", false, b"root", 0, 1);
            });
        }

        #[test]
        fn repeating_binding_ignores_the_expired_prefix_timeout() {
            with_dispatch(|fixture| {
                // Given
                let key = Key::from_char('x');
                fixture.bind(b"prefix", key, true, "prefix");
                fixture.bind(b"root", key, false, "root");
                fixture.expire_prefix();
                fixture
                    .view()
                    .update(|client| client.set_repeating(true));

                // When
                fixture.dispatch(key);

                // Then
                fixture.assert_outcome(b"prefix", true, b"prefix", 0, 1);
            });
        }

        #[test]
        fn repeatable_binding_keeps_the_table_and_arms_the_repeat_deadline() {
            with_dispatch(|fixture| {
                // Given
                let key = Key::from_char('x');
                fixture.bind(b"prefix", key, true, "repeat");
                fixture
                    .view()
                    .set_key_table(Some(b"prefix"));
                // A separate share of the root, so the dispatch below can borrow the fixture mutably.
                let core = Rc::clone(&fixture.core);
                let deadlines = core
                    .mux_borrow()
                    .deadlines();
                assert!(
                    !deadlines.is_armed(DeadlineOwner::Client(fixture.client), DeadlineKind::ClientKeyRepeat)
                );

                // When
                fixture.dispatch(key);

                // Then
                assert!(
                    deadlines.is_armed(DeadlineOwner::Client(fixture.client), DeadlineKind::ClientKeyRepeat)
                );
                fixture.assert_outcome(b"prefix", true, b"repeat", 0, 1);
            });
        }

        #[test]
        fn nonrepeatable_binding_returns_to_the_default_table() {
            with_dispatch(|fixture| {
                // Given
                let key = Key::from_char('x');
                fixture.bind(b"prefix", key, false, "once");
                fixture
                    .view()
                    .set_key_table(Some(b"prefix"));

                // When
                fixture.dispatch(key);

                // Then
                // A separate share of the root, so the dispatch below can borrow the fixture mutably.
                let core = Rc::clone(&fixture.core);
                let deadlines = core
                    .mux_borrow()
                    .deadlines();
                assert!(
                    !deadlines.is_armed(DeadlineOwner::Client(fixture.client), DeadlineKind::ClientKeyRepeat)
                );
                fixture.assert_outcome(b"root", false, b"once", 0, 1);
            });
        }

        #[test]
        fn zero_repeat_time_disables_a_repeatable_binding() {
            with_dispatch(|fixture| {
                // Given
                let key = Key::from_char('x');
                fixture.bind(b"prefix", key, true, "once");
                fixture.session_number(b"repeat-time", 0);
                fixture
                    .view()
                    .set_key_table(Some(b"prefix"));
                fixture
                    .view()
                    .update(|client| client.set_repeating(true));

                // When
                fixture.dispatch(key);

                // Then
                // A separate share of the root, so the dispatch below can borrow the fixture mutably.
                let core = Rc::clone(&fixture.core);
                let deadlines = core
                    .mux_borrow()
                    .deadlines();
                assert!(
                    !deadlines.is_armed(DeadlineOwner::Client(fixture.client), DeadlineKind::ClientKeyRepeat)
                );
                fixture.assert_outcome(b"root", false, b"once", 0, 1);
            });
        }

        #[test]
        fn nonrepeatable_match_while_repeating_retries_the_default_binding() {
            with_dispatch(|fixture| {
                // Given
                let key = Key::from_char('x');
                fixture.bind(b"prefix", key, false, "prefix");
                fixture.bind(b"root", key, false, "root");
                fixture
                    .view()
                    .set_key_table(Some(b"prefix"));
                fixture
                    .view()
                    .update(|client| client.set_repeating(true));

                // When
                fixture.dispatch(key);

                // Then
                fixture.assert_outcome(b"root", false, b"root", 0, 1);
            });
        }

        #[test]
        fn any_binding_runs_when_the_exact_key_is_missing() {
            with_dispatch(|fixture| {
                // Given an Any binding that must win before retrying root.
                let key = Key::from_char('x');
                fixture.bind(b"prefix", Key::ANY, false, "any");
                fixture.bind(b"root", key, false, "root");
                fixture
                    .view()
                    .set_key_table(Some(b"prefix"));

                // When
                fixture.dispatch(key);

                // Then
                fixture.assert_outcome(b"root", false, b"any", 0, 1);
            });
        }

        #[test]
        fn missing_nondefault_binding_retries_the_default_table() {
            with_dispatch(|fixture| {
                // Given
                let key = Key::from_char('x');
                fixture.bind(b"root", key, false, "root");
                fixture
                    .view()
                    .set_key_table(Some(b"prefix"));

                // When
                fixture.dispatch(key);

                // Then
                fixture.assert_outcome(b"root", false, b"root", 0, 1);
            });
        }
    }

    /// C menu.c:553–562 appends a selected command row before server-client.c closes the menu;
    /// the dispatcher queues the returned submission, then closes, and nothing runs inline.
    #[test]
    fn a_selected_command_row_is_queued_before_the_menu_closes() {
        use std::rc::Rc;

        use soma_runtime::runtime_startup;

        use crate::{table, test_fixtures as command_test_support};
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = Rc::new(CommandFixture::with_executor(&table::EXECUTOR));
        let core = owner.shared_state();
        let ui = core.ui_borrow();
        let buffers = core
            .format_borrow()
            .buffers();
        let mut driver = command_test_support::IoFixture::start(owner).unwrap();
        let (window, _, client) = attached_target(&core);
        let mut menu = Menu::new(
            core.mux_borrow()
                .widths(),
            b"",
        );
        for key in ['x', 'y'] {
            menu.add_item(
                ui,
                MenuItemSpec {
                    name: b"choose",
                    key: Key::from_char(key),
                    command: Some(b"set-buffer -b menu-dispatch accepted"),
                },
                None,
                client,
                None,
            );
        }
        assert_eq!(
            menu_display(
                core.server_borrow(),
                menu,
                client,
                MenuDisplayOptions {
                    flags: MenuFlags::NO_MOUSE,
                    starting_choice: 0,
                    event: None,
                    position: Point::default(),
                    lines: BoxLines::BOX_LINES_NONE,
                    styles: [None; 3],
                    target: None,
                    callback: None,
                }
            ),
            Some(())
        );
        ClientView::new(core.client_borrow(), client).update(|client| {
            client.apply_flags(ClientFlags::empty(), ClientFlags::ALL_REDRAW);
        });
        let navigation = KeyEvent {
            key: Key::DOWN,
            ..KeyEvent::default()
        };
        // The open menu consumes the key before prompt or binding admission, so nothing is queued.
        assert_eq!(server_client_handle_key(core.command_borrow(), client, navigation, None), None);
        ui.with_window_ui(window, |ui| {
            assert!(
                ui.menu()
                    .is_some()
            );
        });
        assert!(ClientView::new(core.client_borrow(), client).read(|client| {
            client
                .flags()
                .contains(ClientFlags::REDRAW_MENU)
        }));
        let event = KeyEvent {
            key: Key::from_char('x'),
            ..KeyEvent::default()
        };

        assert_eq!(server_client_handle_key(core.command_borrow(), client, event, None), None);

        assert!(
            ui.with_window_ui(window, |ui| ui
                .menu()
                .is_none())
                .unwrap()
        );
        assert!(
            buffers
                .get(b"menu-dispatch")
                .is_none(),
            "the selected command must be queued, not run inline"
        );
        assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);
        assert_eq!(
            buffers
                .get(b"menu-dispatch")
                .unwrap()
                .data(),
            b"accepted"
        );
    }
}
