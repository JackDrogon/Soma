use std::rc::Rc;

use soma_client::client_flags::ClientFlags;
use soma_client::client_state::ClientState;
use soma_client::queue_admission::QueueAdmission;
use soma_command::queue::queues::CommandQueues;
use soma_id::model_key::ClientKey;
use soma_queue::queue_item_batch::cmdq_get_command;
use soma_queue::queue_store::QueueStore;
use soma_ui::prompt::continuation::ConfirmBeforeState;
use soma_ui::prompt::identity::PromptIdentity;
use soma_ui::prompt::prompt::PromptResult;

/// Ports `cmd_confirm_before_callback()` from `cmd-confirm-before.c`.
/// Enqueues commands only for a live client's confirming input, records foreground unattached-client
/// exit status, then signals closure, including on cancellation.
pub(crate) fn cmd_confirm_before_callback(
    clients: &ClientState,
    queues: &CommandQueues<'_>,
    store: &QueueStore,
    client: ClientKey,
    state: &ConfirmBeforeState,
    identity: &PromptIdentity,
    input: Option<&[u8]>,
) -> PromptResult {
    let item = identity.waiting_item();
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

        identity.close_wait();
    }
    PromptResult::PROMPT_CLOSE
}

#[cfg(test)]
mod tests {
    use soma_key::key::Key;
    use soma_ui::prompt::continuation::{CommandPromptState, PromptContinuation};
    use soma_ui::prompt::options::PromptOptions;
    use soma_ui::prompt::prompt::Prompt;
    use soma_ui::prompt::prompt_flags::PromptFlags;
    use soma_ui::prompt::prompt_input::{PromptFire, PromptInput, PromptKeyAction};
    use soma_ui::prompt::prompt_kind::PromptKind;
    use soma_ui::prompt::prompt_wait::PromptWait;

    use super::*;
    use crate::test_fixtures::CommandFixture;

    /// Keeps a real prompt identity alive while directly exercising confirmation policy.
    fn prompt(core: &CommandFixture, waiting: Option<PromptWait>) -> (Box<Prompt>, PromptFire) {
        let mut prompt = Prompt::new(
            core.ui_borrow()
                .prompt(),
            PromptOptions {
                continuation: Some(PromptContinuation::CommandPrompt(CommandPromptState::new(
                    Box::default(),
                    PromptFlags::empty(),
                    PromptKind::PROMPT_TYPE_COMMAND,
                    None,
                    Vec::new(),
                    0,
                    Vec::new(),
                ))),
                waiting,
                ..Default::default()
            },
        );
        let action = PromptInput::new(
            core.ui_borrow()
                .prompt(),
            |edit: &mut dyn FnMut(&mut Prompt)| {
                edit(&mut prompt);
            },
        )
        .handle_key(Key::from_char('\u{1b}'), &mut 0);
        let PromptKeyAction::Callback(call, _) = action else {
            panic!("cancellation hands off the prompt identity");
        };
        (prompt, call)
    }

    mod confirmation {
        use soma_command::queue::queues::cmdq_next;
        use soma_test_harness::local_runtime::run_local as run_role;

        use super::*;
        use crate::test_fixtures::IoFixture;
        use crate::test_fixtures::root::clients::register_test_client_with_flags;

