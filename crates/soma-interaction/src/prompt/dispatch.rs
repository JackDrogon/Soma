use soma_command::command_borrow::CommandBorrow;
use soma_command::queue::queues::CommandQueues;
use soma_kernel::key::key::Key;
use soma_kernel::model_key::{ClientKey, PaneKey};
use soma_kernel::mouse::MouseEvent;
use soma_text::c_string::c_string_bytes;
use soma_ui::mode::modes::Modes;
use soma_ui::pane::prompt;
use soma_ui::prompt::continuation;
use soma_ui::prompt::continuation::PromptContinuation;
use soma_ui::prompt::prompt::{Prompt, PromptKeyResult, PromptResult};
use soma_ui::prompt::prompt_input::{PromptCallbackAction, PromptFire, PromptInput, PromptKeyAction};
use soma_ui::status::view::StatusView;

use crate::mode::customize::input;
use crate::mode::list::search;
use crate::mode::{switch, tree};

/// Preserves status prompt redraw and close ordering around its synchronous input delivery.
pub(crate) fn status_key(
    command: CommandBorrow<'_>,
    client: ClientKey,
    key: Key,
    mouse: Option<&MouseEvent>,
) -> PromptKeyResult {
    let status = StatusView::new(command.ui());
    let (identity, pending, mut redraw) = status.handle_prompt_key(client, key, mouse);
    let result = action(command, Some(client), &mut status.prompt_input(client), pending, &mut redraw);
    status.finish_prompt_key(client, identity, result, redraw)
}

/// Returns the pane owner's close decision only after its input has finished and redraw is committed.
pub(crate) fn pane_key(
    command: CommandBorrow<'_>,
    pane: PaneKey,
    client: Option<ClientKey>,
    key: Key,
    mouse: Option<&MouseEvent>,
) -> prompt::PaneKeyOutcome {
    let ui = command.ui();
    let prompts = prompt::PanePrompts::new(ui, ui.prompt());
    let (identity, pending, mut redraw) = prompts.key(pane, client, key, mouse);
    let Some(identity) = identity else {
        return prompt::PaneKeyOutcome::NOT_HANDLED;
    };
    let result = action(command, client, &mut prompts.input(pane), pending, &mut redraw);
    prompts.finish_key(pane, &identity, result, redraw)
}

/// Interprets one owned input at its original synchronous delivery point.
pub fn deliver(command: CommandBorrow<'_>, client: Option<ClientKey>, fire: &mut PromptFire) -> PromptResult {
    let Some(client) = delivery_client(
        command,
        client,
        fire.identity
            .client(),
    ) else {
        return PromptResult::PROMPT_CLOSE;
    };
    let input = fire
        .input
        .as_deref()
        .map(c_string_bytes);
    let clients = command.clients();
    match &mut fire.continuation {
        PromptContinuation::CommandPrompt(state) => {
            super::command_prompt::handle_input(state, command, client, &fire.identity, input, fire.key)
        }
        PromptContinuation::Confirm {
            client,
            state,
        } => super::confirm::cmd_confirm_before_callback(
            clients.clients(),
            &CommandQueues::new(command),
            clients.queue(),
            *client,
            state,
            input,
        ),
        PromptContinuation::Switch(mode) => {
            if fire.key != PromptKeyResult::PROMPT_KEY_HANDLED {
                return PromptResult::PROMPT_CONTINUE;
            }
            Modes::new(command.ui())
                .with_mode(*mode, |context| switch::window_switch_prompt_callback(context, input, fire.key))
                .unwrap_or(PromptResult::PROMPT_CONTINUE)
        }
        continuation @ (PromptContinuation::TreeSearch(_)
        | PromptContinuation::TreeFilter(_)
        | PromptContinuation::TreeAction {
            ..
        }
        | PromptContinuation::CustomizeConfirm {
            ..
        }
        | PromptContinuation::CustomizeEdit {
            ..
        }) => deliver_tree(command, continuation, input, fire.key),
    }
}

/// Revalidates the client captured by the former owner adapter before interpreting input.
fn delivery_client(
    command: CommandBorrow<'_>,
    client: Option<ClientKey>,
    route: &continuation::PromptClient,
) -> Option<Option<ClientKey>> {
    use soma_ui::prompt::continuation::PromptClient;
    let clients = command.clients();
    match route {
        PromptClient::Direct => Some(client),
        PromptClient::Status(client) => clients
            .with_clients(|clients| {
                clients
                    .client(*client)
                    .is_some()
            })
            .then_some(Some(*client)),
        PromptClient::Pane {
            data,
            ..
        } => Some(
            data.client()
                .filter(|client| {
                    clients.with_clients(|clients| {
                        clients
                            .client(*client)
                            .is_some()
                    })
                }),
        ),
    }
}

