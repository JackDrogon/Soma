//! `queue::queues` rules witnessed through real command effects.

use std::rc::Rc;

use soma_command::queue::executor::Executor;
use soma_command::queue::queues::CommandQueues;
use soma_events::payload::notification::Notification;
use soma_events::payload::notification_data::NotificationData;
use soma_kernel::key::key::Key;
use soma_kernel::key_event::KeyEvent;
use soma_kernel::queue_item::QueueFlow;
use soma_language::cmd_list::CmdList;
use soma_language::command_id::CommandId;
use soma_queue::queue_item_batch::cmdq_get_command;
use soma_queue::queue_owner::QueueOwner;
use soma_server::event_dispatch;

use crate::table;
use crate::test_fixtures::mock;

static EXECUTOR: Executor = Executor::new(
    |id, command, context| {
        if id != CommandId::StartServer {
            return mock::handler(id, command, context);
        }
        let command = context.command_borrow();
        event_dispatch::fire(command.server(), Notification::custom(b"@running", NotificationData::new()));
        let mux = command.mux();
        let environment = mux
            .globals()
            .global_environment();
        assert!(
            environment
                .borrow()
                .find(b"RUNNING_HOOK")
                .is_none()
        );
        let list = CmdList::new(
            command
                .clients()
                .queue()
                .list_groups(),
            command
                .mux()
                .widths(),
        );
        let origin = command
            .clients()
            .admission()
            .append(None, cmdq_get_command(Rc::new(list), None));
        let mut payload = NotificationData::new();
        payload.set_queue_item(origin);
        event_dispatch::fire(command.server(), Notification::custom(b"@running", payload));
        assert!(
            environment
                .borrow()
                .find(b"RUNNING_HOOK")
                .is_some()
        );
        Ok(QueueFlow::Normal)
    },
    mock::continuation,
    mock::file_event,
    mock::prompt_input,
);

