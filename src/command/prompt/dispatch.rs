use crate::command::CommandBorrow;
use crate::command::queue::queues::CommandQueues;
use crate::kernel::key::Key;
use crate::kernel::model_key::ClientKey;
use crate::kernel::model_key::PaneKey;
use crate::kernel::mouse::MouseEvent;
use crate::text::c_string_bytes;
use crate::ui::mode::Modes;
use crate::ui::prompt::{
    Prompt, PromptContinuation, PromptFire, PromptInput, PromptKeyAction, PromptKeyResult, PromptResult,
};
use crate::ui::status::view::StatusView;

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
) -> crate::ui::pane::prompt::PaneKeyOutcome {
    let ui = command.ui();
    let prompts = crate::ui::pane::prompt::PanePrompts::new(ui, ui.prompt());
    let (identity, pending, mut redraw) = prompts.key(pane, client, key, mouse);
    let Some(identity) = identity else {
        return crate::ui::pane::prompt::PaneKeyOutcome::NOT_HANDLED;
    };
    let result = action(command, client, &mut prompts.input(pane), pending, &mut redraw);
    prompts.finish_key(pane, &identity, result, redraw)
}

/// Interprets one owned input at its original synchronous delivery point.
pub(crate) fn deliver(
    command: CommandBorrow<'_>,
    client: Option<ClientKey>,
    fire: &mut PromptFire,
) -> PromptResult {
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
            super::command::handle_input(state, command, client, &fire.identity, input, fire.key)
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
                .with_mode(*mode, |context| {
                    crate::command::interaction::mode::switch::window_switch_prompt_callback(
                        context, input, fire.key,
                    )
                })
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
        PromptContinuation::Probe(probe) => probe_dispatch::run(command, client, input, fire.key, probe),
    }
}

/// Revalidates the client captured by the former owner adapter before interpreting input.
fn delivery_client(
    command: CommandBorrow<'_>,
    client: Option<ClientKey>,
    route: &crate::ui::prompt::continuation::PromptClient,
) -> Option<Option<ClientKey>> {
    use crate::ui::prompt::continuation::PromptClient;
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
            crate::command::interaction::mode::list::search::TreeSearchController::search_callback(
                command, &tree, input, key,
            )
        }
        PromptContinuation::TreeFilter(_) => {
            crate::command::interaction::mode::list::search::TreeSearchController::filter_callback(
                command, &tree, input, key,
            )
        }
        PromptContinuation::TreeAction {
            action,
            ..
        } => crate::command::interaction::mode::tree::window_tree_prompt_callback(
            command, *action, context, &tree, client, input, key,
        ),
        PromptContinuation::CustomizeConfirm {
            tagged,
            ..
        } => crate::command::interaction::mode::customize::input::confirm_input(
            command, context, &tree, *tagged, input,
        ),
        PromptContinuation::CustomizeEdit {
            item,
            action,
            ..
        } => crate::command::interaction::mode::customize::input::window_customize_prompt_callback(
            command, context, *action, item, client, input, key,
        ),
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
    let result = deliver(command, client, &mut fire);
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
            let single = matches!(action, crate::ui::prompt::prompt_input::PromptCallbackAction::Single);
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

/// Outside command's test build no probe observer exists: only `command::test_support::prompt_probe` builds one. The
/// probe itself may still be inhabited (ui's test support can be on in the same build), so it is not destructured.
#[cfg(not(any(test, feature = "test-support")))]
mod probe_dispatch {
    use super::*;

    /// Never reached: nothing outside the test build can build a probe observer.
    pub(super) fn run(
        _: CommandBorrow<'_>,
        _: Option<ClientKey>,
        _: Option<&[u8]>,
        _: PromptKeyResult,
        _: &mut crate::ui::prompt::continuation::probe::PromptProbe,
    ) -> PromptResult {
        PromptResult::PROMPT_CONTINUE
    }
}

/// Test builds deliver prompt input to the observer `command::test_support::prompt_probe` built.
#[cfg(any(test, feature = "test-support"))]
mod probe_dispatch {
    use super::*;
    use crate::command::test_support::prompt_probe::Observer;

