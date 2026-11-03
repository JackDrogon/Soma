//! `interaction::prompt` rules (`command_prompt`, `confirm`) witnessed through real command effects.

use std::rc::Rc;

use soma_client::exit_reply::ExitReply;
use soma_command::command_borrow::CommandBorrow;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdResult, Executor};
use soma_id::model_key::ClientKey;
use soma_id::queue_item::QueueFlow;
use soma_key::key::Key;
use soma_language::command::Command;
use soma_language::command_id::CommandId;

use crate::table::registration;
use crate::test_fixtures::{self, CommandFixture, mock, recorded_runs};

static EXECUTOR: Executor =
    Executor::new(command, mock::continuation, mock::prompt_input).with_async(|id| match id {
        CommandId::CommandPrompt | CommandId::ConfirmBefore => registration::async_command(id),
        _ => None,
    });

/// Witnesses tail ordering at the injected command boundary while real prompt handlers still execute.
fn command(id: CommandId, command: &Command, context: &mut CmdCtx<'_, '_>) -> CmdResult {
    if id != CommandId::WaitFor {
        return match id {
            CommandId::KillServer => mock::command(id, command, context),
            _ => mock::handler(id, command, context),
        };
    }
    let argument: Option<&[u8]> = command
        .args()
        .string(0)
        .map(AsRef::as_ref);
    match argument {
        Some(name @ (b"foreground" | b"background")) => {
            let command_pack = context.command_borrow();
            let background = name == b"background";
            let buffers = command_pack
                .formats()
                .buffers();
            assert_eq!(
                buffers
                    .get(name)
                    .is_some(),
                !background
            );
            assert_eq!(recorded_runs(context.state(), b"tail"), 0);
            context
                .state()
                .add_format(b"tail", |value| value.bytes(b"1"));
            Ok(QueueFlow::Normal)
        }
        Some(b"confirm-tail") => {
            let command = context.command_borrow();
            let client = context
                .client_key()
                .unwrap();
            assert!(
                command
                    .clients()
                    .with_clients(|clients| matches!(
                        clients
                            .client(client)
                            .unwrap()
                            .exit_reply(),
                        ExitReply::Exit {
                            status: 0,
                            ..
                        }
                    ))
            );
            let buffers = command
                .formats()
                .buffers();
            assert!(
                buffers
                    .get(b"confirm-order")
                    .is_some(),
                "confirmed work must precede the tail"
            );
            assert_eq!(recorded_runs(context.state(), b"tail"), 0);
            context
                .state()
                .add_format(b"tail", |value| value.bytes(b"1"));
            Ok(QueueFlow::Normal)
        }
        _ => mock::command(id, command, context),
    }
}

/// Builds initialized command stores with the ordering witness as their explicit executor.
fn test_core() -> Rc<CommandFixture> {
    let core = Rc::new(CommandFixture::with_executor(&EXECUTOR));
    test_fixtures::initialize_options(core.mux_borrow());
    core
}

/// Types `key` on the attached client through key dispatch, which hands it to the open status prompt, and returns
/// whether that client still has a status prompt afterwards (an answered prompt closes, a multipart one moves on).
fn status_key_keeps_prompt(command: CommandBorrow<'_>, client: ClientKey, key: Key) -> bool {
    use soma_interaction::key_dispatch::server_client_handle_key;
    use soma_key::key_event::KeyEvent;

    let event = KeyEvent {
        client: Some(client),
        key,
        ..KeyEvent::default()
    };
    // The prompt consumes the key, so dispatch queues nothing.
    assert_eq!(server_client_handle_key(command, client, event, None), None);
    command
        .ui()
        .with_client_view(client, |view| {
            view.prompt()
                .is_some()
        })
        .expect("the prompt client is registered")
}

mod command_prompt {

    mod queue_order {
        use std::rc::Rc;

        use soma_cell::geometry::Size;
        use soma_command::queue::queues::{CommandQueues, cmdq_next};
        use soma_id::model_key::ClientKey;
        use soma_key::key::Key;
        use soma_queue::queue_item_batch::cmdq_get_command;
        use soma_test_harness::local_runtime::run_local as run_role;
        use soma_ui::status::view::StatusView;