#[test]
fn queued_selection_uses_the_saved_synthetic_event_not_the_triggering_input() {
    use std::cell;

    use soma_command::queue::queues::cmdq_next;
    use soma_command::wait::wait_channels::WaitChannels;
    use soma_kernel::border::BoxLines;
    use soma_kernel::geometry::Point;
    use soma_kernel::mouse::{MouseEvent, mouse_button};
    use soma_server::window_menu::{close_menu as menu_close, display_menu as menu_display};
    use soma_test_harness::local_runtime::run_local as run_role;
    use soma_ui::overlay::menu::{
        Menu, MenuDisplayOptions, MenuFlags, MenuItemSpec, MenuKeyInput, MenuKeyOutcome, menu_key,
    };

    use crate::test_fixtures;
    use crate::test_fixtures::root::clients::{register_test_client_with_session, session};
    use crate::test_fixtures::{IoFixture, link_window};

    run_role(|| async {
        let owner = test_fixtures::production_core();
        let root = owner.shared_state();
        let core = root.as_ref();
        let mut driver = IoFixture::start(owner).unwrap();
        let session = session(core, b"menu-event");
        link_window(core.server_borrow(), session, 0, b"menu-event");
        let client = register_test_client_with_session(core, b"menu-event", session);
        let window = core
            .client_borrow()
            .with_registry_and_clients(|models, clients| {
                clients
                    .client_current_window(models, client)
                    .unwrap()
                    .key()
                    .unwrap()
            });
        let mouse = MouseEvent {
            valid: true,
            x: 7,
            y: 8,
            button: mouse_button::RIGHT,
            ..MouseEvent::default()
        };
        let trigger = KeyEvent {
            client: Some(client),
            key: Key::from_char('\r'),
            m: MouseEvent {
                x: 91,
                y: 92,
                ..mouse
            },
            bytes: Rc::from(b"trigger-input".as_slice()),
        };
        for mut opening in [
            None,
            Some(KeyEvent {
                client: Some(client),
                key: Key::from_char('m'),
                m: mouse,
                bytes: Rc::from(b"opening-input".as_slice()),
            }),
            Some(KeyEvent {
                m: mouse,
                ..KeyEvent::default()
            }),
        ] {
            let trace = cell::RefCell::new(Vec::new());
            let expected = match opening.as_ref() {
                Some(event) if event.key != Key::NONE => KeyEvent {
                    key: event.key,
                    m: event.m,
                    ..KeyEvent::default()
                },
                _ => KeyEvent::default(),
            };
            let mut menu = Menu::new(
                core.mux_borrow()
                    .widths(),
                b"event",
            );
            menu.add_item(
                core.ui_borrow(),
                MenuItemSpec {
                    name: b"choose",
                    key: Key::NONE,
                    command: Some(b"wait-for menu-event-trace"),
                },
                None,
                client,
                None,
            );
            assert_eq!(
                menu_display(
                    core.server_borrow(),
                    menu,
                    client,
                    MenuDisplayOptions {
                        flags: MenuFlags::NO_MOUSE,
                        starting_choice: 0,
                        event: opening
                            .as_ref()
                            .map(|event| MenuKeyInput {
                                key: event.key,
                                mouse: &event.m
                            }),
                        position: Point::default(),
                        lines: BoxLines::BOX_LINES_SINGLE,
                        styles: [None; 3],
                        target: None,
                        callback: None,
                    },
                ),
                Some(())
            );
            trace
                .borrow_mut()
                .push("installed");
            if let Some(event) = opening.as_mut() {
                assert_eq!(Rc::strong_count(&event.bytes), 1, "menu retains no opening byte owner");
                event.key = Key::from_char('x');
                event
                    .m
                    .x = 99;
            }

            let outcome = menu_key(
                core.ui_borrow(),
                window,
                MenuKeyInput {
                    key: trigger.key,
                    mouse: &trigger.m,
                },
            );
            let MenuKeyOutcome::Submit(submission) = outcome else {
                panic!("a command row without completion must be submitted");
            };
            trace
                .borrow_mut()
                .push("selected");
            // Act as the key dispatcher: queue the submission, then close.
            CommandQueues::new(core.command_borrow()).queue_menu_command(
                client,
                &submission.command,
                submission.target,
                submission.event,
            );
            menu_close(core.server_borrow(), window);
            assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
            // Wake the real command so its still-current item can be observed without a new queue port.
            WaitChannels::new(core.command_borrow()).signal(b"menu-event-trace");
            let store = core
                .client_borrow()
                .queue();
            let item = store
                .running(QueueOwner::Client(client))
                .expect("selected command waited on its channel");
            let saved = store.with_item(item, |item| {
                item.state()
                    .event()
                    .clone()
            });
            assert_eq!(saved, expected);
            assert_ne!(saved, trigger);
            assert!(
                saved
                    .client
                    .is_none()
            );
            assert!(
                saved
                    .bytes
                    .is_empty()
            );
            assert!(!Rc::ptr_eq(&saved.bytes, &trigger.bytes));
            trace
                .borrow_mut()
                .push("saved-event-observed");
            assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
            assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
            trace
                .borrow_mut()
                .push("drained");
            assert_eq!(*trace.borrow(), ["installed", "selected", "saved-event-observed", "drained"]);
        }
        driver
            .shutdown()
            .await
            .unwrap();
    })
    .unwrap();
}

mod explicit_run {
    use soma_command::queue::queues::cmdq_next;
    use soma_config::options::option_owner::OptionOwner;
    use soma_events::hooks::hooks::Hooks;