/// Runs a tree policy only while its exact weak mode identity can still be upgraded.
fn deliver_tree(
    command: CommandBorrow<'_>,
    continuation: &PromptContinuation,
    input: Option<&[u8]>,
    key: PromptKeyResult,
) -> PromptResult {
    let target = match continuation {
        PromptContinuation::TreeSearch(target)
        | PromptContinuation::TreeFilter(target)
        | PromptContinuation::TreeAction {
            target,
            ..
        }
        | PromptContinuation::CustomizeConfirm {
            target,
            ..
        }
        | PromptContinuation::CustomizeEdit {
            target,
            ..
        } => target,
        _ => unreachable!("tree continuation selected above"),
    };
    let Some(tree) = target
        .tree
        .upgrade()
    else {
        return PromptResult::PROMPT_CLOSE;
    };
    let client = target
        .client
        .get();
    tree.with_mode(command.ui(), |context, _| match continuation {
        PromptContinuation::TreeSearch(_) => {
            search::TreeSearchController::search_callback(command, &tree, input, key)
        }
        PromptContinuation::TreeFilter(_) => {
            search::TreeSearchController::filter_callback(command, &tree, input, key)
        }
        PromptContinuation::TreeAction {
            action,
            ..
        } => tree::window_tree_prompt_callback(command, *action, context, &tree, client, input, key),
        PromptContinuation::CustomizeConfirm {
            tagged,
            ..
        } => input::confirm_input(command, context, &tree, *tagged, input),
        PromptContinuation::CustomizeEdit {
            item,
            action,
            ..
        } => input::window_customize_prompt_callback(command, context, *action, item, client, input, key),
        _ => unreachable!("tree continuation selected above"),
    })
    .unwrap_or(PromptResult::PROMPT_CLOSE)
}

/// Delivers and restores one continuation before another input or owner step can run.
pub(crate) fn fire<F: FnMut(&mut dyn FnMut(&mut Prompt))>(
    command: CommandBorrow<'_>,
    client: Option<ClientKey>,
    input: &mut PromptInput<'_, F>,
    mut fire: PromptFire,
) -> bool {
    let result = command
        .executor()
        .prompt_input(command, client, &mut fire);
    let (close, released) = input.finish_input(fire, result);
    if let Some(released) = released {
        released.release(
            command
                .clients()
                .pins(),
        );
    }
    close
}

/// Completes the existing input adapter's editing action without retaining an owner borrow.
pub(crate) fn key<F: FnMut(&mut dyn FnMut(&mut Prompt))>(
    command: CommandBorrow<'_>,
    client: Option<ClientKey>,
    input: &mut PromptInput<'_, F>,
    key: Key,
    redraw: &mut i32,
) -> PromptKeyResult {
    let pending = input.handle_key(key, redraw);
    action(command, client, input, pending, redraw)
}

/// Resolves a UI-produced action before the owner completes its key handling.
pub(crate) fn action<F: FnMut(&mut dyn FnMut(&mut Prompt))>(
    command: CommandBorrow<'_>,
    client: Option<ClientKey>,
    input: &mut PromptInput<'_, F>,
    pending: PromptKeyAction,
    redraw: &mut i32,
) -> PromptKeyResult {
    match pending {
        PromptKeyAction::Finished(result) => result,
        PromptKeyAction::Changed(result, prefix) => {
            *redraw = 1;
            if let Some(call) = input.incremental(prefix) {
                fire(command, client, input, call);
            }
            result
        }
        PromptKeyAction::Callback(call, action) => {
            let identity = call
                .identity
                .clone();
            let single = matches!(action, PromptCallbackAction::Single);
            let close = fire(command, client, input, call);
            let result = input.finish_callback(action, &identity, close, redraw);
            if single && identity.get() {
                *redraw = 1;
                if let Some(call) = input.incremental(b'=') {
                    fire(command, client, input, call);
                }
            }
            result
        }
    }
}

#[cfg(test)]
mod tests {
    use soma_kernel::model_key::ClientKey;
    use soma_queue::prepared_command::PreparedCommand;
    use soma_ui::prompt::continuation::{CommandPromptEntry, CommandPromptState, PromptContinuation};
    use soma_ui::prompt::prompt_flags::PromptFlags;
    use soma_ui::prompt::prompt_kind::PromptKind;

    use crate::test_fixtures::{self, CommandFixture};

    /// Retains a real command block whose execution is observable in the queue.
    fn command_prompt(core: &CommandFixture, client: Option<ClientKey>) -> PromptContinuation {
        let mut prepared = PreparedCommand::default();
        prepared.set_commands(Some(test_fixtures::catalogue_list(core.client_borrow(), &[b"wait-for", b"%1"])));
        prepared.set_retained_client(client.map(|client| {
            core.client_borrow()
                .pins()
                .retain(client)
        }));
        PromptContinuation::CommandPrompt(CommandPromptState::new(
            Box::new(prepared),
            PromptFlags::empty(),
            PromptKind::PROMPT_TYPE_COMMAND,
            None,
            vec![CommandPromptEntry {
                input: None,
                prompt: b"Input: "
                    .as_slice()
                    .into(),
            }],
            0,
            Vec::new(),
        ))
    }

    mod admission {
        use soma_kernel::geometry::Size;
        use soma_kernel::key::key::Key;
        use soma_ui::pane::prompt::PanePrompts;
        use soma_ui::prompt::prompt::PromptKeyResult;

        use super::super::pane_key;

        /// Given a pane without a prompt, when input or an update arrives, then neither creates one.
        #[test]
        fn an_absent_prompt_ignores_keys_and_updates() {
            use crate::test_fixtures;
            use crate::test_fixtures::root;
            // Given
            let core = test_fixtures::test_core();
            let ui = core.ui_borrow();
            let pane = root::pane(&core, Size::default());

            // When
            let prompts = PanePrompts::new(ui, ui.prompt());
            prompts.update(pane, b"new", b"");
            let result = pane_key(core.command_borrow(), pane, None, Key::from_char('x'), None);

            // Then
            assert!(result.result == PromptKeyResult::PROMPT_KEY_NOT_HANDLED);
            assert!(!result.close);
            assert_eq!(ui.with_pane_ui(pane, |ui| ui.has_prompt()), Some(false));
            core.mux_borrow()
                .with_registry(|registry| {
                    let pane = registry
                        .pane(pane)
                        .unwrap();
                    assert!(
                        !core
                            .mux_borrow()
                            .screens()
                            .pane_redraw_pending(pane.model_key()),
                        "ignored input must not request redraw"
                    );
                });
        }