    /// Delivers one input to the probe's observer.
    ///
    /// # Panics
    /// Panics if the probe's input is not an [`Observer`]: delivering nothing would silently drop the test's
    /// observation.
    pub(super) fn run(
        command: CommandBorrow<'_>,
        client: Option<ClientKey>,
        input: Option<&[u8]>,
        key: PromptKeyResult,
        probe: &mut crate::ui::prompt::continuation::probe::PromptProbe,
    ) -> PromptResult {
        let Some(observer) = probe
            .input_mut()
            .downcast_mut::<Observer>()
        else {
            panic!("prompt probe input without a command observer");
        };
        observer(command, client, input, key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::prompt::dispatch;
    use crate::command::test_support::CommandFixture;
    use crate::command::test_support::prompt_probe as probe;
    use crate::command::test_support::root::inert_prompt_continuation;
    use crate::ui::prompt::continuation::probe::PromptProbe;
    use crate::ui::prompt::options::PromptOptions;
    use crate::ui::prompt::{PromptFlags, PromptKind};
    use crate::ui::test_support as U;
    use std::rc::Rc;

    fn prompt_fixture(core: &CommandFixture) -> Prompt {
        U::prompt::fixture(
            core.mux_borrow()
                .widths(),
        )
    }

    mod admission {
        use super::*;
        use crate::kernel::geometry::Size;
        use crate::ui::pane::prompt::PanePrompts;

        /// Given a pane without a prompt, when input or an update arrives, then neither creates one.
        #[test]
        fn an_absent_prompt_ignores_keys_and_updates() {
            // Given
            let core = crate::command::test_support::test_core();
            let ui = core.ui_borrow();
            let pane = crate::command::test_support::root::pane(&core, Size::default());

            // When
            let prompts = PanePrompts::new(ui, ui.prompt());
            prompts.update(pane, b"new", b"");
            let result = dispatch::pane_key(core.command_borrow(), pane, None, Key::from_char('x'), None);

            // Then
            assert!(result.result == PromptKeyResult::PROMPT_KEY_NOT_HANDLED);
            assert!(!result.close);
            ui.with_pane_ui(pane, |ui| {
                assert!(U::pane_ui::prompt(ui).is_none(), "an update must not install a missing prompt");
            });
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
            // Given
            let core = crate::command::test_support::test_core();
            let ui = core.ui_borrow();
            let pane = crate::command::test_support::root::pane(&core, Size::default());
            let prompt = Prompt::new(
                ui.prompt(),
                PromptOptions {
                    continuation: Some(inert_prompt_continuation()),
                    ..Default::default()
                },
            );
            ui.with_pane_ui_mut(pane, |ui| {
                let data = Rc::new(U::pane_prompt::new(None, PromptKind::PROMPT_TYPE_INVALID));
                U::pane_ui::install_prompt(ui, prompt, data)
            });

            // When
            let result = dispatch::pane_key(core.command_borrow(), pane, None, Key::MOUSE, None);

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
        use super::*;
        use crate::command::test_support::prompt_probe;
        use crate::events::Events;
        use crate::kernel::geometry::Size;
        use crate::mux::test_support::{self, model_registry, pane, pane_records_mut, window_registry_mut};
        use crate::mux::window::WindowRegistryMut;
        use crate::server::pane_prompt::clear_prompt;
        use crate::server::test_support::probe;
        use std::cell::Cell as Flag;

        /// Given a pane prompt, when cleared, then its owner is removed and freed before the close event.
        #[test]
        fn the_free_callback_precedes_the_reentrant_close_notification() {
            // Given
            let core = crate::command::test_support::test_core();
            let ui = core.ui_borrow();
            let pane = core
                .mux_borrow()
                .with_registry_and_screens_mut(|registry, records| {
                    let window = test_support::window(core.mux_borrow(), Size::default());
                    let window =
                        window_registry_mut::create_window(&mut WindowRegistryMut::new(registry), window);
                    model_registry::pin_window(registry, window).unwrap();
                    let settings = crate::mux::emulator_settings::default_emulator_settings().window_defaults;
                    let (pane, screens, _, _) = pane::new(core.mux_borrow(), window, 0, 0, settings);
                    let pane = pane_records_mut::create_pane(registry, pane);
                    records
                        .register(pane, screens)
                        .unwrap();
                    registry
                        .window_mut(window)
                        .unwrap()
                        .insert_pane_at(0, 0, pane);
                    pane
                });
            ui.panes()
                .register(pane);
            let freed = Rc::new(Flag::new(false));
            let on_free = Rc::clone(&freed);
            let prompt = Prompt::new(
                ui.prompt(),
                PromptOptions {
                    continuation: Some(PromptContinuation::Probe(PromptProbe::new(
                        prompt_probe::observer(|_, _, _, _| crate::ui::prompt::PromptResult::PROMPT_CONTINUE),
                        Some(Box::new(move || on_free.set(true))),
                    ))),
                    ..Default::default()
                },
            );
            ui.with_pane_ui_mut(pane, |ui| {
                let data = Rc::new(U::pane_prompt::new(None, PromptKind::PROMPT_TYPE_INVALID));
                U::pane_ui::install_prompt(ui, prompt, data)
            });
            let seen = Rc::new(Flag::new(false));
            let notified = Rc::clone(&seen);
            let sink = Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .add_sink(
                b"pane-prompt-closed",
                probe::sink(move |context| {
                    assert!(freed.get(), "the prompt must be freed before its close notification");
                    let server = context.server();
                    server
                        .ui()
                        .with_pane_ui(pane, |ui| {
                            assert!(!ui.has_prompt(), "the prompt owner has been removed");
                        });
                    notified.set(true);
                }),
            );

            // When
            clear_prompt(core.server_borrow(), pane);

            // Then
            assert!(seen.get(), "one close notification must reach the reentrant sink");
            Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .remove_sink(sink);
        }
    }

    mod input_restoration {
        use super::*;
        use std::cell::RefCell;

        #[test]
        fn single_input_restores_before_the_extra_incremental_call_even_when_closed() {
            let core = crate::command::test_support::test_core();
            for first_result in [PromptResult::PROMPT_CONTINUE, PromptResult::PROMPT_CLOSE] {
                let owner = Rc::new(RefCell::new(None::<Box<Prompt>>));
                let callback_owner = Rc::clone(&owner);
                let trace = Rc::new(RefCell::new(Vec::new()));
                let callback_trace = Rc::clone(&trace);
                let prompt = Prompt::new(
                    core.ui_borrow()
                        .prompt(),
                    PromptOptions {
                        flags: PromptFlags::NO_FORMAT | PromptFlags::SINGLE | PromptFlags::INCREMENTAL,
                        continuation: Some(probe::input(move |_, _, bytes, key| {
                            let mut slot = callback_owner.borrow_mut();
                            let prompt = slot
                                .as_deref_mut()
                                .unwrap();
                            assert!(!U::prompt::input_ready(prompt));
                            let mut trace = callback_trace.borrow_mut();
                            let first = trace.is_empty();
                            assert!(
                                key == if first {
                                    PromptKeyResult::PROMPT_KEY_CLOSE
                                } else {
                                    PromptKeyResult::PROMPT_KEY_HANDLED
                                }
                            );
                            trace.push((
                                bytes
                                    .unwrap()
                                    .to_vec(),
                                prompt.is_closed(),
                            ));
                            if first {
                                first_result
                            } else {
                                PromptResult::PROMPT_CONTINUE
                            }
                        })),
                        ..Default::default()
                    },
                );
                *owner.borrow_mut() = Some(prompt);
                let mut input = PromptInput::new(
                    core.ui_borrow()
                        .prompt(),
                    |edit| {
                        let mut slot = owner.borrow_mut();
                        edit(
                            slot.as_deref_mut()
                                .unwrap(),
                        );
                    },
                );
                let mut redraw = 0;

                let result = crate::command::prompt::dispatch::key(
                    core.command_borrow(),
                    None,
                    &mut input,
                    Key::from_char('x'),
                    &mut redraw,
                );

                let closed = first_result == PromptResult::PROMPT_CLOSE;
                let expected = if closed {
                    PromptKeyResult::PROMPT_KEY_CLOSE
                } else {
                    PromptKeyResult::PROMPT_KEY_HANDLED
                };
                assert!(result == expected);
                assert_eq!(redraw, 1);
                assert_eq!(*trace.borrow(), [(b"x".to_vec(), false), (b"=x".to_vec(), closed)]);
                let prompt = owner
                    .borrow_mut()
                    .take()
                    .unwrap();
                assert_eq!(prompt.is_closed(), closed);
                assert!(U::prompt::input_ready(&prompt));
            }
        }

        #[test]
        fn a_live_original_never_restores_its_callback_or_close_state_into_a_replacement() {
            let core = crate::command::test_support::test_core();
            crate::command::test_support::initialize_options(core.mux_borrow());
            let ui = core.ui_borrow();
            for (flags, key, expected) in [
                (PromptFlags::empty(), Key::from_char('\r'), PromptKeyResult::PROMPT_KEY_CLOSE),
                (PromptFlags::KEY, Key::UP, PromptKeyResult::PROMPT_KEY_CLOSE),
                (PromptFlags::NUMERIC, Key::from_char('x'), PromptKeyResult::PROMPT_KEY_NOT_HANDLED),
            ] {
                let owner = Rc::new(RefCell::new(None::<Box<Prompt>>));
                let retained = Rc::new(RefCell::new(Vec::new()));
                let trace = Rc::new(RefCell::new(Vec::new()));
                let callback_owner = Rc::clone(&owner);
                let callback_retained = Rc::clone(&retained);
                let callback_trace = Rc::clone(&trace);
                let free_trace = Rc::clone(&trace);
                let original = Prompt::new(
                    ui.prompt(),
                    PromptOptions {
                        flags: PromptFlags::NO_FORMAT | flags,
                        continuation: Some(PromptContinuation::Probe(PromptProbe::new(
                            probe::observer(move |command, _, _, result| {
                                assert!(result == PromptKeyResult::PROMPT_KEY_CLOSE);
                                callback_trace
                                    .borrow_mut()
                                    .push("original-input");
                                let replacement_trace = Rc::clone(&callback_trace);
                                let replacement = Prompt::new(
                                    command
                                        .ui()
                                        .prompt(),
                                    PromptOptions {
                                        input: b"replacement"
                                            .as_slice()
                                            .into(),
                                        flags: PromptFlags::NO_FORMAT,
                                        continuation: Some(probe::input(move |_, _, input, _| {
                                            assert_eq!(input, Some(b"replacement".as_slice()));
                                            replacement_trace
                                                .borrow_mut()
                                                .push("replacement-input");
                                            PromptResult::PROMPT_CONTINUE
                                        })),
                                        ..Default::default()
                                    },
                                );
                                let original = callback_owner
                                    .borrow_mut()
                                    .replace(replacement)
                                    .unwrap();
                                // Both identities remain live, so liveness alone cannot authorize restoration.
                                callback_retained
                                    .borrow_mut()
                                    .push(original);
                                callback_trace
                                    .borrow_mut()
                                    .push("replacement-installed");
                                PromptResult::PROMPT_CLOSE
                            }),
                            Some(Box::new(move || {
                                free_trace
                                    .borrow_mut()
                                    .push("original-free")
                            })),
                        ))),
                        ..Default::default()
                    },
                );
                let identity = U::prompt::identity(&original);
                *owner.borrow_mut() = Some(original);
                let mut input = PromptInput::new(ui.prompt(), |edit| {
                    let mut slot = owner.borrow_mut();
                    if let Some(prompt) = slot.as_deref_mut() {
                        edit(prompt);
                    }
                });
                let mut redraw = 0;

                let result = crate::command::prompt::dispatch::key(
                    core.command_borrow(),
                    None,
                    &mut input,
                    key,
                    &mut redraw,
                );
                trace
                    .borrow_mut()
                    .push("dispatch-returned");

                assert!(result == expected, "{flags:?}");
                assert_eq!(redraw, 0);
                assert!(identity.get());
                {
                    let slot = owner.borrow();
                    let replacement = slot
                        .as_ref()
                        .unwrap();
                    assert!(!U::prompt::has_identity(replacement, &identity));
                    assert!(!replacement.is_closed());
                    assert!(U::prompt::input_ready(replacement));
                }
                {
                    let retained = retained.borrow();
                    assert!(U::prompt::has_identity(&retained[0], &identity));
                    assert!(!U::prompt::input_ready(&retained[0]));
                    assert!(!retained[0].is_closed());
                }
                assert!(
                    crate::command::prompt::dispatch::key(
                        core.command_borrow(),
                        None,
                        &mut input,
                        Key::from_char('\r'),
                        &mut redraw
                    ) == PromptKeyResult::PROMPT_KEY_HANDLED
                );
                assert_eq!(redraw, 1);
                let retained = std::mem::take(&mut *retained.borrow_mut());
                for prompt in retained {
                    prompt
                        .free()
                        .release(
                            core.client_borrow()
                                .queue(),
                            core.client_borrow()
                                .pins(),
                            ui.prompt()
                                .panes(),
                        );
                }
                assert!(!identity.get());
                assert_eq!(
                    *trace.borrow(),
                    [
                        "original-input",
                        "replacement-installed",
                        "dispatch-returned",
                        "replacement-input",
                        "original-free"
                    ]
                );
            }
        }
    }

    mod live_edit_inputs {
        use super::*;
        use crate::text::utf8::Utf8Char;
        use crate::ui::prompt::history_view::PromptHistoryView;
        use crate::ui::prompt::prompt_input::PromptCallbackAction;
        use bstr::BString;

        #[test]
        fn acceptance_reads_current_limit_and_stores_c_string_history_before_callback() {
            let core = crate::command::test_support::test_core();
            crate::command::test_support::initialize_options(core.mux_borrow());
            let input = core
                .ui_borrow()
                .prompt();
            U::history_view::add(
                &PromptHistoryView::new(input.history()),
                b"old",
                PromptKind::PROMPT_TYPE_COMMAND,
                10,
            );
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_number(b"prompt-history-limit", 1);
            let mut prompt = prompt_fixture(&core);
            for byte in b"new\0ignored" {
                U::prompt::insert(&mut prompt, &[Utf8Char::from_byte(*byte)]);
            }
            let called = Rc::new(std::cell::Cell::new(false));
            let callback_called = Rc::clone(&called);
            *U::prompt_identity::continuation_mut(U::prompt::alive(&prompt)) =
                Some(probe::input(move |command, _, bytes, result| {
                    assert_eq!(bytes, Some(b"new".as_slice()));
                    assert!(result == PromptKeyResult::PROMPT_KEY_CLOSE);
                    let history = PromptHistoryView::new(
                        command
                            .ui()
                            .history(),
                    );
                    assert_eq!(history.entries(PromptKind::PROMPT_TYPE_COMMAND), [BString::from("new")]);
                    let globals = command
                        .mux()
                        .globals();
                    globals
                        .global_options()
                        .borrow_mut()
                        .set_number(b"prompt-history-limit", 2);
                    callback_called.set(true);
                    PromptResult::PROMPT_CONTINUE
                }));

            let mut redraw = 0;
            let PromptKeyAction::Callback(call, PromptCallbackAction::Done) =
                U::prompt::handle_key(&mut prompt, input, Key::from_char('\r'), &mut redraw)
            else {
                panic!("acceptance must prepare its callback");
            };
            assert!(!called.get());
            assert_eq!(
                call.input
                    .as_deref(),
                Some(b"new\0ignored".as_slice())
            );
            let mut adapter = PromptInput::new(
                core.ui_borrow()
                    .prompt(),
                |edit: &mut dyn FnMut(&mut Prompt)| edit(&mut prompt),
            );
            assert!(!dispatch::fire(core.command_borrow(), None, &mut adapter, call));
            assert!(called.get());
        }
    }

    mod reentrancy {
        use super::PromptInput;
        use std::cell::Cell as StdCell;
        use std::rc::Rc;

        use crate::command::test_support::CommandFixture;
        use crate::ui::prompt::PromptFlags;
        use crate::ui::test_support as U;

        use super::super::*;
        use super::{dispatch, probe};

        /// Given a prompt visible in its owner, when an input callback destroys it, then dispatch stops safely.
        #[test]
        fn a_key_callback_can_remove_the_visible_owner() {
            // Given
            let core = crate::command::test_support::test_core();
            let owner = Rc::new(std::cell::RefCell::new(Some(Box::new(super::prompt_fixture(&core)))));
            let capture = Rc::clone(&owner);
            let freed = Rc::new(StdCell::new(false));
            let on_free = Rc::clone(&freed);
            {
                let mut slot = owner.borrow_mut();
                let prompt = slot
                    .as_mut()
                    .unwrap();
                U::prompt::set_flags(prompt, PromptFlags::KEY);
                *U::prompt_identity::continuation_mut(U::prompt::alive(prompt)) =
                    Some(probe::input(move |command, _, _, _| {
                        assert!(
                            capture
                                .borrow()
                                .is_some(),
                            "callbacks still see their owner"
                        );
                        let removed = capture
                            .borrow_mut()
                            .take();
                        let removed = removed.unwrap();
                        let identity = U::prompt::identity(&removed);
                        removed
                            .free()
                            .release(
                                command
                                    .clients()
                                    .queue(),
                                command
                                    .clients()
                                    .pins(),
                                command
                                    .ui()
                                    .prompt()
                                    .panes(),
                            );
                        on_free.set(!identity.get());
                        PromptResult::PROMPT_CONTINUE
                    }));
            }
            let mut redraw = 0;
            // When
            let mut input = PromptInput::new(
                core.ui_borrow()
                    .prompt(),
                |edit: &mut dyn FnMut(&mut Prompt)| {
                    if let Some(prompt) = owner
                        .borrow_mut()
                        .as_deref_mut()
                    {
                        edit(prompt);
                    }
                },
            );
            let result = dispatch::key(core.command_borrow(), None, &mut input, Key::UP, &mut redraw);
            // Then
            assert!(result == PromptKeyResult::PROMPT_KEY_CLOSE);
            assert!(freed.get(), "free callback runs during input callback");
            assert!(
                owner
                    .borrow()
                    .is_none()
            );
        }

        #[test]
        fn callback_can_drop_its_prompt_without_dropping_the_active_closure() {
            let core = CommandFixture::new();
            let slot = Rc::new(std::cell::RefCell::new(None));
            let callback_slot = Rc::clone(&slot);
            let callback = probe::input(move |_, _, _, _| {
                drop(
                    callback_slot
                        .borrow_mut()
                        .take(),
                );
                PromptResult::PROMPT_CLOSE
            });
            let mut owner = Box::new(super::prompt_fixture(&core));
            *U::prompt_identity::continuation_mut(U::prompt::alive(&owner)) = Some(callback);
            let alive = Rc::clone(U::prompt::alive(&owner));
            let call = U::prompt::prepare_callback(
                &mut owner,
                Some(b"ignored".to_vec()),
                PromptKeyResult::PROMPT_KEY_HANDLED,
            );
            *slot.borrow_mut() = Some(owner);
            let mut input = PromptInput::new(
                core.ui_borrow()
                    .prompt(),
                |edit: &mut dyn FnMut(&mut Prompt)| {
                    if let Some(prompt) = slot
                        .borrow_mut()
                        .as_deref_mut()
                    {
                        edit(prompt);
                    }
                },
            );
            let dropped = dispatch::fire(core.command_borrow(), None, &mut input, call);

            assert!(dropped);
            assert!(!alive.get());
            assert!(
                slot.borrow()
                    .is_none()
            );
        }
    }

    mod prompt_callbacks {
        use super::*;
        use crate::client::test_support::client_registry;
        use crate::command::test_support::root::clients::register_test_client;
        use crate::config::options::OptionDef;
        use crate::tty::TtyFlags;
        use crate::ui::status::prompt_spec::StatusPromptSpec;
        use crate::ui::status::view::PromptAutoAccept;
        use std::cell::Cell;

        /// A registered client whose prompt uses the inherited global options.
        fn prompt_client(core: &CommandFixture) -> ClientKey {
            let mux = core.mux_borrow();
            let globals = mux.globals();
            let mut options = globals
                .global_session_options()
                .borrow_mut();
            for name in [
                b"status".as_slice(),
                b"message-style",
                b"message-command-style",
                b"prompt-cursor-style",
                b"prompt-command-cursor-style",
                b"prompt-cursor-colour",
                b"prompt-command-cursor-colour",
                b"message-format",
                b"status-keys",
                b"word-separators",
            ] {
                options.set_default(OptionDef::find(name).unwrap(), None);
            }
            drop(options);
            globals
                .global_options()
                .borrow_mut()
                .set_default(OptionDef::find(b"extended-keys").unwrap(), None);
            globals
                .global_options()
                .borrow_mut()
                .set_default(OptionDef::find(b"prompt-history-limit").unwrap(), None);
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
            let core = crate::command::test_support::test_core();
            let ui = core.ui_borrow();
            let client = prompt_client(&core);
            let calls = Rc::new(Cell::new(0));
            let observed = Rc::clone(&calls);
            let (accept, initial) = StatusView::new(ui).set_prompt(
                client,
                StatusPromptSpec {
                    target: None,
                    message: Some(b"Search: "),
                    input: Some(b"initial"),
                    flags: PromptFlags::INCREMENTAL,
                    kind: crate::ui::prompt::PromptKind::PROMPT_TYPE_SEARCH,
                },
                probe::input(move |command, owner, input, key| {
                    assert_eq!(owner, Some(client));
                    assert_eq!(input, Some(b"=".as_slice()));
                    assert!(key == PromptKeyResult::PROMPT_KEY_HANDLED);
                    command
                        .ui()
                        .with_client_and_view_mut(client, |owner, view| {
                            assert!(
                                view.prompt()
                                    .is_some()
                            );
                            assert!(!U::status_line::is_base_screen_active(view.status_line()));
                            assert!(
                                !owner
                                    .tty()
                                    .flags()
                                    .contains(TtyFlags::FREEZE)
                            );
                        })
                        .unwrap();
                    observed.set(observed.get() + 1);
                    PromptResult::PROMPT_CONTINUE
                }),
                None,
            );
            dispatch::fire(
                core.command_borrow(),
                Some(client),
                &mut StatusView::new(ui).prompt_input(client),
                initial.unwrap(),
            );
            assert_eq!(accept, PromptAutoAccept::Skip);
            assert_eq!(calls.get(), 1, "initial input must not wait for a queue turn");
            StatusView::new(ui).clear_prompt(client);
            assert_eq!(calls.get(), 1, "teardown must not deliver another input");
        }

        /// Given a retained prompt callback, when its client is removed, then it closes without calling user code.
        #[test]
        fn a_removed_client_closes_without_calling_the_input_callback() {
            // Given
            let core = crate::command::test_support::test_core();
            let ui = core.ui_borrow();
            let client = prompt_client(&core);
            let (accept, _) = StatusView::new(ui).set_prompt(
                client,
                StatusPromptSpec {
                    target: None,
                    message: Some(b"Input: "),
                    input: None,
                    flags: PromptFlags::empty(),
                    kind: crate::ui::prompt::PromptKind::PROMPT_TYPE_COMMAND,
                },
                inert_prompt_continuation(),
                None,
            );
            assert_eq!(accept, PromptAutoAccept::Skip);
            let mut prompt = ui
                .with_client_view_mut(client, U::client_view::take_prompt)
                .unwrap()
                .unwrap();
            let removed = core
                .client_borrow()
                .with_clients_mut(|clients| {
                    assert!(clients.detach_client(client));
                    assert_eq!(client_registry::unpin_client(clients, client), Ok(0));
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
            let mut input = PromptInput::new(ui.prompt(), |edit: &mut dyn FnMut(&mut Prompt)| edit(&mut prompt));
            let result = dispatch::key(core.command_borrow(), None, &mut input, Key::from_char('\r'), &mut 0);

            // Then
            assert!(result == PromptKeyResult::PROMPT_KEY_CLOSE);
        }
    }
}