    #[test]
    fn fired_hook_keeps_its_snapshot_until_queued_execution() {
        use std::rc;

        use soma_command::parser;
        use soma_config::options;
        use soma_language::cmd_list;
        use soma_server::hook_invocations;
        use soma_test_harness::local_runtime;

        use crate::test_fixtures;
        local_runtime::run_local(|| async {
            let owner = test_fixtures::production_core();
            let core = owner.shared_state();
            let globals = core
                .mux_borrow()
                .globals();
            test_fixtures::initialize_options(core.mux_borrow());
            let original: rc::Rc<cmd_list::CmdList> = {
                let mut options = globals
                    .global_session_options()
                    .borrow_mut();
                let option =
                    options.entry_or_insert(options::option_def::OptionDef::find(b"alert-bell").unwrap());
                option
                    .array_set_command(
                        b"0",
                        parser::entry::parse(
                            core.command_borrow(),
                            b"set-option -sg @fired-hook original",
                            None,
                        )
                        .unwrap(),
                    )
                    .unwrap();
                option
                    .array_item_at(0)
                    .unwrap()
                    .command()
                    .unwrap()
            };
            let old = rc::Rc::downgrade(&original);
            drop(original);
            let anchor = core
                .client_borrow()
                .admission()
                .append(None, test_fixtures::empty_command(core.client_borrow()));
            if let Some(invocation) = Hooks::new(core.events_borrow()).run(anchor, b"alert-bell") {
                hook_invocations::execute(core.server_borrow(), invocation);
            }
            globals
                .global_session_options()
                .borrow_mut()
                .get_only_mut(b"alert-bell")
                .unwrap()
                .array_set_command(
                    b"0",
                    parser::entry::parse(core.command_borrow(), b"set-option -sg @fired-hook replacement", None)
                        .unwrap(),
                )
                .unwrap();
            assert_eq!(old.strong_count(), 1, "firing must have queued the original allocation");
            let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
            assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 2);
            assert_eq!(
                core.options(OptionOwner::Global)
                    .string(b"@fired-hook"),
                b"original"
            );
            assert!(
                old.upgrade()
                    .is_none(),
                "the fired snapshot must drop after execution"
            );
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }
}

mod queue_witnesses {
    use std::rc::Rc;

    use soma_command::queue::queues::{CommandQueues, cmdq_next};
    use soma_config::options::option_owner::OptionOwner;
    use soma_events::event_registry::SinkKind;
    use soma_events::events::Events;
    use soma_events::payload::notification::Notification;
    use soma_events::payload::notification_data::NotificationData;
    use soma_kernel::client_flags::ClientFlags;
    use soma_kernel::model_key;
    use soma_kernel::queue_item::QueueItemId;
    use soma_queue::queue_owner::QueueOwner;
    use soma_queue::queue_state::QueueState;
    use soma_server::event_dispatch::{self, SinkExecutor};
    use soma_server::server_borrow::ServerBorrow;
    use soma_test_harness::local_runtime::run_local as run_role;

    use crate::test_fixtures;
    use crate::test_fixtures::root::clients;
    use crate::test_fixtures::root::control::queued_client;
    use crate::test_fixtures::{CommandFixture, IoFixture};

    /// Installs a live fallback target and a buffered control client without transport I/O.
    fn control_target(core: &CommandFixture) -> model_key::ClientKey {
        test_fixtures::initialize_options(core.mux_borrow());
        let session = clients::session(core, b"hook-order");
        test_fixtures::link_window(core.server_borrow(), session, 0, b"hook-window");
        let client = queued_client(core);
        core.client_borrow()
            .with_registry_and_clients_mut(|models, clients| {
                let client = clients
                    .client_mut(client)
                    .unwrap();
                client.set_session(models.session(session));
                client.apply_flags(ClientFlags::CONTROL, ClientFlags::empty());
            });
        client
    }

    mod selection_and_origins {
        use std::rc::Rc;

        use soma_command::queue::queues::cmdq_next;
        use soma_config::options::option_def::OptionDef;
        use soma_config::options::option_owner::OptionOwner;
        use soma_events::events::Events;
        use soma_events::hooks::hooks::Hooks;
        use soma_queue::queue_item_batch::cmdq_get_command;
        use soma_queue::queue_state::{QueueState, QueueStateFlags};
        use soma_test_harness::local_runtime::run_local as run_role;