        use super::super::{status_key_keeps_prompt, test_core};
        use crate::test_fixtures;
        use crate::test_fixtures::root::clients;
        use crate::test_fixtures::root::clients::{register_test_client_with_session, session};
        use crate::test_fixtures::{CommandFixture, IoFixture, catalogue_command, recorded_runs};

        /// C cmd-command-prompt.c:213–249 updates the next prompt before expansion, then inserts or appends.
        #[test]
        fn multipart_updates_before_expansion_and_preserves_foreground_and_background_queue_positions() {
            use bstr::BString;
            use soma_client::client_flags::ClientFlags;
            use soma_client::client_view::ClientView;
            use soma_command::parser;
            use soma_queue::queue_owner::QueueOwner;
            use soma_queue::queue_state;
            use soma_tty::client_terminal::ClientTerminal;
            use soma_tty::term::{TermDiscoveryInput, tty_term_create};
            use soma_ui::redraw::screen_redraw::ScreenRedraw;

            use crate::test_fixtures;
            use crate::test_fixtures::root::clients;
            run_role(|| async {
                let owner = test_core();
                let core = owner.shared_state();
                let command = core.command_borrow();
                let clients = core.client_borrow();
                let ui = core.ui_borrow();
                let buffers = core
                    .format_borrow()
                    .buffers();
                let session = session(&core, b"multipart");
                test_fixtures::link_window(core.server_borrow(), session, 0, b"multipart");
                let client = register_test_client_with_session(&core, b"multipart", session);
                clients::install_status_deadline_orders(&core, client);
                let capabilities = [BString::from("clear=clear"), BString::from("cup=C%i%p1%d;%p2%d;")];
                let mut terminal = ClientTerminal::new();
                let term = tty_term_create(
                    clients.tty(),
                    &mut terminal,
                    TermDiscoveryInput {
                        client_name: b"multipart",
                        name: b"test",
                        capabilities: &capabilities,
                        colorterm: None,
                        configured_features: Vec::new(),
                        overrides: Vec::new(),
                    },
                )
                .term
                .unwrap();
                ui.with_client_and_view_mut(client, |client, view| {
                    let tty = client.tty_mut();
                    tty.install_term(term);
                    tty.set_size(
                        Size {
                            width: 80,
                            height: 24,
                        },
                        tty.cell_pixels(),
                    );
                    client.reset_status_entries();
                    view.status_line_mut()
                        .init(ui, 80);
                })
                .unwrap();
                let mut driver = IoFixture::start(owner).unwrap();
                for background in [false, true] {
                    let flag = if background { "-b" } else { "" };
                    let name = if background { "background" } else { "foreground" };
                    let text = format!(
                        "command-prompt {flag} -p first,second -I left,right \"set-buffer -b {name} '%1/%2'\""
                    );
                    let list = parser::entry::parse(command, text.as_bytes(), None).unwrap();
                    let queues = CommandQueues::new(command);
                    let item = clients
                        .admission()
                        .append(Some(client), cmdq_get_command(list, None));
                    assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 1);
                    assert_eq!(
                        clients.with_clients(|clients| clients.client_pins(client)),
                        Some(if background { 2 } else { 3 })
                    );
                    let tail_ran = Rc::new(queue_state::QueueState::default());
                    clients
                        .admission()
                        .append(
                            Some(client),
                            catalogue_command(
                                core.client_borrow(),
                                &[b"wait-for", name.as_bytes()],
                                Some(Rc::clone(&tail_ran)),
                            ),
                        );
                    // The first answer is handled and moves the prompt on to its second part.
                    assert!(status_key_keeps_prompt(command, client, Key::from_char('\r')));
                    assert!(
                        buffers
                            .get(name.as_bytes())
                            .is_none()
                    );
                    assert_eq!(
                        queues
                            .item(item)
                            .is_current(),
                        !background
                    );
                    ClientView::new(clients, client)
                        .update(|client| client.request_redraw_of(ClientFlags::REDRAW_STATUS));
                    ScreenRedraw::new(ui).screen(client);
                    let next_prompt = ui
                        .with_client_view(client, |view| {
                            let screen = view
                                .status_line()
                                .active_screen();
                            (0..12)
                                .flat_map(|x| {
                                    screen
                                        .grid()
                                        .view_cell(x, 0)
                                        .character
                                        .as_bytes()
                                        .to_vec()
                                })
                                .collect::<Vec<_>>()
                        })
                        .unwrap();
                    assert_eq!(next_prompt, b"second right");
                    assert_eq!(
                        clients.with_clients(|clients| clients.client_pins(client)),
                        Some(if background { 3 } else { 4 })
                    );
                    assert_eq!(
                        recorded_runs(&tail_ran, b"tail"),
                        0,
                        "the first answer must not expand or run queued commands"
                    );
                    if !background {
                        assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 0);
                        assert!(
                            queues
                                .item(item)
                                .is_current(),
                            "the first field must not wake the command"
                        );
                    }
                    // The last answer closes the prompt.
                    assert!(!status_key_keeps_prompt(command, client, Key::from_char('\r')));
                    assert_eq!(
                        clients
                            .queue()
                            .running(QueueOwner::Client(client)),
                        None,
                        "closing only records a wake; the queue polls the command on its next visit"
                    );
                    assert_eq!(
                        clients.with_clients(|clients| clients.client_pins(client)),
                        Some(if background { 3 } else { 4 }),
                        "prompt free released its prepared pin before queued work runs"
                    );
                    assert_eq!(
                        cmdq_next(command, Some(client), &mut driver.io_context()),
                        if background { 2 } else { 3 }
                    );
                    assert_eq!(
                        buffers
                            .get(name.as_bytes())
                            .unwrap()
                            .data(),
                        b"left/right"
                    );
                    assert_eq!(recorded_runs(&tail_ran, b"tail"), 1);
                    assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 0);
                    assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(1));
                }
                let invalid =
                    parser::entry::parse(command, b"command-prompt -T invalid-kind 'display-message %1'", None)
                        .unwrap();
                clients
                    .admission()
                    .append(Some(client), cmdq_get_command(invalid, None));
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 1);
                assert_eq!(
                    clients.with_clients(|clients| clients.client_pins(client)),
                    Some(1),
                    "configuration failure explicitly releases prepared state"
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Registers an attached client with an initialized 80x24 status line.
        fn status_client(core: &CommandFixture, name: &[u8]) -> ClientKey {
            let session = session(core, name);
            test_fixtures::link_window(core.server_borrow(), session, 0, name);
            let client = register_test_client_with_session(core, name, session);
            clients::install_status_deadline_orders(core, client);
            core.ui_borrow()
                .with_client_and_view_mut(client, |client, view| {
                    let tty = client.tty_mut();
                    tty.set_size(
                        Size {
                            width: 80,
                            height: 24,
                        },
                        tty.cell_pixels(),
                    );
                    client.reset_status_entries();
                    view.status_line_mut()
                        .init(core.ui_borrow(), 80);
                })
                .unwrap();
            client
        }

        /// C cmd-command-prompt.c:262–278 continues the waiting item and frees prepared state at prompt free.
        #[test]
        fn clearing_a_waiting_prompt_continues_once_and_returns_the_prepared_pin() {
            use soma_command::parser;
            use soma_queue::queue_owner::QueueOwner;
            use soma_queue::queue_state;

            use crate::test_fixtures;
            run_role(|| async {
                let owner = test_core();
                let core = owner.shared_state();
                let command = core.command_borrow();
                let clients = core.client_borrow();
                let client = status_client(&core, b"teardown");
                let mut driver = IoFixture::start(owner).unwrap();
                let list =
                    parser::entry::parse(command, b"command-prompt -p first 'set-buffer -b unwanted %1'", None)
                        .unwrap();
                let item = clients
                    .admission()
                    .append(Some(client), cmdq_get_command(list, None));
                let resumed = Rc::new(queue_state::QueueState::default());
                clients
                    .admission()
                    .append(
                        Some(client),
                        test_fixtures::recording_command(core.client_borrow(), Rc::clone(&resumed), b"resumed"),
                    );
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 1);
                assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(4));

                StatusView::new(core.ui_borrow()).clear_prompt(client);

                assert_eq!(
                    clients.with_clients(|clients| clients.client_pins(client)),
                    Some(3),
                    "prompt free returns the prepared pin"
                );
                assert_eq!(
                    clients
                        .queue()
                        .running(QueueOwner::Client(client)),
                    None,
                    "prompt free signals closure without running command code"
                );
                assert!(
                    CommandQueues::new(command)
                        .item(item)
                        .is_current()
                );
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 2);
                assert_eq!(recorded_runs(&resumed, b"resumed"), 1);
                let buffers = core
                    .format_borrow()
                    .buffers();
                assert!(
                    buffers
                        .get(b"unwanted")
                        .is_none()
                );
                StatusView::new(core.ui_borrow()).clear_prompt(client);
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 0);
                assert_eq!(recorded_runs(&resumed, b"resumed"), 1, "the item is continued exactly once");
                assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(1));
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }
}

