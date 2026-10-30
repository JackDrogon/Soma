use crate::client::client_state::ClientState;
use crate::client::queue_admission::QueueAdmission;
use crate::command::args::args_make_commands_now;
use crate::command::prompt::command::set_status_prompt;
use crate::command::queue::CmdCtx;
use crate::command::queue::queues::CommandQueues;
use crate::command::table::{CmdExec, CmdResult};
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::error::{Error, UiError};
use crate::kernel::model_key::ClientKey;
use crate::kernel::queue_item::QueueFlow;
use crate::language::Command;
use crate::queue::{QueueStore, cmdq_get_command};
use crate::ui::prompt::continuation::ConfirmBeforeState;
use crate::ui::prompt::{PromptContinuation, PromptFlags};
pub use crate::ui::prompt::{PromptKind, PromptResult};
use crate::ui::status::prompt_spec::StatusPromptSpec;
use std::rc::Rc;

use crate::platform::bytes::built_bytes;
pub(crate) const CMD_CONFIRM_BEFORE_EXEC: CmdExec = cmd_confirm_before_exec;
/// Executes `confirm-before`, port of `cmd_confirm_before_exec()` in `cmd-confirm-before.c`.
/// Parses commands before opening a single-key `-t` prompt with `-c` key, `-p` label, and `-y` default.
/// Invalid keys or command syntax fail; `-b` returns immediately, otherwise confirmation waits on the item.
fn cmd_confirm_before_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let wait = arguments.flag_count(b'b') == 0;
    let cmdlist = args_make_commands_now(command_pack, command, ctx.item_id(), 0, true)?;
    let queue_item = CommandQueues::new(command_pack).item(ctx.item_id());
    let (client, _) = queue_item.target_keys();
    let client_key = client.expect("target client missing model key");
    let mut state = ConfirmBeforeState {
        item: wait.then_some(ctx.item_id()),
        cmdlist,
        confirm_key: b'y',
        default_yes: arguments.flag_count(b'y') != 0,
    };
    if let Some(confirm_key) = arguments.get(b'c') {
        if confirm_key.len() != 1 || confirm_key[0] <= 31 || confirm_key[0] >= 127 {
            let error = Error::from(UiError::PromptConfirmKeyInvalid);
            ctx.report(&error);
            return Err(error);
        }
        state.confirm_key = confirm_key[0];
    }
    let new_prompt = if let Some(prompt) = arguments.get(b'p') {
        built_bytes(|output| {
            output.bytes(prompt);
            output.bytes(b" ");
        })
    } else {
        let first_command = state
            .cmdlist
            .commands()
            .first()
            .expect("confirm-before command list is not empty");
        let command_name = first_command
            .entry()
            .name;
        built_bytes(|output| {
            output.bytes(b"Confirm '");
            output.bytes(command_name.as_bytes());
            output.bytes(b"'? (");
            output.bytes(&[state.confirm_key]);
            output.bytes(b"/n) ");
        })
    };
    let target = ctx
        .target()
        .snapshot();
    let spec = StatusPromptSpec {
        target: Some(&target),
        message: Some(&new_prompt),
        input: None,
        flags: PromptFlags::SINGLE,
        kind: PromptKind::PROMPT_TYPE_COMMAND,
    };
    set_status_prompt(
        command_pack,
        client_key,
        spec,
        PromptContinuation::Confirm {
            client: client_key,
            state,
        },
        None,
    );
    Ok(if wait { QueueFlow::Wait } else { QueueFlow::Normal })
}