        use super::super::EXECUTOR;
        use super::control_target;
        use crate::test_fixtures::{CommandFixture, IoFixture};

        /// C inserts each sparse hook array entry after the preceding list's returned tail (hooks.c:183-193).
        #[test]
        fn sparse_hook_lists_use_the_previous_tail_before_the_existing_successor() {
            use soma_command::parser;
            use soma_server::hook_invocations;

            use crate::test_fixtures;
            run_role(|| async {
                let owner = test_fixtures::test_core();
                let core = owner.shared_state();
                control_target(&core);
                {
                    let globals = core
                        .mux_borrow()
                        .globals();
                    let mut options = globals
                        .global_session_options()
                        .borrow_mut();
                    let option = options.entry_or_insert(OptionDef::find(b"alert-bell").unwrap());
                    option
                        .array_set_command(
                            b"9",
                            parser::entry::parse(
                                core.command_borrow(),
                                b"set-buffer -ab tail D; set-buffer -ab tail E",
                                None,
                            )
                            .unwrap(),
                        )
                        .unwrap();
                    option
                        .array_set_command(
                            b"2",
                            parser::entry::parse(
                                core.command_borrow(),
                                b"set-buffer -ab tail B; set-buffer -ab tail C",
                                None,
                            )
                            .unwrap(),
                        )
                        .unwrap();
                }
                let anchor = core
                    .client_borrow()
                    .admission()
                    .append(
                        None,
                        cmdq_get_command(
                            parser::entry::parse(core.command_borrow(), b"set-buffer -b tail A", None).unwrap(),
                            None,
                        ),
                    );
                core.client_borrow()
                    .admission()
                    .append(
                        None,
                        cmdq_get_command(
                            parser::entry::parse(core.command_borrow(), b"set-buffer -ab tail F", None).unwrap(),
                            None,
                        ),
                    );
                if let Some(invocation) = Hooks::new(core.events_borrow()).run(anchor, b"alert-bell") {
                    hook_invocations::execute(core.server_borrow(), invocation);
                }
                let mut driver = IoFixture::start(owner).unwrap();
                assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 6);
                let buffers = core
                    .format_borrow()
                    .buffers();
                assert_eq!(
                    buffers
                        .get(b"tail")
                        .unwrap()
                        .data(),
                    b"ABCDEF"
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// C checks global running NOHOOKS only without an explicit payload queue origin (hooks.c:237-248).
        #[test]
        fn explicit_origin_wins_over_the_running_global_no_hooks_item() {
            use crate::test_fixtures;
            run_role(|| async {
                let owner = Rc::new(CommandFixture::with_executor(&EXECUTOR));
                let core = owner.shared_state();
                control_target(&core);
                let mux = core.mux_borrow();
                let globals = mux.globals();
                globals
                    .global_session_options()
                    .borrow_mut()
                    .set_string(b"@running", b"RUNNING_HOOK=visible; set-buffer -b running ran", false);
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_hook(b"@running");
                let list = test_fixtures::catalogue_list(core.client_borrow(), &[b"start-server"]);
                let state = Rc::new(QueueState::new(None, None, QueueStateFlags::NO_HOOKS));
                core.client_borrow()
                    .admission()
                    .append(None, cmdq_get_command(list, Some(state)));
                let mut driver = IoFixture::start(owner).unwrap();
                assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 3);
                let buffers = core
                    .format_borrow()
                    .buffers();
                assert_eq!(
                    buffers
                        .get(b"running")
                        .unwrap()
                        .data(),
                    b"ran"
                );
                core.options(OptionOwner::GlobalSession)
                    .with_entry(b"@running", |entry| {
                        assert_eq!(
                            entry
                                .unwrap()
                                .fire_count(),
                            1
                        )
                    });
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    mod payload_lifetime {
        /// C copies hook formats and control bytes without retaining the payload.
        #[test]
        fn queued_hook_and_control_bytes_leave_reference_counts_unchanged() {
            use soma_client::client_view::ClientView;
            use soma_command::parser;
            use soma_command::queue::queues::cmdq_next;
            use soma_config::options::option_def::OptionDef;
            use soma_config::options::option_owner::OptionOwner;
            use soma_control::control_clients::ControlClients;
            use soma_events::events::Events;
            use soma_kernel::model_key::ClientKey;
            use soma_kernel::target::ResolvedTarget;
            use soma_test_harness::local_runtime::run_local as run_role;

            use super::{CommandFixture, Notification, NotificationData, control_target};
            use crate::test_fixtures::IoFixture;
            use crate::test_fixtures::root::control::replies;

            fn rename_hook(core: &CommandFixture, command: &[u8]) {
                let globals = core
                    .mux_borrow()
                    .globals();
                let mut options = globals
                    .global_session_options()
                    .borrow_mut();
                options
                    .entry_or_insert(OptionDef::find(b"window-renamed").unwrap())
                    .array_set_command(b"0", parser::entry::parse(core.command_borrow(), command, None).unwrap())
                    .unwrap();
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_hook(b"window-renamed");
            }

            fn pin_counts(core: &CommandFixture, client: ClientKey, target: ResolvedTarget) -> [usize; 2] {
                let client = core
                    .client_borrow()
                    .with_clients(|clients| clients.client_pins(client))
                    .unwrap();
                core.mux_borrow()
                    .with_registry(|registry| {
                        [
                            client,
                            registry
                                .window_usage(
                                    target
                                        .window
                                        .unwrap(),
                                )
                                .unwrap()
                                .pins,
                        ]
                    })
            }

            use soma_server::event_dispatch;

            use crate::test_fixtures;
            run_role(|| async {
                let owner = test_fixtures::test_core();
                let core = owner.shared_state();
                let client = control_target(&core);
                let target = ClientView::new(core.client_borrow(), client).notification_target();
                ControlClients::new(core.control_borrow()).build_events();
                rename_hook(&core, b"set-option -sgF @payload-snapshot '#{hook_new_name}'");
                let mut driver = IoFixture::start(owner).unwrap();
                let baseline = pin_counts(&core, client, target);
                let target = ClientView::new(core.client_borrow(), client).notification_target();
                let mut payload = NotificationData::for_client(core.events_borrow(), client, target);
                payload.set(b"new_name", b"sampled");
                assert_eq!(pin_counts(&core, client, target), baseline, "payload construction took a pin");

                event_dispatch::fire(core.server_borrow(), Notification::WindowRenamed(payload));

                assert_eq!(pin_counts(&core, client, target), baseline, "a sink retained an object pin");
                core.options(OptionOwner::Global)
                    .with_entry(b"@payload-snapshot", |entry| assert!(entry.is_none()));
                let window_id = core
                    .mux_borrow()
                    .with_registry(|registry| {
                        registry
                            .window(
                                target
                                    .window
                                    .unwrap(),
                            )
                            .unwrap()
                            .id()
                    });
                let expected = [format!("%window-renamed {window_id} sampled").into_bytes()];
                assert_eq!(replies(&core, client), expected, "control output must remain queued as owned bytes");
                assert_eq!(
                    cmdq_next(core.command_borrow(), None, &mut driver.io_context()),
                    1,
                    "the hook must have been queued, not run"
                );
                assert_eq!(
                    core.options(OptionOwner::Global)
                        .string(b"@payload-snapshot"),
                    b"sampled"
                );
                assert_eq!(pin_counts(&core, client, target), baseline);
                assert_eq!(replies(&core, client), expected);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    static SINKS: SinkExecutor = SinkExecutor::new(
        event_dispatch::control,
        event_dispatch::hook_event,
        event_dispatch::hook_monitor,
        observe_raw_hook,
    );

    fn observe_raw_hook(server: ServerBorrow<'_>, notification: &Notification, item: QueueItemId) {
        let clients = server.clients();
        if notification.name() == b"@raw-order" {
            let environment = server
                .mux()
                .globals()
                .global_environment()
                .borrow();
            assert_eq!(
                environment
                    .find(b"HOOK_PARSE_ORDER")
                    .unwrap()
                    .value(),
                Some(bstr::BString::from(b"visible"))
            );
            server
                .formats()
                .options(OptionOwner::Global)
                .with_entry(b"@hook-executed", |entry| assert!(entry.is_none()));
        }
        clients
            .queue()
            .with_item(item, |item| {
                let state = item.state();
                let count = test_fixtures::recorded_runs(state, b"observed") + 1;
                state.add_format(b"observed", |value| {
                    value.bytes(
                        count
                            .to_string()
                            .as_bytes(),
                    )
                });
            });
    }

    /// C hooks_parse compiles raw user hooks synchronously before the next event sink (hooks.c:156-166).
    #[test]
    fn raw_hook_environment_is_visible_before_the_next_sink_but_commands_wait() {
        use soma_server::event_dispatch;

        use crate::test_fixtures;
        use crate::test_fixtures::release_command_item;
        run_role(|| async {
            let owner = Rc::new(CommandFixture::with_tables(&super::table::EXECUTOR, &SINKS));
            let core = owner.shared_state();
            test_fixtures::initialize_options(core.mux_borrow());
            let mut driver = IoFixture::start(owner).unwrap();
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_session_options()
                .borrow_mut()
                .set_string(
                    b"@raw-order",
                    b"HOOK_PARSE_ORDER=visible; set-option -sg @hook-executed yes",
                    false,
                );
            let events = Events::new(
                core.events_borrow()
                    .dispatch(),
            );
            events.add_hook(b"@raw-order");
            let observed = Rc::new(QueueState::default());
            let observer = core
                .client_borrow()
                .admission()
                .append(
                    None,
                    test_fixtures::recording_command(core.client_borrow(), Rc::clone(&observed), b"unused"),
                );
            let sink = events.add_sink(b"@raw-order", SinkKind::WaitFor(observer));
            let recursive = Rc::new(QueueState::default());
            let recursion_observer = core
                .client_borrow()
                .admission()
                .append(
                    None,
                    test_fixtures::recording_command(core.client_borrow(), Rc::clone(&recursive), b"unused"),
                );
            let after = events.add_sink(b"after-set-option", SinkKind::WaitFor(recursion_observer));

            event_dispatch::fire(
                core.server_borrow(),
                Notification::custom(b"@raw-order", NotificationData::new()),
            );

            assert_eq!(test_fixtures::recorded_runs(&observed, b"observed"), 1);
            let commands = core
                .client_borrow()
                .queue();
            for observer in [observer, recursion_observer] {
                commands.with_queue(QueueOwner::Global, |queue| queue.remove(observer));
            }
            assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
            assert_eq!(
                core.options(OptionOwner::Global)
                    .string(b"@hook-executed"),
                b"yes"
            );
            assert_eq!(
                test_fixtures::recorded_runs(&recursive, b"observed"),
                0,
                "hook commands must suppress recursive after-hooks"
            );
            events.remove_sink(after);
            events.remove_sink(sink);
            for observer in [observer, recursion_observer] {
                release_command_item(core.command_borrow(), commands.remove_item(observer));
            }
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    /// C cmdq_fire_command fires after/error hooks before closing guards, then cmdq_next prunes failed groups (cmd-queue.c:629-655,756-757).
    #[test]
    fn completion_hooks_precede_guards_and_failed_group_pruning() {
        use soma_command::queue::executor::Executor;
        use soma_control::control_clients::ControlClients;
        use soma_kernel::queue_item::QueueFlow;
        use soma_language::command_id::CommandId;
        use soma_queue::queue_item::QueueItemKind;

        use crate::test_fixtures::root::control::replies;
        use crate::test_fixtures::{mock, recorded_runs};

        static COMPLETION: Executor = Executor::new(
            |id, command, context| {
                if id != CommandId::WaitFor {
                    return mock::handler(id, command, context);
                }
                assert_eq!(recorded_runs(context.state(), b"hook"), 1);
                let buffer = command
                    .args()
                    .string(0)
                    .unwrap();
                let command = context.command_borrow();
                assert_eq!(
                    command
                        .formats()
                        .buffers()
                        .get(buffer)
                        .is_some(),
                    buffer != b"failure"
                );
                ControlClients::new(
                    command
                        .server()
                        .control(),
                )
                .context(
                    context
                        .client_key()
                        .unwrap(),
                )
                .write_fmt(|line| line.bytes(b"%tail"));
                Ok(QueueFlow::Normal)
            },
            mock::continuation,
            mock::file_event,
            mock::prompt_input,
        );
        static SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            event_dispatch::hook_event,
            event_dispatch::hook_monitor,
            |server, _, item| {
                let client = server
                    .clients()
                    .queue()
                    .with_item(item, |item| {
                        let QueueItemKind::Command {
                            list,
                            index,
                        } = item.kind()
                        else {
                            panic!("observer points to the queued tail command");
                        };
                        let buffer = list.commands()[*index]
                            .args()
                            .string(0)
                            .unwrap();
                        assert!(
                            server
                                .formats()
                                .buffers()
                                .get(buffer)
                                .is_none()
                        );
                        let state = item.state();
                        let runs = recorded_runs(state, b"hook") + 1;
                        state.add_format(b"hook", |value| {
                            value.bytes(
                                runs.to_string()
                                    .as_bytes(),
                            )
                        });
                        item.client()
                            .unwrap()
                    });
                // A raw output witness stays inside the open guard; notifications would be deferred.
                ControlClients::new(server.control())
                    .context(client)
                    .write_fmt(|line| line.bytes(b"%hook"));
            },
        );

        run_role(|| async {
            let owner = Rc::new(CommandFixture::with_tables(&COMPLETION, &SINKS));
            let core = owner.shared_state();
            let client = control_target(&core);
            let mut driver = IoFixture::start(owner).unwrap();
            for (command, hook, buffer, fails) in [
                (
                    b"set-option -sg @guard-test yes; set-buffer -b success ran".as_slice(),
                    b"after-set-option".as_slice(),
                    b"success".as_slice(),
                    false,
                ),
                (
                    b"delete-buffer -b absent; set-buffer -b failure forbidden".as_slice(),
                    b"command-error".as_slice(),
                    b"failure".as_slice(),
                    true,
                ),
            ] {
                let before = replies(&core, client).len();
                let observed = Rc::new(QueueState::default());
                CommandQueues::new(core.command_borrow()).submit_control_line(client, command);
                let tail = core
                    .client_borrow()
                    .admission()
                    .append(
                        Some(client),
                        test_fixtures::catalogue_command(
                            core.client_borrow(),
                            &[b"wait-for", buffer],
                            Some(Rc::clone(&observed)),
                        ),
                    );
                let sink = Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_sink(hook, SinkKind::WaitFor(tail));

                assert_eq!(
                    cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()),
                    if fails { 2 } else { 3 }
                );
                assert_eq!(recorded_runs(&observed, b"hook"), 1);
                let lines = replies(&core, client);
                let lines = &lines[before..];
                let identity = lines[0]
                    .strip_prefix(b"%begin ")
                    .unwrap();
                let hook_index = if fails { 2 } else { 1 };
                assert_eq!(lines[hook_index], b"%hook");
                let closing = if fails {
                    b"%error ".as_slice()
                } else {
                    b"%end ".as_slice()
                };
                assert_eq!(lines[hook_index + 1], [closing, identity].concat());
                assert_eq!(lines[lines.len() - 2], b"%tail", "tail runs only after the completed command guard");
                assert_eq!(lines.len(), if fails { 7 } else { 8 });
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .remove_sink(sink);
            }
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }
}