        /// Given a prompt, when a mouse key lacks an event, then the prompt remains installed.
        #[test]
        fn a_mouse_key_without_an_event_is_not_handled() {
            use soma_config::options::option_owner::OptionOwner;
            use soma_ui::pane::prompt::PanePromptSpec;
            use soma_ui::prompt::continuation::{CommandPromptState, PromptContinuation};
            use soma_ui::prompt::prompt_flags::PromptFlags;
            use soma_ui::prompt::prompt_kind::PromptKind;

            use crate::test_fixtures;
            use crate::test_fixtures::root;
            // Given
            let core = test_fixtures::test_core();
            test_fixtures::initialize_options(core.mux_borrow());
            let ui = core.ui_borrow();
            let pane = root::pane(&core, Size::default());
            let state = CommandPromptState::new(
                Box::default(),
                PromptFlags::empty(),
                PromptKind::PROMPT_TYPE_COMMAND,
                Some(pane),
                Vec::new(),
                0,
                Vec::new(),
            );
            PanePrompts::new(ui, ui.prompt()).install(
                pane,
                None,
                OptionOwner::GlobalSession,
                PanePromptSpec::default(),
                PromptContinuation::CommandPrompt(state),
                None,
            );

            // When
            let result = pane_key(core.command_borrow(), pane, None, Key::MOUSE, None);

            // Then
            assert!(result.result == PromptKeyResult::PROMPT_KEY_NOT_HANDLED);
            assert!(!result.close);
            assert!(
                ui.with_pane_ui(pane, |ui| ui.has_prompt())
                    .unwrap(),
                "invalid mouse input must keep the prompt"
            );
        }
    }

    mod teardown {

        /// Given a pane prompt, when cleared, then its owner is removed and freed before the close event.
        #[test]
        fn the_free_callback_precedes_the_reentrant_close_notification() {
            use std::rc::Rc;

            use soma_config::options::option_owner::OptionOwner;
            use soma_events::event_registry::SinkKind;
            use soma_events::events::Events;
            use soma_events::payload::notification::Notification;
            use soma_kernel::geometry::Size;
            use soma_server::event_dispatch::SinkExecutor;
            use soma_server::server_borrow::ServerBorrow;
            use soma_server::{event_dispatch, pane_prompt};
            use soma_ui::pane::prompt::PanePromptSpec;
            use soma_ui::prompt::continuation::PromptContinuation;

            use crate::prompt::command_prompt::set_pane_prompt;
            use crate::prompt::dispatch::tests::command_prompt;
            use crate::test_fixtures::root::clients;
            use crate::test_fixtures::{CommandFixture, mock, root};

            fn closed(server: ServerBorrow<'_>, notification: &Notification) {
                let clients = server.clients();
                clients.with_clients(|registry| {
                    let client = registry.client_keys()[0];
                    assert_eq!(registry.client_pins(client), Some(1), "release precedes the close notification");
                });
                let pane = notification
                    .data()
                    .pane_key(b"pane")
                    .unwrap();
                assert_eq!(
                    server
                        .ui()
                        .with_pane_ui(pane, |ui| ui.has_prompt()),
                    Some(false)
                );
                let globals = server
                    .mux()
                    .globals();
                globals
                    .global_session_options()
                    .borrow_mut()
                    .set_string(b"@closed", b"seen", false);
            }
            static SINKS: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                closed,
                event_dispatch::hook_monitor,
                event_dispatch::wait_for,
            );
            let core = CommandFixture::with_tables(&mock::EXECUTOR, &SINKS);
            let pane = root::pane(
                &core,
                Size {
                    width: 20,
                    height: 4,
                },
            );
            let client = clients::register_test_client(&core, b"prompt-release");
            let continuation = command_prompt(&core, Some(client));
            let PromptContinuation::CommandPrompt(state) = &continuation else {
                unreachable!()
            };
            let prepared = state.state();
            let capture = Rc::downgrade(
                prepared
                    .commands()
                    .as_ref()
                    .unwrap(),
            );
            set_pane_prompt(
                core.command_borrow(),
                pane,
                Some(client),
                PanePromptSpec::default(),
                continuation,
                None,
            );
            assert_eq!(
                core.client_borrow()
                    .with_clients(|registry| registry.client_pins(client)),
                Some(2)
            );
            let sink = Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .add_sink(b"pane-prompt-closed", SinkKind::HookEvent);

            // When
            pane_prompt::clear_prompt(core.server_borrow(), pane);