mod confirm {

    mod confirmation {
        use std::rc::Rc;

        use soma_client::client_flags::ClientFlags;
        use soma_client::exit_reply::ExitReply;
        use soma_command::command_borrow::CommandBorrow;
        use soma_command::queue::queues::{CommandQueues, cmdq_next};
        use soma_id::model_key::ClientKey;
        use soma_key::key::Key;
        use soma_queue::queue_item_batch::cmdq_get_command;
        use soma_test_harness::local_runtime::run_local as run_role;
        use soma_ui::status::view::StatusView;

        use super::super::{status_key_keeps_prompt, test_core};
        use crate::test_fixtures::root::control::{queued_client, replies};
        use crate::test_fixtures::{IoFixture, catalogue_command, recorded_runs};

        /// C cmd-confirm-before.c:139–153 queues accepted work before the status and foreground continuation.
        #[test]
        fn confirmed_work_precedes_the_tail_after_the_invoking_exit_status_is_set() {
            use soma_command::parser;
            use soma_key::key::Key;
            use soma_queue::queue_owner::QueueOwner;
            use soma_queue::queue_state;

            use crate::test_fixtures;
            use crate::test_fixtures::root::clients::{register_test_client_with_session, session};

            run_role(|| async {
                let owner = test_core();
                let core = owner.shared_state();
                let command = core.command_borrow();
                let clients = core.client_borrow();
                let session = session(&core, b"confirm-order");
                test_fixtures::link_window(core.server_borrow(), session, 0, b"confirm-order");
                let prompt_client = register_test_client_with_session(&core, b"prompt-order", session);
                let invoking_client = queued_client(&core);
                clients.with_clients_mut(|clients| {
                    let client = clients
                        .client_mut(invoking_client)
                        .unwrap();
                    client.apply_flags(ClientFlags::CONTROL, ClientFlags::empty());
                    client.set_exit_status(9);
                });
                let mut driver = IoFixture::start(owner).unwrap();
                let list = parser::entry::parse(
                    command,
                    b"confirm-before -t prompt-order 'set-buffer -b confirm-order accepted'",
                    None,
                )
                .unwrap();
                let queues = CommandQueues::new(command);
                let item = clients
                    .admission()
                    .append(Some(invoking_client), cmdq_get_command(list, None));
                let tail = Rc::new(queue_state::QueueState::default());
                clients
                    .admission()
                    .append(
                        Some(invoking_client),
                        catalogue_command(
                            core.client_borrow(),
                            &[b"wait-for", b"confirm-tail"],
                            Some(Rc::clone(&tail)),
                        ),
                    );
                assert_eq!(cmdq_next(command, Some(invoking_client), &mut driver.io_context()), 1);
                assert!(
                    queues
                        .item(item)
                        .is_current()
                );

                let lines = replies(&core, invoking_client);
                assert_eq!(lines.len(), 2, "opening the prompt must already close the command's block");
                let identity = lines[0]
                    .strip_prefix(b"%begin ")
                    .expect("the command opens its control block");
                assert_eq!(lines[1], [b"%end ".as_slice(), identity].concat());

                // The confirming key closes the prompt.
                assert!(!status_key_keeps_prompt(command, prompt_client, Key::from_char('y')));
                assert!(clients.with_clients(|clients| matches!(
                    clients.client(invoking_client).unwrap().exit_reply(),
                    ExitReply::Exit { status: 0, .. }
                )));
                assert_eq!(
                    clients
                        .queue()
                        .running(QueueOwner::Client(invoking_client)),
                    None,
                    "input records a wake without polling the waiting command"
                );
                assert_eq!(recorded_runs(&tail, b"tail"), 0);
                assert_eq!(cmdq_next(command, Some(invoking_client), &mut driver.io_context()), 3);
                assert_eq!(recorded_runs(&tail, b"tail"), 1);
                StatusView::new(core.ui_borrow()).clear_prompt(prompt_client);
                assert_eq!(cmdq_next(command, Some(invoking_client), &mut driver.io_context()), 0);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Clearing an unanswered prompt closes its source without authorizing the captured commands.
        #[test]
        fn clearing_an_unanswered_confirmation_continues_its_queue_without_commands() {
            use soma_command::parser;
            use soma_queue::queue_owner::QueueOwner;

            use crate::test_fixtures;
            use crate::test_fixtures::root::clients::{register_test_client_with_session, session};

            run_role(|| async {
                let owner = test_core();
                let core = owner.shared_state();
                let command = core.command_borrow();
                let clients = core.client_borrow();
                let session = session(&core, b"confirm-free");
                test_fixtures::link_window(core.server_borrow(), session, 0, b"confirm-free");
                let client = register_test_client_with_session(&core, b"confirm-free", session);
                let mut driver = IoFixture::start(owner).unwrap();
                let list =
                    parser::entry::parse(command, b"confirm-before 'set-buffer -b unwanted accepted'", None)
                        .unwrap();
                let queues = CommandQueues::new(command);
                let item = clients
                    .admission()
                    .append(Some(client), cmdq_get_command(list, None));
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 1);
                assert!(
                    queues
                        .item(item)
                        .is_current()
                );
                StatusView::new(core.ui_borrow()).clear_prompt(client);
                StatusView::new(core.ui_borrow()).clear_prompt(client);
                assert!(
                    queues
                        .item(item)
                        .is_current(),
                    "free must not resolve confirmation policy"
                );
                assert_eq!(
                    clients
                        .queue()
                        .running(QueueOwner::Client(client)),
                    None,
                    "free signals closure without polling the command"
                );
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 1);
                assert!(
                    !queues
                        .item(item)
                        .is_current(),
                    "the unanswered command finishes when the queue polls its close source"
                );
                let buffers = core
                    .format_borrow()
                    .buffers();
                assert!(
                    buffers
                        .get(b"unwanted")
                        .is_none()
                );
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 0);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// The queue, not the close callback, resumes the command and then reaches its already queued successor.
        /// A dead client's successor is dropped unrun (upstream `cmdq_fire_command`), so callers state how often it runs.
        async fn assert_closed_without_commands(close: fn(CommandBorrow<'_>, ClientKey), successor_runs: usize) {
            use soma_command::parser::entry;
            use soma_queue::queue_state::QueueState;

            use crate::test_fixtures;
            use crate::test_fixtures::root::clients::{register_test_client_with_session, session};

            let owner = test_core();
            let core = owner.shared_state();
            let command = core.command_borrow();
            let clients = core.client_borrow();
            let session = session(&core, b"closed-confirm");
            test_fixtures::link_window(core.server_borrow(), session, 0, b"closed-confirm");
            let client = register_test_client_with_session(&core, b"closed-confirm", session);
            let mut driver = IoFixture::start(owner).unwrap();

            let list = entry::parse(command, b"confirm-before 'set-buffer -b unwanted accepted'", None).unwrap();
            let item = clients
                .admission()
                .append(Some(client), cmdq_get_command(list, None));
            let tail = Rc::new(QueueState::default());
            clients
                .admission()
                .append(Some(client), test_fixtures::recording_command(clients, Rc::clone(&tail), b"resumed"));
            assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 1);

            close(command, client);

            assert!(
                CommandQueues::new(command)
                    .item(item)
                    .is_current()
            );
            assert_eq!(recorded_runs(&tail, b"resumed"), 0, "closure must not execute queued commands");
            assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 2);
            assert_eq!(recorded_runs(&tail, b"resumed"), successor_runs);
            let buffers = command
                .formats()
                .buffers();
            assert!(
                buffers
                    .get(b"unwanted")
                    .is_none()
            );

            StatusView::new(core.ui_borrow()).clear_prompt(client);
            assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 0);
            assert_eq!(recorded_runs(&tail, b"resumed"), successor_runs);

            driver
                .shutdown()
                .await
                .unwrap();
        }

        #[test]
        fn escape_continues_without_confirming() {
            run_role(|| {
                assert_closed_without_commands(
                    |command, client| {
                        assert!(!status_key_keeps_prompt(command, client, Key::from_char('\u{1b}')));
                    },
                    1,
                )
            })
            .unwrap();
        }

        #[test]
        fn a_dead_client_continues_without_confirming() {
            use soma_ui::prompt::prompt::PromptResult;
            use soma_ui::prompt::prompt_input::PromptKeyAction;

            run_role(|| {
                assert_closed_without_commands(
                    |command, client| {
                        // An already delivered input may outlive keyboard admission for its client.
                        let status = StatusView::new(command.ui());
                        let mut input = status.prompt_input(client);
                        let pending = input.handle_key(Key::from_char('y'), &mut 0);
                        let PromptKeyAction::Callback(mut fire, _) = pending else {
                            panic!("confirming input must hand off its callback");
                        };

                        command
                            .clients()
                            .with_clients_mut(|clients| {
                                clients
                                    .client_mut(client)
                                    .unwrap()
                                    .apply_flags(ClientFlags::DEAD, ClientFlags::empty());
                            });

                        let result = command
                            .executor()
                            .prompt_input(command, Some(client), &mut fire);
                        assert!(result == PromptResult::PROMPT_CLOSE);
                        let (closed, released) = input.finish_input(fire, result);
                        assert!(closed);
                        assert!(released.is_none(), "input restores its data until prompt teardown");

                        status.clear_prompt(client);
                    },
                    0,
                )
            })
            .unwrap();
        }

        #[test]
        fn a_dropped_prompt_continues_when_its_sender_is_lost() {
            run_role(|| {
                assert_closed_without_commands(
                    |command, client| {
                        drop(
                            command
                                .ui()
                                .views()
                                .take(client),
                        );
                    },
                    1,
                )
            })
            .unwrap();
        }

        #[test]
        fn a_replaced_prompt_continues_without_confirming() {
            use soma_command::parser::entry;
            use soma_ui::prompt::continuation::{ConfirmBeforeState, PromptContinuation};
            use soma_ui::prompt::prompt_flags::PromptFlags;
            use soma_ui::prompt::prompt_kind::PromptKind;
            use soma_ui::status::prompt_spec::StatusPromptSpec;

            run_role(|| {
                assert_closed_without_commands(
                    |command, client| {
                        let cmdlist = entry::parse(command, b"set-buffer -b replacement unused", None).unwrap();
                        let spec = StatusPromptSpec {
                            target: None,
                            message: Some(b"replacement"),
                            input: None,
                            flags: PromptFlags::SINGLE,
                            kind: PromptKind::PROMPT_TYPE_COMMAND,
                        };
                        let continuation = PromptContinuation::Confirm {
                            client,
                            state: ConfirmBeforeState {
                                cmdlist,
                                confirm_key: b'y',
                                default_yes: false,
                            },
                        };

                        let _ = StatusView::new(command.ui()).set_prompt(client, spec, continuation, None);
                    },
                    1,
                )
            })
            .unwrap();
        }
    }
}