        /// Given a dead client, when the confirmation key arrives, then no command is queued.
        #[test]
        fn dead_clients_cannot_confirm_commands() {
            use soma_command::parser;

            use crate::test_fixtures;
            run_role(|| async {
                // Given
                let owner = test_fixtures::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let command = core.command_borrow();
                let mut driver = IoFixture::start(owner).unwrap();
                let client = register_test_client_with_flags(core, b"dead", ClientFlags::DEAD);
                let state = ConfirmBeforeState {
                    cmdlist: parser::entry::parse(command, b"set-buffer -b confirmed accepted", None)
                        .unwrap_or_else(|_| panic!("test confirmation command")),
                    confirm_key: b'y',
                    default_yes: true,
                };

                // When
                let (_prompt, call) = prompt(core, None);
                let result = cmd_confirm_before_callback(
                    core.client_borrow()
                        .clients(),
                    &CommandQueues::new(command),
                    core.client_borrow()
                        .queue(),
                    client,
                    &state,
                    &call.identity,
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

        mod policy {
            use soma_client::exit_reply::ExitReply;
            use soma_command::queue::cmd_ctx::CmdCtx;
            use soma_command::queue::executor::{CmdResult, Executor};
            use soma_id::queue_item::QueueFlow;
            use soma_language::command::Command;
            use soma_language::command_id::CommandId;

            use super::*;
            use crate::continuations;
            use crate::prompt::dispatch;
            use crate::test_fixtures::root::clients::register_test_client;
            use crate::test_fixtures::{CommandFixture, mock};

            /// `set-buffer -b NAME` stands in by recording `@NAME` as a global user option, so a test sees which
            /// confirmed commands ran without the buffer handler.
            fn command(id: CommandId, command: &Command, context: &mut CmdCtx<'_, '_>) -> CmdResult {
                if id != CommandId::SetBuffer {
                    return mock::command(id, command, context);
                }
                let name = command
                    .args()
                    .get(b'b')
                    .expect("the test set-buffer names its buffer");
                let option = [b"@".as_slice(), name].concat();
                context
                    .command_borrow()
                    .mux()
                    .globals()
                    .global_options()
                    .borrow_mut()
                    .set_string(&option, b"accepted", false);
                Ok(QueueFlow::Normal)
            }
            static EXECUTOR: Executor = Executor::new(command, continuations::dispatch, dispatch::deliver);

            fn confirm_core() -> Rc<CommandFixture> {
                use crate::test_fixtures;
                let core = Rc::new(CommandFixture::with_executor(&EXECUTOR));
                test_fixtures::initialize_options(core.mux_borrow());
                core
            }

            /// Whether the stand-in `set-buffer -b name` ran.
            fn ran(core: &CommandFixture, name: &str) -> bool {
                let option = [b"@".as_slice(), name.as_bytes()].concat();
                core.mux_borrow()
                    .globals()
                    .global_options()
                    .borrow()
                    .get_only(&option)
                    .is_some()
            }

            /// Given a live client, when confirmation arrives, then only the configured key or default enter queues
            /// commands.
            #[test]
            fn only_confirmed_input_queues_the_command() {
                use soma_command::parser;
                run_role(|| async {
                    let owner = confirm_core();
                    let root = owner.shared_state();
                    let core = root.as_ref();
                    let commands = core.command_borrow();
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
                            cmdlist: parser::entry::parse(commands, command.as_bytes(), None)
                                .unwrap_or_else(|_| panic!("test confirmation command")),
                            confirm_key,
                            default_yes,
                        };

                        // When
                        let (_prompt, call) = prompt(core, None);
                        let result = cmd_confirm_before_callback(
                            core.client_borrow()
                                .clients(),
                            &CommandQueues::new(commands),
                            core.client_borrow()
                                .queue(),
                            client,
                            &state,
                            &call.identity,
                            input,
                        );

                        // Then
                        assert!(result == PromptResult::PROMPT_CLOSE);
                        let queued = cmdq_next(commands, Some(client), &mut driver.io_context());
                        assert_eq!(
                            queued, expected,
                            "key {confirm_key}, default {default_yes}, input {input:?}"
                        );
                        assert_eq!(ran(core, &name), expected == 1);
                        assert_eq!(cmdq_next(commands, Some(client), &mut driver.io_context()), 0);
                    }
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
                use soma_command::parser;

                run_role(|| async {
                    let owner = confirm_core();
                    let root = owner.shared_state();
                    let core = root.as_ref();
                    let commands = core.command_borrow();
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
                        let mut waiting = None;
                        let tasks = commands
                            .command_state()
                            .tasks();
                        let item = tasks.append(commands, Some(invoking_client), b"confirm-wait", |_, item| {
                            let (source, closed) = PromptWait::new(item);
                            waiting = Some(source);
                            Box::pin(async move {
                                let _ = closed.await;
                                Ok(())
                            })
                        });
                        assert_eq!(cmdq_next(commands, Some(invoking_client), &mut driver.io_context()), 1);
                        assert!(
                            queues
                                .item(item)
                                .is_current()
                        );
                        let name = format!("foreground-{index}");
                        let command = format!("set-buffer -b {name} accepted");
                        let state = ConfirmBeforeState {
                            cmdlist: parser::entry::parse(commands, command.as_bytes(), None).unwrap(),
                            confirm_key: b'y',
                            default_yes: false,
                        };

                        let (_prompt, call) = prompt(core, waiting);
                        let result = cmd_confirm_before_callback(
                            clients.clients(),
                            &CommandQueues::new(commands),
                            clients.queue(),
                            prompt_client,
                            &state,
                            &call.identity,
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
                            1 + u32::from(confirmed)
                        );
                        assert!(
                            !queues
                                .item(item)
                                .is_current()
                        );
                        assert_eq!(ran(core, &name), confirmed);
                        assert_eq!(cmdq_next(commands, Some(prompt_client), &mut driver.io_context()), 0);
                    }
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                })
                .unwrap();
            }
        }
    }

    #[test]
    fn callback_keeps_command_capture_until_drop() {
        use soma_command::parser;

        use crate::test_fixtures;
        use crate::test_fixtures::drain_global_queue;
        use crate::test_fixtures::root::clients::register_test_client;

        let core = test_fixtures::test_core();
        let client = register_test_client(&core, b"confirm");
        let cmdlist =
            parser::entry::parse(core.command_borrow(), b"set-buffer -b confirmed accepted", None).unwrap();
        let capture = Rc::downgrade(&cmdlist);
        let state = ConfirmBeforeState {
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