            // Then
            assert!(
                capture
                    .upgrade()
                    .is_none()
            );
            assert_eq!(
                core.options(OptionOwner::GlobalSession)
                    .string(b"@closed"),
                b"seen"
            );
            Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .remove_sink(sink);
        }
    }

    mod input_restoration {

        #[test]
        fn single_input_restores_before_the_extra_incremental_call_even_when_closed() {
            use soma_command::command_borrow::CommandBorrow;
            use soma_command::queue::executor::Executor;
            use soma_config::options::option_owner::OptionOwner;
            use soma_kernel::key::key::Key;
            use soma_kernel::model_key::ClientKey;
            use soma_mux::options::option_views::OptionViews;
            use soma_ui::prompt::prompt::{PromptKeyResult, PromptResult};
            use soma_ui::prompt::prompt_flags::PromptFlags;
            use soma_ui::prompt::prompt_input::PromptFire;
            use soma_ui::prompt::prompt_kind::PromptKind;
            use soma_ui::status::prompt_spec::StatusPromptSpec;
            use soma_ui::status::view::StatusView;

            use super::command_prompt;
            use crate::prompt::dispatch::key;
            use crate::test_fixtures::root::clients::register_test_client;
            use crate::test_fixtures::{self, CommandFixture, mock};

            fn observe(
                command: CommandBorrow<'_>,
                client: Option<ClientKey>,
                fire: &mut PromptFire,
            ) -> PromptResult {
                let client = client.unwrap();
                let first = fire
                    .input
                    .as_deref()
                    == Some(b"x");
                let close = command
                    .formats()
                    .options(OptionOwner::Global)
                    .string(b"@result")
                    == b"close";
                assert!(
                    fire.key
                        == if first {
                            PromptKeyResult::PROMPT_KEY_CLOSE
                        } else {
                            PromptKeyResult::PROMPT_KEY_HANDLED
                        }
                );
                let closed = command
                    .ui()
                    .with_client_view(client, |view| {
                        view.prompt()
                            .unwrap()
                            .is_closed()
                    })
                    .unwrap();
                let mux = command.mux();
                command
                    .ui()
                    .message_log()
                    .add(OptionViews::new(mux.mux(), mux.globals()), |message| {
                        message.bytes(
                            fire.input
                                .as_deref()
                                .unwrap(),
                        );
                        message.bytes(&[b'0' + u8::from(closed)]);
                    });
                if first && close {
                    PromptResult::PROMPT_CLOSE
                } else {
                    PromptResult::PROMPT_CONTINUE
                }
            }
            static EXECUTOR: Executor =
                Executor::new(mock::command, mock::continuation, mock::file_event, observe);
            for first_result in [PromptResult::PROMPT_CONTINUE, PromptResult::PROMPT_CLOSE] {
                let core = CommandFixture::with_executor(&EXECUTOR);
                test_fixtures::initialize_options(core.mux_borrow());
                let closed = first_result == PromptResult::PROMPT_CLOSE;
                core.mux_borrow()
                    .globals()
                    .global_options()
                    .borrow_mut()
                    .set_string(b"@result", if closed { b"close".as_slice() } else { b"continue" }, false);
                let client = register_test_client(&core, b"single-input");
                let status = StatusView::new(core.ui_borrow());
                let (_, opening) = status.set_prompt(
                    client,
                    StatusPromptSpec {
                        target: None,
                        message: None,
                        input: None,
                        flags: PromptFlags::NO_FORMAT | PromptFlags::SINGLE | PromptFlags::INCREMENTAL,
                        kind: PromptKind::PROMPT_TYPE_COMMAND,
                    },
                    command_prompt(&core, None),
                    None,
                );
                let mut input = status.prompt_input(client);
                // An incremental prompt takes its callback for the opening input; return it unobserved so only
                // the key's two calls are traced.
                if let Some(opening) = opening {
                    let _ = input.finish_input(opening, PromptResult::PROMPT_CONTINUE);
                }
                let mut redraw = 0;
                let result =
                    key(core.command_borrow(), Some(client), &mut input, Key::from_char('x'), &mut redraw);
                let expected = if closed {
                    PromptKeyResult::PROMPT_KEY_CLOSE
                } else {
                    PromptKeyResult::PROMPT_KEY_HANDLED
                };
                assert!(result == expected);
                assert_eq!(redraw, 1);
                let mut trace: Vec<_> = core
                    .ui_borrow()
                    .message_log()
                    .newest_first()
                    .into_iter()
                    .map(|entry| {
                        let (closed, bytes) = entry
                            .text
                            .split_last()
                            .unwrap();
                        (bytes.to_vec(), *closed == b'1')
                    })
                    .collect();
                trace.reverse();
                assert_eq!(trace, [(b"x".to_vec(), false), (b"=x".to_vec(), closed)]);
                assert_eq!(
                    core.ui_borrow()
                        .with_client_view(client, |view| view
                            .prompt()
                            .unwrap()
                            .is_closed()),
                    Some(closed)
                );
                let restored = input
                    .incremental(b'=')
                    .expect("the original continuation was restored");
                let _ = input.finish_input(restored, first_result);
                status.clear_prompt(client);
            }
        }

        #[test]
        fn a_live_original_never_restores_its_callback_or_close_state_into_a_replacement() {
            use std::rc::Rc;

            use soma_command::command_borrow::CommandBorrow;
            use soma_command::queue::executor::Executor;
            use soma_config::options::option_owner::OptionOwner;
            use soma_kernel::key::key::Key;
            use soma_kernel::model_key::ClientKey;
            use soma_ui::prompt::continuation::{CommandPromptState, PromptContinuation};
            use soma_ui::prompt::prompt::{PromptKeyResult, PromptResult};
            use soma_ui::prompt::prompt_flags::PromptFlags;
            use soma_ui::prompt::prompt_input::{PromptFire, PromptKeyAction};
            use soma_ui::prompt::prompt_kind::PromptKind;
            use soma_ui::status::prompt_spec::StatusPromptSpec;
            use soma_ui::status::view::StatusView;

            use super::command_prompt;
            use crate::prompt::dispatch;
            use crate::test_fixtures::root::clients::register_test_client;
            use crate::test_fixtures::{self, CommandFixture, mock};

            fn replace(
                command: CommandBorrow<'_>,
                client: Option<ClientKey>,
                fire: &mut PromptFire,
            ) -> PromptResult {
                assert!(fire.key == PromptKeyResult::PROMPT_KEY_CLOSE);
                let options = command
                    .mux()
                    .globals()
                    .global_options();
                if fire
                    .input
                    .as_deref()
                    == Some(b"replacement")
                {
                    options
                        .borrow_mut()
                        .set_string(b"@trace", b",replacement-input", true);
                    return PromptResult::PROMPT_CONTINUE;
                }
                options
                    .borrow_mut()
                    .set_string(b"@trace", b"original-input,replacement-installed", false);
                let client = client.unwrap();
                let retained = command
                    .clients()
                    .with_clients(|clients| {
                        clients
                            .client_keys()
                            .into_iter()
                            .find(|key| *key != client)
                            .unwrap()
                    });
                let ui = command.ui();
                let original = ui
                    .views()
                    .take(client)
                    .unwrap();
                ui.with_client_view_mut(retained, |view| *view = original)
                    .unwrap();
                ui.views()
                    .register(client);
                let _ = StatusView::new(ui).set_prompt(
                    client,
                    StatusPromptSpec {
                        target: None,
                        message: None,
                        input: Some(b"replacement"),
                        flags: PromptFlags::NO_FORMAT,
                        kind: PromptKind::PROMPT_TYPE_COMMAND,
                    },
                    PromptContinuation::CommandPrompt(CommandPromptState::new(
                        Box::default(),
                        PromptFlags::empty(),
                        PromptKind::PROMPT_TYPE_COMMAND,
                        None,
                        Vec::new(),
                        0,
                        Vec::new(),
                    )),
                    None,
                );
                assert!(
                    fire.identity
                        .get(),
                    "retained original remains live during replacement"
                );
                PromptResult::PROMPT_CLOSE
            }
            static EXECUTOR: Executor =
                Executor::new(mock::command, mock::continuation, mock::file_event, replace);
            for (flags, key, expected) in [
                (PromptFlags::empty(), Key::from_char('\r'), PromptKeyResult::PROMPT_KEY_CLOSE),
                (PromptFlags::KEY, Key::UP, PromptKeyResult::PROMPT_KEY_CLOSE),
                (PromptFlags::NUMERIC, Key::from_char('x'), PromptKeyResult::PROMPT_KEY_NOT_HANDLED),
            ] {
                let core = CommandFixture::with_executor(&EXECUTOR);
                test_fixtures::initialize_options(core.mux_borrow());
                let ui = core.ui_borrow();
                let client = register_test_client(&core, b"original");
                let retained = register_test_client(&core, b"retained");
                let status = StatusView::new(ui);
                let _ = status.set_prompt(
                    client,
                    StatusPromptSpec {
                        target: None,
                        message: None,
                        input: None,
                        flags: PromptFlags::NO_FORMAT | flags,
                        kind: PromptKind::PROMPT_TYPE_COMMAND,
                    },
                    command_prompt(&core, None),
                    None,
                );
                let mut input = status.prompt_input(client);
                let mut redraw = 0;
                let pending = input.handle_key(key, &mut redraw);
                let PromptKeyAction::Callback(call, _) = &pending else {
                    panic!("original input must be delivered")
                };
                let identity = Rc::clone(&call.identity);
                let result =
                    dispatch::action(core.command_borrow(), Some(client), &mut input, pending, &mut redraw);
                core.mux_borrow()
                    .globals()
                    .global_options()
                    .borrow_mut()
                    .set_string(b"@trace", b",dispatch-returned", true);

                assert!(result == expected, "{flags:?}");
                assert_eq!(redraw, 0);
                assert!(identity.get());
                assert_eq!(
                    ui.with_client_view(client, |view| view
                        .prompt()
                        .unwrap()
                        .is_closed()),
                    Some(false)
                );
                assert_eq!(
                    ui.with_client_view(retained, |view| view
                        .prompt()
                        .unwrap()
                        .is_closed()),
                    Some(false)
                );
                let pending = input.handle_key(Key::from_char('\r'), &mut redraw);
                let PromptKeyAction::Callback(call, _) = &pending else {
                    panic!("replacement input must be ready")
                };
                assert!(!Rc::ptr_eq(&call.identity, &identity));
                assert!(
                    dispatch::action(core.command_borrow(), Some(client), &mut input, pending, &mut redraw)
                        == PromptKeyResult::PROMPT_KEY_HANDLED
                );
                assert_eq!(redraw, 1);
                status.clear_prompt(retained);
                assert!(!identity.get());
                assert_eq!(
                    core.options(OptionOwner::Global)
                        .string(b"@trace"),
                    b"original-input,replacement-installed,dispatch-returned,replacement-input"
                );
                status.clear_prompt(client);
            }
        }
    }

    mod live_edit_inputs {

        #[test]
        fn acceptance_reads_current_limit_and_stores_c_string_history_before_callback() {
            use bstr::BString;
            use soma_command::command_borrow::CommandBorrow;
            use soma_command::queue::executor::Executor;
            use soma_config::options::option_owner::OptionOwner;
            use soma_kernel::key::key::Key;
            use soma_kernel::model_key::ClientKey;
            use soma_text::c_string::c_string_bytes;
            use soma_ui::prompt::history_view::PromptHistoryView;
            use soma_ui::prompt::options::PromptOptions;
            use soma_ui::prompt::prompt::{Prompt, PromptKeyResult, PromptResult};
            use soma_ui::prompt::prompt_input::{
                PromptCallbackAction, PromptFire, PromptInput, PromptKeyAction,
            };
            use soma_ui::prompt::prompt_kind::PromptKind;

            use super::command_prompt;
            use crate::prompt::dispatch;
            use crate::test_fixtures::{self, CommandFixture, mock};

            fn observe(command: CommandBorrow<'_>, _: Option<ClientKey>, fire: &mut PromptFire) -> PromptResult {
                if fire
                    .input
                    .as_deref()
                    == Some(b"old")
                {
                    return PromptResult::PROMPT_CONTINUE;
                }
                assert_eq!(
                    fire.input
                        .as_deref()
                        .map(c_string_bytes),
                    Some(b"new".as_slice())
                );
                assert!(fire.key == PromptKeyResult::PROMPT_KEY_CLOSE);
                let history = PromptHistoryView::new(
                    command
                        .ui()
                        .history(),
                );
                assert_eq!(history.entries(PromptKind::PROMPT_TYPE_COMMAND), [BString::from("new")]);
                let options = command
                    .mux()
                    .globals()
                    .global_options();
                options
                    .borrow_mut()
                    .set_number(b"prompt-history-limit", 2);
                options
                    .borrow_mut()
                    .set_string(b"@called", b"yes", false);
                PromptResult::PROMPT_CONTINUE
            }
            static EXECUTOR: Executor =
                Executor::new(mock::command, mock::continuation, mock::file_event, observe);
            let core = CommandFixture::with_executor(&EXECUTOR);
            test_fixtures::initialize_options(core.mux_borrow());
            let input = core
                .ui_borrow()
                .prompt();
            core.mux_borrow()
                .globals()
                .global_options()
                .borrow_mut()
                .set_string(b"@called", b"", false);
            let mut old = Prompt::new(
                input,
                PromptOptions {
                    input: BString::from("old"),
                    continuation: Some(command_prompt(&core, None)),
                    ..Default::default()
                },
            );
            let mut adapter = PromptInput::new(input, |edit: &mut dyn FnMut(&mut Prompt)| edit(&mut old));
            dispatch::key(core.command_borrow(), None, &mut adapter, Key::from_char('\r'), &mut 0);
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_number(b"prompt-history-limit", 1);
            let mut prompt = Prompt::new(
                core.ui_borrow()
                    .prompt(),
                PromptOptions {
                    continuation: Some(command_prompt(&core, None)),
                    ..Default::default()
                },
            );
            let mut redraw = 0;
            let mut adapter = PromptInput::new(input, |edit: &mut dyn FnMut(&mut Prompt)| edit(&mut prompt));
            for byte in b"new\0ignored" {
                dispatch::key(
                    core.command_borrow(),
                    None,
                    &mut adapter,
                    Key::from_char(char::from(*byte)),
                    &mut redraw,
                );
            }
            let PromptKeyAction::Callback(call, PromptCallbackAction::Done) =
                adapter.handle_key(Key::from_char('\r'), &mut redraw)
            else {
                panic!("acceptance must prepare its callback");
            };
            assert_eq!(
                core.options(OptionOwner::Global)
                    .string(b"@called"),
                b""
            );
            assert_eq!(
                call.input
                    .as_deref(),
                Some(b"new\0ignored".as_slice())
            );
            assert!(!dispatch::fire(core.command_borrow(), None, &mut adapter, call));
            assert_eq!(
                core.options(OptionOwner::Global)
                    .string(b"@called"),
                b"yes"
            );
        }
    }

    mod reentrancy {

        /// Given a prompt visible in its owner, when an input callback destroys it, then dispatch stops safely.
        #[test]
        fn a_key_callback_can_remove_the_visible_owner() {
            use soma_command::command_borrow::CommandBorrow;
            use soma_command::queue::executor::Executor;
            use soma_config::options::option_owner::OptionOwner;
            use soma_kernel::key::key::Key;
            use soma_kernel::model_key::ClientKey;
            use soma_ui::prompt::prompt::{PromptKeyResult, PromptResult};
            use soma_ui::prompt::prompt_flags::PromptFlags;
            use soma_ui::prompt::prompt_input::PromptFire;
            use soma_ui::prompt::prompt_kind::PromptKind;
            use soma_ui::status::prompt_spec::StatusPromptSpec;
            use soma_ui::status::view::StatusView;

            use super::super::tests::command_prompt;
            use crate::prompt::dispatch::key;
            use crate::test_fixtures::root::clients::register_test_client;
            use crate::test_fixtures::{self, CommandFixture, mock};

            fn remove(
                command: CommandBorrow<'_>,
                client: Option<ClientKey>,
                fire: &mut PromptFire,
            ) -> PromptResult {
                let client = client.unwrap();
                assert_eq!(
                    command
                        .ui()
                        .with_client_view(client, |view| view
                            .prompt()
                            .is_some()),
                    Some(true),
                    "callbacks still see their owner"
                );
                StatusView::new(command.ui()).clear_prompt(client);
                assert!(
                    !fire
                        .identity
                        .get(),
                    "free runs during input delivery"
                );
                let options = command
                    .mux()
                    .globals()
                    .global_session_options();
                options
                    .borrow_mut()
                    .set_string(b"@freed", b"yes", false);
                PromptResult::PROMPT_CONTINUE
            }
            static EXECUTOR: Executor =
                Executor::new(mock::command, mock::continuation, mock::file_event, remove);
            let core = CommandFixture::with_executor(&EXECUTOR);
            test_fixtures::initialize_options(core.mux_borrow());
            let client = register_test_client(&core, b"remove-prompt");
            let status = StatusView::new(core.ui_borrow());
            let _ = status.set_prompt(
                client,
                StatusPromptSpec {
                    target: None,
                    message: None,
                    input: None,
                    flags: PromptFlags::KEY,
                    kind: PromptKind::PROMPT_TYPE_COMMAND,
                },
                command_prompt(&core, None),
                None,
            );
            let mut redraw = 0;
            let result =
                key(core.command_borrow(), Some(client), &mut status.prompt_input(client), Key::UP, &mut redraw);
            assert!(result == PromptKeyResult::PROMPT_KEY_CLOSE);
            assert_eq!(
                core.options(OptionOwner::GlobalSession)
                    .string(b"@freed"),
                b"yes"
            );
            assert_eq!(
                core.ui_borrow()
                    .with_client_view(client, |view| view
                        .prompt()
                        .is_none()),
                Some(true)
            );
        }

        #[test]
        fn callback_can_drop_its_prompt_without_dropping_the_active_closure() {
            use std::rc::Rc;

            use soma_command::command_borrow::CommandBorrow;
            use soma_command::queue::executor::Executor;
            use soma_kernel::key::key::Key;
            use soma_kernel::model_key::ClientKey;
            use soma_ui::prompt::continuation::PromptContinuation;
            use soma_ui::prompt::prompt::PromptResult;
            use soma_ui::prompt::prompt_flags::PromptFlags;
            use soma_ui::prompt::prompt_input::{PromptFire, PromptKeyAction};
            use soma_ui::prompt::prompt_kind::PromptKind;
            use soma_ui::status::prompt_spec::StatusPromptSpec;
            use soma_ui::status::view::StatusView;

            use super::super::tests::command_prompt;
            use crate::prompt::dispatch::fire;
            use crate::test_fixtures::root::clients::register_test_client;
            use crate::test_fixtures::{self, CommandFixture, mock};

            fn drop_owner(
                command: CommandBorrow<'_>,
                client: Option<ClientKey>,
                fire: &mut PromptFire,
            ) -> PromptResult {
                let PromptContinuation::CommandPrompt(state) = &fire.continuation else {
                    panic!("input must retain the real command continuation");
                };
                let prepared = state.state();
                let capture = Rc::downgrade(
                    prepared
                        .commands()
                        .as_ref()
                        .unwrap(),
                );
                drop(
                    command
                        .ui()
                        .views()
                        .take(client.unwrap()),
                );
                assert!(
                    !fire
                        .identity
                        .get()
                );
                assert!(
                    capture
                        .upgrade()
                        .is_some(),
                    "the in-flight continuation outlives its owner"
                );
                PromptResult::PROMPT_CLOSE
            }
            static EXECUTOR: Executor =
                Executor::new(mock::command, mock::continuation, mock::file_event, drop_owner);
            let core = CommandFixture::with_executor(&EXECUTOR);
            test_fixtures::initialize_options(core.mux_borrow());
            let client = register_test_client(&core, b"drop-prompt");
            let continuation = command_prompt(&core, None);
            let PromptContinuation::CommandPrompt(state) = &continuation else {
                unreachable!()
            };
            let prepared = state.state();
            let capture = Rc::downgrade(
                prepared
                    .commands()
                    .as_ref()
                    .unwrap(),
            );
            let status = StatusView::new(core.ui_borrow());
            let _ = status.set_prompt(
                client,
                StatusPromptSpec {
                    target: None,
                    message: None,
                    input: None,
                    flags: PromptFlags::empty(),
                    kind: PromptKind::PROMPT_TYPE_COMMAND,
                },
                continuation,
                None,
            );
            let mut input = status.prompt_input(client);
            let PromptKeyAction::Callback(call, _) = input.handle_key(Key::from_char('\u{1b}'), &mut 0) else {
                panic!("cancellation delivers input");
            };
            let alive = Rc::clone(&call.identity);
            let dropped = fire(core.command_borrow(), Some(client), &mut input, call);

            assert!(dropped);
            assert!(!alive.get());
            assert!(
                core.ui_borrow()
                    .with_client_view(client, |_| ())
                    .is_none()
            );
            assert!(
                capture
                    .upgrade()
                    .is_none(),
                "dispatch releases the active continuation after return"
            );
        }
    }

    mod prompt_callbacks {
        use soma_kernel::key::key::Key;
        use soma_kernel::model_key::{ClientKey, ClientPin};
        use soma_ui::prompt::prompt::{PromptKeyResult, PromptResult};
        use soma_ui::prompt::prompt_flags::PromptFlags;
        use soma_ui::prompt::prompt_input::PromptKeyAction;
        use soma_ui::prompt::prompt_kind::PromptKind;
        use soma_ui::status::prompt_spec::StatusPromptSpec;
        use soma_ui::status::view::{PromptAutoAccept, StatusView};

        use super::command_prompt;
        use crate::prompt::dispatch;
        use crate::test_fixtures::root::clients::register_test_client;
        use crate::test_fixtures::{self, CommandFixture};

        /// A registered client whose prompt uses the inherited global options.
        fn prompt_client(core: &CommandFixture) -> ClientKey {
            test_fixtures::initialize_options(core.mux_borrow());
            let key = register_test_client(core, b"prompt-test");
            core.client_borrow()
                .with_clients_mut(|clients| {
                    clients
                        .client_mut(key)
                        .unwrap()
                        .forget_fd();
                });
            key
        }

        /// C status.c:600–606 publishes the owner before synchronously starting incremental input.
        #[test]
        fn incremental_input_runs_before_set_returns_with_its_owner_published() {
            use soma_command::command_borrow::CommandBorrow;
            use soma_command::queue::executor::Executor;
            use soma_config::options::option_owner::OptionOwner;
            use soma_tty::client_tty::tty::TtyFlags;
            use soma_ui::prompt::prompt_input::PromptFire;

            use crate::prompt::dispatch::fire;
            use crate::test_fixtures::{CommandFixture, mock};

            fn observe(
                command: CommandBorrow<'_>,
                owner: Option<ClientKey>,
                fire: &mut PromptFire,
            ) -> PromptResult {
                let client = command
                    .clients()
                    .with_clients(|clients| clients.client_keys()[0]);
                assert_eq!(owner, Some(client));
                assert_eq!(
                    fire.input
                        .as_deref(),
                    Some(b"=".as_slice())
                );
                assert!(fire.key == PromptKeyResult::PROMPT_KEY_HANDLED);
                command
                    .ui()
                    .with_client_and_view_mut(client, |owner, view| {
                        assert!(
                            view.prompt()
                                .is_some()
                        );
                        assert!(
                            !owner
                                .tty()
                                .flags()
                                .contains(TtyFlags::FREEZE)
                        );
                    })
                    .unwrap();
                command
                    .mux()
                    .globals()
                    .global_options()
                    .borrow_mut()
                    .set_string(b"@calls", b"x", true);
                PromptResult::PROMPT_CONTINUE
            }
            static EXECUTOR: Executor =
                Executor::new(mock::command, mock::continuation, mock::file_event, observe);
            let core = CommandFixture::with_executor(&EXECUTOR);
            let ui = core.ui_borrow();
            let client = prompt_client(&core);
            let (accept, initial) = StatusView::new(ui).set_prompt(
                client,
                StatusPromptSpec {
                    target: None,
                    message: Some(b"Search: "),
                    input: Some(b"initial"),
                    flags: PromptFlags::INCREMENTAL,
                    kind: PromptKind::PROMPT_TYPE_SEARCH,
                },
                command_prompt(&core, None),
                None,
            );
            fire(
                core.command_borrow(),
                Some(client),
                &mut StatusView::new(ui).prompt_input(client),
                initial.unwrap(),
            );
            assert_eq!(accept, PromptAutoAccept::Skip);
            assert_eq!(
                core.options(OptionOwner::Global)
                    .string(b"@calls"),
                b"x",
                "initial input must not wait for a queue turn"
            );
            StatusView::new(ui).clear_prompt(client);
            assert_eq!(
                core.options(OptionOwner::Global)
                    .string(b"@calls"),
                b"x",
                "teardown must not deliver another input"
            );
        }

        /// Given a retained prompt callback, when its client is removed, then it closes without calling user code.
        #[test]
        fn a_removed_client_closes_without_calling_the_input_callback() {
            use soma_queue::queue_owner::QueueOwner;
            // Given
            let core = test_fixtures::test_core();
            let ui = core.ui_borrow();
            let client = prompt_client(&core);
            let (accept, _) = StatusView::new(ui).set_prompt(
                client,
                StatusPromptSpec {
                    target: None,
                    message: Some(b"Input: "),
                    input: None,
                    flags: PromptFlags::empty(),
                    kind: PromptKind::PROMPT_TYPE_COMMAND,
                },
                command_prompt(&core, None),
                None,
            );
            assert_eq!(accept, PromptAutoAccept::Skip);
            let status = StatusView::new(ui);
            let (_, pending, _) = status.handle_prompt_key(client, Key::from_char('\r'), None);
            let PromptKeyAction::Callback(mut call, _) = pending else {
                panic!("acceptance produces input")
            };
            assert!(call.key == PromptKeyResult::PROMPT_KEY_CLOSE);
            status.clear_prompt(client);
            assert!(
                core.client_borrow()
                    .with_clients_mut(|clients| clients.detach_client(client))
            );
            core.client_borrow()
                .pins()
                .release(ClientPin::new(client));
            let removed = core
                .client_borrow()
                .with_clients_mut(|clients| {
                    clients
                        .remove_client(client)
                        .expect("unpinned client")
                });
            drop(removed);
            drop(
                ui.views()
                    .take(client),
            );

            // When
            let result = dispatch::deliver(core.command_borrow(), None, &mut call);

            // Then
            assert!(result == PromptResult::PROMPT_CLOSE);
            for owner in [QueueOwner::Global, QueueOwner::Client(client)] {
                assert!(
                    core.client_borrow()
                        .queue()
                        .with_queue(owner, |queue| queue
                            .items()
                            .is_empty()),
                    "removed status client must not enqueue input"
                );
            }
            let (_, released) = status
                .prompt_input(client)
                .finish_input(call, result);
            released
                .unwrap()
                .release(
                    core.client_borrow()
                        .pins(),
                );
        }
    }
}