/// Ports `cmd_confirm_before_callback()` from `cmd-confirm-before.c`.
/// Enqueues commands only for a live client's confirming input, records foreground unattached-client
/// exit status, then resumes any waiting item and closes the prompt, including on cancellation.
pub(crate) fn cmd_confirm_before_callback(
    clients: &ClientState,
    queues: &CommandQueues<'_>,
    store: &QueueStore,
    client: ClientKey,
    state: &ConfirmBeforeState,
    input: Option<&[u8]>,
) -> PromptResult {
    let item = state.item;
    clients.assert_registry_unborrowed();
    let alive = {
        let clients = clients
            .registry()
            .borrow();
        clients
            .client(client)
            .is_some_and(|client| {
                !client
                    .flags()
                    .contains(ClientFlags::DEAD)
            })
    };
    let confirmed = alive
        && input.is_some_and(|input| {
            let key = input
                .first()
                .copied()
                .unwrap_or(0);
            key == state.confirm_key || (key == b'\r' && state.default_yes)
        });
    if confirmed {
        let admission = QueueAdmission::new(clients, store);
        if let Some(item) = item {
            let queue_state = queues
                .item(item)
                .state();
            let new_item = cmdq_get_command(Rc::clone(&state.cmdlist), Some(queue_state));
            admission.insert_after(item, new_item);
        } else {
            let new_item = cmdq_get_command(Rc::clone(&state.cmdlist), None);
            admission.append(Some(client), new_item);
        }
    }
    if let Some(item) = item {
        let item_client = queues
            .item(item)
            .client_key();
        {
            let mut clients = clients
                .registry()
                .borrow_mut();
            if let Some(client) = item_client.and_then(|key| clients.client_mut(key))
                && client
                    .session_key()
                    .is_none()
            {
                client.set_exit_status(i32::from(!confirmed));
            }
        }
        store.continue_item(item);
    }
    PromptResult::PROMPT_CLOSE
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::client::ExitReply;
    use crate::command::table::CmdExec;
    use crate::command::test_support::{recorded_runs, synthetic_command};
    use crate::language::CommandSpec;

    static TAIL: CommandSpec = CommandSpec {
        name: "test-confirm-tail",
        ..crate::command::test_support::WAIT_ENTRY
    };
    pub(crate) static HANDLERS: &[(&CommandSpec, CmdExec)] = &[(&TAIL, |_, context| {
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
    })];

    mod confirmation {
        use super::*;
        use crate::command::queue::cmdq_next;
        use crate::command::test_support::root::clients::{
            register_test_client, register_test_client_with_flags,
        };
        use crate::command::test_support::{IoFixture, run_role};
        use crate::ui::status::view::StatusView;

        /// Given a live client, when confirmation arrives, then only the configured key or default enter queues commands.
        #[test]
        fn only_confirmed_input_queues_the_command() {
            run_role(|| async {
                let owner = crate::command::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let commands = core.command_borrow();
                crate::command::test_support::initialize_options(core.mux_borrow());
                let mut driver = IoFixture::start(owner).unwrap();
                let client = register_test_client(core, b"confirm");
                for (index, (confirm_key, default_yes, input, expected)) in [
                    (b'y', false, Some(b"y".as_slice()), 1),
                    (b'x', false, Some(b"x"), 1),
                    (b'x', false, Some(b"y"), 0),
                    (b'y', true, Some(b"\r"), 1),
                    (b'y', false, Some(b"\r"), 0),
                    (b'y', true, Some(b"n"), 0),
                    (b'y', true, Some(b""), 0),
                    (b'y', true, Some(b"\xff"), 0),
                    (b'y', true, None, 0),
                ]
                .into_iter()
                .enumerate()
                {
                    // Given
                    let name = format!("confirmed-{index}");
                    let command = format!("set-buffer -b {name} accepted");
                    let state = ConfirmBeforeState {
                        item: None,
                        cmdlist: crate::command::parser::parse(commands, command.as_bytes(), None)
                            .unwrap_or_else(|_| panic!("test confirmation command")),
                        confirm_key,
                        default_yes,
                    };

                    // When
                    let result = cmd_confirm_before_callback(
                        core.client_borrow()
                            .clients(),
                        &CommandQueues::new(commands),
                        core.client_borrow()
                            .queue(),
                        client,
                        &state,
                        input,
                    );

                    // Then
                    assert!(result == PromptResult::PROMPT_CLOSE);
                    let queued = cmdq_next(commands, Some(client), &mut driver.io_context());
                    assert_eq!(queued, expected, "key {confirm_key}, default {default_yes}, input {input:?}");
                    let buffer = core
                        .format_borrow()
                        .buffers()
                        .get(name.as_bytes());
                    assert_eq!(
                        buffer.map(|buffer| buffer
                            .data()
                            .to_vec()),
                        (expected == 1).then(|| b"accepted".to_vec())
                    );
                    assert_eq!(cmdq_next(commands, Some(client), &mut driver.io_context()), 0);
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given a dead client, when the confirmation key arrives, then no command is queued.
        #[test]
        fn dead_clients_cannot_confirm_commands() {
            run_role(|| async {
                // Given
                let owner = crate::command::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let command = core.command_borrow();
                let mut driver = IoFixture::start(owner).unwrap();
                let client = register_test_client_with_flags(core, b"dead", ClientFlags::DEAD);
                let state = ConfirmBeforeState {
                    item: None,
                    cmdlist: crate::command::parser::parse(command, b"set-buffer -b confirmed accepted", None)
                        .unwrap_or_else(|_| panic!("test confirmation command")),
                    confirm_key: b'y',
                    default_yes: true,
                };

                // When
                let result = cmd_confirm_before_callback(
                    core.client_borrow()
                        .clients(),
                    &CommandQueues::new(command),
                    core.client_borrow()
                        .queue(),
                    client,
                    &state,
                    Some(b"y"),
                );

                // Then
                assert!(result == PromptResult::PROMPT_CLOSE);
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 0);
                let buffers = core
                    .format_borrow()
                    .buffers();
                assert!(
                    buffers
                        .get(b"confirmed")
                        .is_none()
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given an unattached invoking client, confirmation updates its status and releases its waiting queue.
        #[test]
        fn foreground_unattached_client_gets_exit_status_and_continues() {
            run_role(|| async {
                let owner = crate::command::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let commands = core.command_borrow();
                crate::command::test_support::initialize_options(core.mux_borrow());
                let mut driver = IoFixture::start(owner).unwrap();
                let prompt_client = register_test_client(core, b"prompt");
                let clients = core.client_borrow();
                let invoking_client = register_test_client(core, b"invoking");
                let queues = CommandQueues::new(commands);

                for (index, (input, confirmed)) in
                    [(Some(b"y".as_slice()), true), (Some(b"n".as_slice()), false), (None, false)]
                        .into_iter()
                        .enumerate()
                {
                    clients.with_clients_mut(|clients| {
                        let prompt = clients
                            .client_mut(prompt_client)
                            .unwrap();
                        prompt.set_exit_status(7);
                        let invoking = clients
                            .client_mut(invoking_client)
                            .unwrap();
                        assert!(
                            invoking
                                .session_key()
                                .is_none()
                        );
                        invoking.set_exit_status(9);
                    });
                    let item = clients
                        .admission()
                        .append(
                            Some(invoking_client),
                            crate::command::test_support::waiting_command(core.client_borrow()),
                        );
                    assert_eq!(cmdq_next(commands, Some(invoking_client), &mut driver.io_context()), 0);
                    assert!(
                        queues
                            .find_waiting(item)
                            .is_some()
                    );
                    let name = format!("foreground-{index}");
                    let command = format!("set-buffer -b {name} accepted");
                    let state = ConfirmBeforeState {
                        item: Some(item),
                        cmdlist: crate::command::parser::parse(commands, command.as_bytes(), None).unwrap(),
                        confirm_key: b'y',
                        default_yes: false,
                    };

                    let result = cmd_confirm_before_callback(
                        clients.clients(),
                        &CommandQueues::new(commands),
                        clients.queue(),
                        prompt_client,
                        &state,
                        input,
                    );

                    assert!(result == PromptResult::PROMPT_CLOSE);
                    clients.with_clients(|clients| {
                        let invoking = clients
                            .client(invoking_client)
                            .unwrap();
                        assert!(matches!(
                            invoking.exit_reply(),
                            ExitReply::Exit { status, .. } if *status == i32::from(!confirmed)
                        ));
                        let prompt = clients
                            .client(prompt_client)
                            .unwrap();
                        assert!(matches!(
                            prompt.exit_reply(),
                            ExitReply::Exit {
                                status: 7,
                                ..
                            }
                        ));
                    });
                    assert_eq!(
                        cmdq_next(commands, Some(invoking_client), &mut driver.io_context()),
                        u32::from(confirmed)
                    );
                    assert!(
                        queues
                            .find_waiting(item)
                            .is_none()
                    );
                    let buffers = core
                        .format_borrow()
                        .buffers();
                    assert_eq!(
                        buffers
                            .get(name.as_bytes())
                            .is_some(),
                        confirmed
                    );
                    assert_eq!(cmdq_next(commands, Some(prompt_client), &mut driver.io_context()), 0);
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// C cmd-confirm-before.c:139–153 queues accepted work before the status and foreground continuation.
        #[test]
        fn confirmed_work_precedes_the_tail_after_the_invoking_exit_status_is_set() {
            use crate::command::test_support::root::clients::{register_test_client_with_session, session};
            use crate::kernel::key::Key;

            run_role(|| async {
                let owner = crate::command::test_support::test_core();
                let core = owner.shared_state();
                let command = core.command_borrow();
                let clients = core.client_borrow();
                let session = session(&core, b"confirm-order");
                crate::command::test_support::link_window(core.server_borrow(), session, 0, b"confirm-order");
                let prompt_client = register_test_client_with_session(&core, b"prompt-order", session);
                let invoking_client = register_test_client(&core, b"invoking-order");
                clients.with_clients_mut(|clients| {
                    clients
                        .client_mut(invoking_client)
                        .unwrap()
                        .set_exit_status(9)
                });
                let mut driver = IoFixture::start(owner).unwrap();
                let list = crate::command::parser::parse(
                    command,
                    b"confirm-before -t prompt-order 'set-buffer -b confirm-order accepted'",
                    None,
                )
                .unwrap();
                let queues = CommandQueues::new(command);
                let item = clients
                    .admission()
                    .append(Some(invoking_client), cmdq_get_command(list, None));
                let tail = Rc::new(crate::queue::QueueState::default());
                clients
                    .admission()
                    .append(
                        Some(invoking_client),
                        synthetic_command(core.client_borrow(), &TAIL, &[], Some(Rc::clone(&tail))),
                    );
                assert_eq!(cmdq_next(command, Some(invoking_client), &mut driver.io_context()), 0);
                assert!(
                    queues
                        .find_waiting(item)
                        .is_some()
                );
                assert!(
                    crate::command::prompt::dispatch::status_key(
                        command,
                        prompt_client,
                        Key::from_char('y'),
                        None
                    ) == crate::ui::prompt::PromptKeyResult::PROMPT_KEY_CLOSE
                );
                assert!(clients.with_clients(|clients| matches!(
                    clients.client(invoking_client).unwrap().exit_reply(),
                    ExitReply::Exit { status: 0, .. }
                )));
                assert_eq!(
                    clients
                        .queue()
                        .running(crate::queue::QueueOwner::Client(invoking_client)),
                    Some(item)
                );
                assert_eq!(recorded_runs(&tail, b"tail"), 0);
                assert_eq!(cmdq_next(command, Some(invoking_client), &mut driver.io_context()), 2);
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

        /// C cmd-confirm-before.c:159–164 frees the confirmation capture without continuing a waiting item.
        #[test]
        fn clearing_an_unanswered_confirmation_does_not_continue_its_queue() {
            use crate::command::test_support::root::clients::{register_test_client_with_session, session};

            run_role(|| async {
                let owner = crate::command::test_support::test_core();
                let core = owner.shared_state();
                let command = core.command_borrow();
                let clients = core.client_borrow();
                let session = session(&core, b"confirm-free");
                crate::command::test_support::link_window(core.server_borrow(), session, 0, b"confirm-free");
                let client = register_test_client_with_session(&core, b"confirm-free", session);
                let mut driver = IoFixture::start(owner).unwrap();
                let list = crate::command::parser::parse(
                    command,
                    b"confirm-before 'set-buffer -b unwanted accepted'",
                    None,
                )
                .unwrap();
                let queues = CommandQueues::new(command);
                let item = clients
                    .admission()
                    .append(Some(client), cmdq_get_command(list, None));
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 0);
                assert!(
                    queues
                        .find_waiting(item)
                        .is_some()
                );
                StatusView::new(core.ui_borrow()).clear_prompt(client);
                StatusView::new(core.ui_borrow()).clear_prompt(client);
                assert!(
                    queues
                        .find_waiting(item)
                        .is_some(),
                    "free must not resolve confirmation policy"
                );
                assert_eq!(
                    clients
                        .queue()
                        .running(crate::queue::QueueOwner::Client(client)),
                    None,
                    "free must leave the item blocked"
                );
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 0);
                assert!(
                    queues
                        .find_waiting(item)
                        .is_some(),
                    "the unanswered item must remain current"
                );
                let buffers = core
                    .format_borrow()
                    .buffers();
                assert!(
                    buffers
                        .get(b"unwanted")
                        .is_none()
                );
                clients
                    .queue()
                    .continue_item(item);
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 0);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    #[test]
    fn callback_keeps_command_capture_until_drop() {
        use crate::command::test_support::drain_global_queue;
        use crate::command::test_support::root::clients::register_test_client;

        let core = crate::command::test_support::test_core();
        let client = register_test_client(&core, b"confirm");
        let item = core
            .client_borrow()
            .admission()
            .append(None, crate::command::test_support::empty_command(core.client_borrow()));
        let cmdlist =
            crate::command::parser::parse(core.command_borrow(), b"set-buffer -b confirmed accepted", None)
                .unwrap();
        let capture = Rc::downgrade(&cmdlist);
        let state = ConfirmBeforeState {
            item: Some(item),
            cmdlist,
            confirm_key: b'y',
            default_yes: true,
        };
        let callback = PromptContinuation::Confirm {
            client,
            state,
        };
        drain_global_queue(core);
        assert!(
            capture
                .upgrade()
                .is_some()
        );
        drop(callback);
        assert!(
            capture
                .upgrade()
                .is_none()
        );
    }
}
