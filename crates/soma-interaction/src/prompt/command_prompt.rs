use bstr::BString;
use soma_command::args::prepared_command_state::{command_name, commands};
use soma_command::command_borrow::CommandBorrow;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::queues::CommandQueues;
use soma_command::target;
use soma_error::error::sink_bytes::built_bytes;
use soma_error::error::{Error, Result, UiError};
use soma_events::payload::window_notifications::{PanePromptNotification, pane_prompt_notification};
use soma_id::model_key::{ClientKey, PaneKey};
use soma_language::command::Command;
use soma_queue::queue_item_batch::{cmdq_get_command, cmdq_get_error};
use soma_server::{event_dispatch, pane_prompt};
use soma_text::c_string::c_string_bytes;
use soma_ui::pane::prompt::{PanePromptSpec, PanePrompts, prompt_option_scope};
use soma_ui::prompt::continuation::{CommandPromptEntry, CommandPromptState, PromptContinuation};
use soma_ui::prompt::identity::PromptIdentity;
use soma_ui::prompt::prompt::{PromptKeyResult, PromptResult};
use soma_ui::prompt::prompt_flags::PromptFlags;
use soma_ui::prompt::prompt_kind::PromptKind;
use soma_ui::prompt::prompt_wait::PromptWait;
use soma_ui::status::prompt_spec::StatusPromptSpec;
use soma_ui::status::view::{PromptAutoAccept, StatusView};
/// Splitting must preserve empty comma-separated fields and the literal prompt's missing input.
fn prompt_entries(
    prompts: &[u8],
    inputs: Option<&[u8]>,
    literal: bool,
    add_space: bool,
) -> Vec<CommandPromptEntry> {
    let prompts = c_string_bytes(prompts);
    let inputs = inputs.map(c_string_bytes);
    if literal {
        return vec![CommandPromptEntry {
            input: inputs.map(BString::from),
            prompt: BString::from(prompts),
        }];
    }
    let mut inputs = inputs
        .unwrap_or(b"")
        .split(|byte| *byte == b',');
    prompts
        .split(|byte| *byte == b',')
        .map(|prompt| {
            let mut prompt = BString::from(prompt);
            if add_space {
                prompt.push(b' ');
            }
            CommandPromptEntry {
                input: Some(BString::from(
                    inputs
                        .next()
                        .unwrap_or(b""),
                )),
                prompt,
            }
        })
        .collect()
}

/// Ports `cmd_command_prompt_callback()` from `cmd-command-prompt.c`.
/// Collects confirmed responses in prompt order, updates the next prompt, or substitutes responses
/// into prepared commands. Enqueues parse errors as queue items; incremental input keeps the prompt
/// open, while cancellation/move/final confirmation closes and releases its waiting queue token.
pub(crate) fn handle_input(
    data: &mut CommandPromptState,
    command: CommandBorrow<'_>,
    client: Option<ClientKey>,
    identity: &PromptIdentity,
    input: Option<&[u8]>,
    key: PromptKeyResult,
) -> PromptResult {
    // Step 1: cancellation and incremental close release the shared token without accepting text.
    let item = identity.waiting_item();
    let Some(input) = input else {
        return close(identity);
    };
    if key == PromptKeyResult::PROMPT_KEY_MOVE {
        return close(identity);
    }
    if key == PromptKeyResult::PROMPT_KEY_CLOSE {
        if data
            .flags()
            .contains(PromptFlags::INCREMENTAL)
        {
            return close(identity);
        }
        data.argv_mut()
            .push(BString::from(input));
        *data.current_mut() += 1;
        if data.current()
            != data
                .prompts()
                .len()
        {
            // Step 2: advance confirmed multi-prompt input before expanding any commands.
            update_current_prompt(data, command, client);
            return PromptResult::PROMPT_CONTINUE;
        }
    }

    // Step 3: enqueue expanded commands or their error, then close only non-incremental prompts.
    let admission = command
        .clients()
        .admission();
    let mut words = data
        .argv()
        .clone();
    if key != PromptKeyResult::PROMPT_KEY_CLOSE {
        words.push(BString::from(input));
    }
    match commands(command, data.state_mut(), &words) {
        Err(error) => {
            admission.append(client, cmdq_get_error(error));
        }
        Ok(list) if item.is_none() => {
            admission.append(client, cmdq_get_command(list, None));
        }
        Ok(list) => {
            let item = item.expect("waiting command prompt has an item");
            let state = CommandQueues::new(command)
                .item(item)
                .state();
            let commands = cmdq_get_command(list, Some(state));
            admission.insert_after(item, commands);
        }
    }
    if data
        .flags()
        .contains(PromptFlags::INCREMENTAL)
    {
        return PromptResult::PROMPT_CONTINUE;
    }
    close(identity)
}

/// Updates the next entry of `cmd_command_prompt_callback()` without replacing callback or token ownership.
/// # Panics
/// `current` must select an existing prompt; a status prompt must retain its client identity.
fn update_current_prompt(data: &CommandPromptState, command: CommandBorrow<'_>, client: Option<ClientKey>) {
    let ui = command.ui();
    let prompt = &data.prompts()[data.current()];
    let message = c_string_bytes(&prompt.prompt);
    let input = prompt
        .input
        .as_ref()
        .map(|input| c_string_bytes(input));
    if let Some(pane) = data.pane() {
        PanePrompts::new(ui, ui.prompt()).update(pane, message, input.unwrap_or(b""));
    } else {
        StatusView::new(ui).update_prompt(client.expect("command prompt client key"), Some(message), input);
    }
}

/// Configures `cmd_command_prompt_exec()`'s entries, kind and flag precedence after command preparation.
/// Failure leaves teardown-token ownership with the caller, which must release it before dropping this state.
/// # Errors
/// Reports and returns an unknown prompt type after entries are built but before flags are installed.
pub fn configure(
    data: &mut CommandPromptState,
    command: &Command,
    ctx: &CmdCtx<'_, '_>,
    pane_prompt: bool,
) -> Result<()> {
    let arguments = command.args();
    let (prompts, add_space) = if let Some(prompt) = arguments.get(b'p') {
        (BString::from(prompt), true)
    } else if arguments.count() != 0 {
        let formatted = built_bytes(|message| {
            message.bytes(b"(");
            message.bytes(command_name(data.state()));
            message.bytes(b")");
        });
        (formatted, true)
    } else {
        (BString::from(b":"), false)
    };
    data.set_prompts(prompt_entries(
        &prompts,
        arguments
            .get(b'I')
            .map(AsRef::as_ref),
        arguments.flag_count(b'l') != 0,
        add_space,
    ));
    if let Some(name) = arguments.get(b'T') {
        data.set_prompt_type(PromptKind::from_name(c_string_bytes(name)));
        if data.prompt_type() == PromptKind::PROMPT_TYPE_INVALID {
            let error = Error::from(UiError::PromptTypeUnknown {
                name: BString::from(name),
            });
            ctx.report(&error);
            return Err(error);
        }
    }
    data.set_flags(if arguments.flag_count(b'1') != 0 {
        PromptFlags::SINGLE
    } else if arguments.flag_count(b'N') != 0 {
        PromptFlags::NUMERIC
    } else if arguments.flag_count(b'i') != 0 {
        PromptFlags::INCREMENTAL
    } else if arguments.flag_count(b'k') != 0 {
        PromptFlags::KEY
    } else if arguments.flag_count(b'e') != 0 {
        PromptFlags::BACKSPACE_EXIT
    } else {
        PromptFlags::empty()
    });
    if arguments.flag_count(b'C') != 0 {
        data.flags_mut()
            .insert(PromptFlags::NO_FREEZE);
    }
    if pane_prompt {
        data.flags_mut()
            .insert(PromptFlags::IS_PANE);
    }
    Ok(())
}

/// Signals closure once before telling the prompt owner to close.
fn close(identity: &PromptIdentity) -> PromptResult {
    identity.close_wait();
    PromptResult::PROMPT_CLOSE
}

/// Installs the prepared command prompt only after configuration succeeds, preserving its waiting token.
pub fn install_command_prompt(
    command: CommandBorrow<'_>,
    target: &target::find_state::FindState,
    data: CommandPromptState,
    client: Option<ClientKey>,
    waiting: Option<PromptWait>,
) {
    let pane = data.pane();
    let prompt = &data.prompts()[0];
    let message = built_bytes(|output| output.bytes(&prompt.prompt));
    let input = prompt
        .input
        .as_ref()
        .map(|input| built_bytes(|output| output.bytes(input)));
    let flags = data.flags();
    let kind = data.prompt_type();
    let continuation = PromptContinuation::CommandPrompt(data);
    if let Some(pane) = pane {
        let spec = PanePromptSpec {
            target: Some(target.snapshot()),
            message: &message,
            input: input
                .as_ref()
                .map_or(b"".as_slice(), |input| input.as_slice()),
            flags,
            kind,
        };
        set_pane_prompt(command, pane, client, spec, continuation, waiting);
    } else {
        let spec = StatusPromptSpec {
            target: Some(&target.snapshot()),
            message: Some(&message),
            input: input
                .as_ref()
                .map(|input| input.as_slice()),
            flags,
            kind,
        };
        set_status_prompt(command, client.expect("target prompt client key"), spec, continuation, waiting);
    }
}

/// Port of `window_pane_set_prompt()`: samples scope, clears the old owner, installs and publishes opened.
/// Cleanup may remove the opening client; the sampled scope and supplied kind survive that reentry.
pub(crate) fn set_pane_prompt(
    command: CommandBorrow<'_>,
    pane: PaneKey,
    client: Option<ClientKey>,
    spec: PanePromptSpec<'_>,
    continuation: PromptContinuation,
    waiting: Option<PromptWait>,
) {
    // Step 1: sample the opening scope before old-prompt cleanup can remove the client.
    let ui = command.ui();
    let prompts = PanePrompts::new(ui, ui.prompt());
    let scope = prompt_option_scope(command.formats(), client);
    pane_prompt::clear_prompt(command.server(), pane);
    // Step 2: install copied inputs and finish the initial incremental callback before publishing opened.
    let kind = spec.kind;
    let fire = prompts.install(pane, client, scope, spec, continuation, waiting);
    if let Some(fire) = fire {
        super::dispatch::fire(command, client, &mut prompts.input(pane), fire);
    }
    // Step 3: publish the supplied kind, even if incremental input replaced the installed prompt.
    let notification = pane_prompt_notification(
        command.mux(),
        PanePromptNotification::Opened,
        pane,
        kind.name()
            .as_bytes(),
    );
    event_dispatch::fire(command.server(), notification);
}

/// Installs a status prompt, then queues its automatic acceptance when the prompt asks for one.
/// C `status_prompt_set()` appends that item last, after the owner and incremental input are in place.
pub fn set_status_prompt(
    command: CommandBorrow<'_>,
    client: ClientKey,
    spec: StatusPromptSpec<'_>,
    continuation: PromptContinuation,
    waiting: Option<PromptWait>,
) {
    let status = StatusView::new(command.ui());
    let (accept, fire) = status.set_prompt(client, spec, continuation, waiting);
    if let Some(fire) = fire {
        super::dispatch::fire(command, Some(client), &mut status.prompt_input(client), fire);
    }
    if accept == PromptAutoAccept::Queue {
        CommandQueues::new(command).queue_prompt_accept(client);
    }
}

/// Checks `cmd_command_prompt_exec()`'s admission guard without preparing or retaining prompt state.
/// Missing panes are unavailable; status prompts require a live resolved client.
/// # Panics
/// A non-pane destination must supply a registered target client.
pub fn prompt_destination_occupied(
    command: CommandBorrow<'_>,
    pane_prompt: bool,
    pane: Option<PaneKey>,
    client: Option<ClientKey>,
) -> bool {
    let ui = command.ui();
    if pane_prompt {
        let pane = command
            .mux()
            .with_registry(|models| {
                pane.filter(|&pane| {
                    models
                        .pane(pane)
                        .is_some()
                })
            });
        pane.is_none_or(|pane| {
            ui.with_pane_ui(pane, |ui| ui.has_prompt())
                .unwrap_or(false)
        })
    } else {
        ui.with_client_view(client.expect("target prompt client key"), |view| {
            view.prompt()
                .is_some()
        })
        .expect("prompt client is live")
    }
}

#[cfg(test)]
mod tests {
    use soma_id::model_key::{ClientKey, PaneKey};
    use soma_id::queue_item::QueueItemId;
    use soma_key::key::Key;
    use soma_queue::prepared_command::PreparedCommand;
    use soma_queue::queue_item::QueueItemKind;
    use soma_queue::queue_owner::QueueOwner;
    use soma_queue::queue_store::QueueStore;
    use soma_ui::prompt::continuation::{CommandPromptState, PromptContinuation};
    use soma_ui::prompt::prompt::Prompt;
    use soma_ui::prompt::prompt_flags::PromptFlags;
    use soma_ui::prompt::prompt_input::PromptFire;
    use soma_ui::prompt::prompt_kind::PromptKind;
    use soma_ui::prompt::prompt_wait::PromptWait;

    use crate::prompt::command_prompt::prompt_entries;
    use crate::test_fixtures;

    /// A real command block makes each delivered input visible in the queue without executing it.
    fn recording_prompt(
        core: &test_fixtures::CommandFixture,
        flags: PromptFlags,
        pane: Option<PaneKey>,
    ) -> PromptContinuation {
        let mut prepared = PreparedCommand::default();
        prepared.set_commands(Some(test_fixtures::catalogue_list(core.client_borrow(), &[b"wait-for", b"%1"])));
        PromptContinuation::CommandPrompt(CommandPromptState::new(
            Box::new(prepared),
            flags,
            PromptKind::PROMPT_TYPE_COMMAND,
            pane,
            prompt_entries(b"one", None, false, false),
            0,
            Vec::new(),
        ))
    }

    /// Reads the commands produced synchronously by prompt delivery, before any queue turn.
    fn queued_inputs(queue: &QueueStore, client: Option<ClientKey>) -> Vec<Vec<u8>> {
        let owner = client.map_or(QueueOwner::Global, QueueOwner::Client);
        let items = queue.with_queue(owner, |order| {
            order
                .items()
                .clone()
        });
        items
            .iter()
            .map(|&id| {
                queue.with_item(id, |item| {
                    let QueueItemKind::Command {
                        list,
                        index,
                    } = item.kind()
                    else {
                        panic!("expected the prompt's recorded command");
                    };
                    let command = &list.commands()[*index];
                    let word = command
                        .args()
                        .string(0)
                        .unwrap();
                    word.to_vec()
                })
            })
            .collect()
    }

    fn begin(core: &test_fixtures::CommandFixture, prompt: &mut Prompt) -> PromptFire {
        use soma_ui::prompt::prompt_input::{PromptInput, PromptKeyAction};
        let action = PromptInput::new(
            core.ui_borrow()
                .prompt(),
            |edit: &mut dyn FnMut(&mut Prompt)| edit(prompt),
        )
        .handle_key(Key::from_char('\u{1b}'), &mut 0);
        let PromptKeyAction::Callback(call, _) = action else {
            panic!("cancellation delivers the prompt continuation");
        };
        call
    }

    /// A real queue task owns the receiver; prompt delivery only owns its close signal.
    fn waiting_item(
        core: &test_fixtures::CommandFixture,
        client: Option<ClientKey>,
    ) -> (QueueItemId, PromptWait) {
        let command = core.command_borrow();
        let mut waiting = None;
        let item = command
            .command_state()
            .tasks()
            .append(command, client, b"prompt-wait", |_, item| {
                let (source, closed) = PromptWait::new(item);
                waiting = Some(source);
                Box::pin(async move {
                    let _ = closed.await;
                    Ok(())
                })
            });
        (item, waiting.expect("append builds the task before returning"))
    }

    mod teardown {
        use std::rc::Rc;

        use bstr::BStr;
        use soma_cell::geometry::Size;
        use soma_config::options::option_owner::OptionOwner;
        use soma_events::event_registry::SinkKind;
        use soma_events::events::Events;
        use soma_events::payload::notification::Notification;
        use soma_id::model_key::PaneKey;
        use soma_mux::window::flags::PaneFlags;
        use soma_server::event_dispatch::SinkExecutor;
        use soma_server::server_borrow::ServerBorrow;
        use soma_server::{event_dispatch, pane_prompt};
        use soma_ui::pane::prompt::PanePromptSpec;
        use soma_ui::prompt::prompt_flags::PromptFlags;
        use soma_ui::prompt::prompt_kind::PromptKind;

        use super::{queued_inputs, recording_prompt};
        use crate::prompt::command_prompt::set_pane_prompt;
        use crate::test_fixtures::{self, CommandFixture, mock, root};

        /// Uses the public pane creation path for both model and presentation state.
        fn prompt_pane(core: &CommandFixture) -> PaneKey {
            root::pane(
                core,
                Size {
                    width: 20,
                    height: 4,
                },
            )
        }

        /// C window.c:1965–1970 publishes pane metadata, then runs incremental input before the opened notice.
        #[test]
        fn incremental_input_precedes_the_opened_notice_and_set_return() {
            fn opened(server: ServerBorrow<'_>, notification: &Notification) {
                assert_eq!(
                    queued_inputs(
                        server
                            .clients()
                            .queue(),
                        None,
                    ),
                    [b"=".to_vec()]
                );
                let pane = notification
                    .data()
                    .pane_key(b"pane")
                    .unwrap();
                assert_eq!(
                    server
                        .ui()
                        .with_pane_ui(pane, |ui| ui.has_prompt()),
                    Some(true)
                );
                let globals = server
                    .mux()
                    .globals();
                globals
                    .global_session_options()
                    .borrow_mut()
                    .set_string(b"@trace", b"input,opened", false);
            }
            static SINKS: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                opened,
                event_dispatch::hook_monitor,
                event_dispatch::wait_for,
            );
            let core = CommandFixture::with_tables(&mock::EXECUTOR, &SINKS);
            test_fixtures::initialize_options(core.mux_borrow());
            let pane = prompt_pane(&core);
            let sink = Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .add_sink(b"pane-prompt-opened", SinkKind::HookEvent);
            set_pane_prompt(
                core.command_borrow(),
                pane,
                None,
                PanePromptSpec {
                    input: b"initial",
                    flags: PromptFlags::INCREMENTAL,
                    ..Default::default()
                },
                recording_prompt(&core, PromptFlags::INCREMENTAL, Some(pane)),
                None,
            );
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_session_options()
                .borrow_mut()
                .set_string(b"@trace", b",returned", true);
            assert_eq!(
                core.options(OptionOwner::GlobalSession)
                    .string(b"@trace"),
                b"input,opened,returned"
            );
            Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .remove_sink(sink);
            pane_prompt::clear_prompt(core.server_borrow(), pane);
            // Incremental input queued a command; a queue must be empty before it is freed.
            test_fixtures::drain_global_queue(Rc::new(core));
        }

        /// Replacement closes the old kind before incremental input and the new kind's opened notice.
        #[test]
        fn replacement_closes_the_old_kind_before_incremental_input_and_opened() {
            fn observe(server: ServerBorrow<'_>, notification: &Notification) {
                let label = if notification.name() == b"pane-prompt-closed" {
                    assert!(
                        queued_inputs(
                            server
                                .clients()
                                .queue(),
                            None,
                        )
                        .is_empty()
                    );
                    assert_eq!(
                        notification
                            .data()
                            .get(b"prompt_type"),
                        Some(BStr::new(b"command"))
                    );
                    b"closed-command".as_slice()
                } else {
                    assert_eq!(
                        queued_inputs(
                            server
                                .clients()
                                .queue(),
                            None,
                        ),
                        [b"=".to_vec()]
                    );
                    assert_eq!(
                        notification
                            .data()
                            .get(b"prompt_type"),
                        Some(BStr::new(b"search"))
                    );
                    b",incremental,opened-search"
                };
                let globals = server
                    .mux()
                    .globals();
                globals
                    .global_session_options()
                    .borrow_mut()
                    .set_string(b"@trace", label, true);
            }
            static SINKS: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                observe,
                event_dispatch::hook_monitor,
                event_dispatch::wait_for,
            );
            let core = CommandFixture::with_tables(&mock::EXECUTOR, &SINKS);
            let events = core.events_borrow();
            test_fixtures::initialize_options(core.mux_borrow());
            let pane = prompt_pane(&core);
            set_pane_prompt(
                core.command_borrow(),
                pane,
                None,
                PanePromptSpec {
                    kind: PromptKind::PROMPT_TYPE_COMMAND,
                    ..Default::default()
                },
                recording_prompt(&core, PromptFlags::empty(), Some(pane)),
                None,
            );
            let closed = Events::new(events.dispatch()).add_sink(b"pane-prompt-closed", SinkKind::HookEvent);
            let opened = Events::new(events.dispatch()).add_sink(b"pane-prompt-opened", SinkKind::HookEvent);
            set_pane_prompt(
                core.command_borrow(),
                pane,
                None,
                PanePromptSpec {
                    kind: PromptKind::PROMPT_TYPE_SEARCH,
                    flags: PromptFlags::INCREMENTAL,
                    ..Default::default()
                },
                recording_prompt(&core, PromptFlags::INCREMENTAL, Some(pane)),
                None,
            );
            assert_eq!(
                core.options(OptionOwner::GlobalSession)
                    .string(b"@trace"),
                b"closed-command,incremental,opened-search"
            );
            Events::new(events.dispatch()).remove_sink(closed);
            Events::new(events.dispatch()).remove_sink(opened);
            pane_prompt::clear_prompt(core.server_borrow(), pane);
            // Incremental input queued a command; a queue must be empty before it is freed.
            test_fixtures::drain_global_queue(Rc::new(core));
        }

        /// C window.c window_pane_clear_prompt() marks redraw before the closed notice and skips destroyed panes.
        #[test]
        fn the_closed_notice_follows_redraw_and_skips_destroyed_panes() {
            use soma_emulator::pane_screens::ScreenFlags;

            fn closed(server: ServerBorrow<'_>, notification: &Notification) {
                let pane = notification
                    .data()
                    .pane_key(b"pane")
                    .unwrap();
                assert!(
                    server
                        .mux()
                        .screens()
                        .pane_redraw_pending(pane),
                    "redraw precedes the notice"
                );
                let globals = server
                    .mux()
                    .globals();
                globals
                    .global_session_options()
                    .borrow_mut()
                    .set_string(b"@closed", b"closed", true);
            }
            static SINKS: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                closed,
                event_dispatch::hook_monitor,
                event_dispatch::wait_for,
            );
            let core = CommandFixture::with_tables(&mock::EXECUTOR, &SINKS);
            let mux = core.mux_borrow();
            test_fixtures::initialize_options(core.mux_borrow());
            let pane = prompt_pane(&core);
            let sink = Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .add_sink(b"pane-prompt-closed", SinkKind::HookEvent);
            let open = || {
                set_pane_prompt(
                    core.command_borrow(),
                    pane,
                    None,
                    PanePromptSpec::default(),
                    recording_prompt(&core, PromptFlags::empty(), Some(pane)),
                    None,
                );
                mux.screens()
                    .remove_flags(pane, ScreenFlags::REDRAW);
            };

            open();
            pane_prompt::clear_prompt(core.server_borrow(), pane);
            assert_eq!(
                core.options(OptionOwner::GlobalSession)
                    .string(b"@closed"),
                b"closed"
            );

            open();
            mux.with_registry_mut(|registry| {
                registry
                    .pane_mut(pane)
                    .unwrap()
                    .insert_flags(PaneFlags::DESTROYED);
            });
            pane_prompt::clear_prompt(core.server_borrow(), pane);
            assert_eq!(
                core.options(OptionOwner::GlobalSession)
                    .string(b"@closed"),
                b"closed",
                "a destroyed pane must not publish the closed notice"
            );
            assert!(
                mux.screens()
                    .pane_redraw_pending(pane),
                "a destroyed pane still requests redraw"
            );
            Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .remove_sink(sink);
        }

        #[test]
        fn closing_input_does_not_clear_a_reentrant_replacement_or_its_client() {
            use soma_command::command_borrow::CommandBorrow;
            use soma_command::queue::executor::Executor;
            use soma_id::model_key::ClientKey;
            use soma_key::key::Key;
            use soma_server::pane_prompt::clear_prompt;
            use soma_ui::pane::prompt::PanePrompts;
            use soma_ui::prompt::continuation::{CommandPromptState, PromptClient, PromptContinuation};
            use soma_ui::prompt::prompt::{PromptKeyResult, PromptResult};
            use soma_ui::prompt::prompt_input::{PromptFire, PromptKeyAction};

            use crate::prompt::command_prompt::prompt_entries;
            use crate::prompt::dispatch;
            use crate::test_fixtures::mock;
            use crate::test_fixtures::root::clients::register_test_client;

            fn replace(
                command: CommandBorrow<'_>,
                client: Option<ClientKey>,
                fire: &mut PromptFire,
            ) -> PromptResult {
                if fire
                    .input
                    .as_deref()
                    != Some(b"x")
                {
                    return dispatch::deliver(command, client, fire);
                }
                let PromptContinuation::CommandPrompt(state) = &fire.continuation else {
                    panic!("expected the original command prompt");
                };
                let pane = state
                    .pane()
                    .unwrap();
                let PromptClient::Pane {
                    data,
                    ..
                } = fire
                    .identity
                    .client()
                else {
                    panic!("expected pane client routing");
                };
                assert_eq!(data.client(), client);
                assert!(client.is_some());
                set_pane_prompt(
                    command,
                    pane,
                    client,
                    PanePromptSpec::default(),
                    PromptContinuation::CommandPrompt(CommandPromptState::new(
                        Box::default(),
                        PromptFlags::empty(),
                        PromptKind::PROMPT_TYPE_COMMAND,
                        Some(pane),
                        prompt_entries(b"replacement", None, false, false),
                        0,
                        Vec::new(),
                    )),
                    None,
                );
                PromptResult::PROMPT_CLOSE
            }
            static EXECUTOR: Executor = Executor::new(mock::command, mock::continuation, replace);
            let core = CommandFixture::with_executor(&EXECUTOR);
            test_fixtures::initialize_options(core.mux_borrow());
            let pane = prompt_pane(&core);
            let client = register_test_client(&core, b"prompt");
            set_pane_prompt(
                core.command_borrow(),
                pane,
                None,
                PanePromptSpec {
                    flags: PromptFlags::SINGLE,
                    ..Default::default()
                },
                recording_prompt(&core, PromptFlags::SINGLE, Some(pane)),
                None,
            );
            let result =
                dispatch::pane_key(core.command_borrow(), pane, Some(client), Key::from_char('x'), None);
            assert!(result.result == PromptKeyResult::PROMPT_KEY_CLOSE);
            assert!(!result.close, "a reentrant replacement is not eligible for clearing");
            core.ui_borrow()
                .with_pane_ui(pane, |ui| {
                    assert!(ui.has_prompt());
                });
            // Reading through the input value observes the replacement's route without rebinding its client.
            let ui = core.ui_borrow();
            let prompts = PanePrompts::new(ui, ui.prompt());
            let mut input = prompts.input(pane);
            let pending = input.handle_key(Key::from_char('\u{1b}'), &mut 0);
            let PromptKeyAction::Callback(call, _) = &pending else {
                panic!("replacement cancellation must deliver its own continuation");
            };
            let PromptClient::Pane {
                data,
                ..
            } = call
                .identity
                .client()
            else {
                panic!("replacement must retain pane client routing");
            };
            assert_eq!(data.client(), Some(client));
            dispatch::action(core.command_borrow(), Some(client), &mut input, pending, &mut 0);
            clear_prompt(core.server_borrow(), pane);
        }
    }

    mod prompt_callbacks {
        use soma_command::queue::queues::CommandQueues;
        use soma_id::model_key::ClientKey;
        use soma_ui::prompt::prompt_flags::PromptFlags;
        use soma_ui::prompt::prompt_kind::PromptKind;
        use soma_ui::status::prompt_spec::StatusPromptSpec;
        use soma_ui::status::view::{PromptAutoAccept, StatusView};

        use super::{queued_inputs, recording_prompt};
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

        /// C status.c:600–612 queues automatic acceptance only after the owner is published and incremental
        /// input has run; `set_prompt` reports it and its caller queues it on return.
        #[test]
        fn automatic_acceptance_is_queued_by_the_caller_after_owner_and_incremental_input() {
            use soma_command::queue::queues::cmdq_next;
            use soma_test_harness::local_runtime::run_local as run_role;

            use crate::test_fixtures::IoFixture;

            run_role(|| async {
                let owner = test_fixtures::test_core();
                let core = owner.shared_state();
                let mut driver = IoFixture::start(owner).unwrap();
                let client = prompt_client(&core);
                let (accept, initial) = StatusView::new(core.ui_borrow()).set_prompt(
                    client,
                    StatusPromptSpec {
                        target: None,
                        message: Some(b"Accept: "),
                        input: None,
                        flags: PromptFlags::SINGLE | PromptFlags::ACCEPT | PromptFlags::INCREMENTAL,
                        kind: PromptKind::PROMPT_TYPE_COMMAND,
                    },
                    recording_prompt(&core, PromptFlags::INCREMENTAL, None),
                    None,
                );
                assert_eq!(accept, PromptAutoAccept::Queue);
                assert!(
                    queued_inputs(
                        core.client_borrow()
                            .queue(),
                        Some(client),
                    )
                    .is_empty(),
                    "UI must not enqueue acceptance"
                );
                assert_eq!(
                    core.ui_borrow()
                        .with_client_view(client, |view| view
                            .prompt()
                            .is_some()),
                    Some(true)
                );
                dispatch::fire(
                    core.command_borrow(),
                    Some(client),
                    &mut StatusView::new(core.ui_borrow()).prompt_input(client),
                    initial.unwrap(),
                );
                assert_eq!(
                    queued_inputs(
                        core.client_borrow()
                            .queue(),
                        Some(client),
                    ),
                    [b"=".to_vec()]
                );
                assert_eq!(
                    cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()),
                    1,
                    "only the initial recording command is queued before caller acceptance"
                );

                CommandQueues::new(core.command_borrow()).queue_prompt_accept(client);
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 2);
                assert_eq!(
                    core.ui_borrow()
                        .with_client_view(client, |view| view
                            .prompt()
                            .is_none()),
                    Some(true)
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    mod binding {
        use std::rc::{Rc, Weak};

        use soma_id::model_key::ClientKey;
        use soma_language::cmd_list::CmdList;
        use soma_ui::prompt::continuation::PromptContinuation;
        use soma_ui::prompt::options::PromptOptions;
        use soma_ui::prompt::prompt::{Prompt, PromptResult};
        use soma_ui::prompt::prompt_flags::PromptFlags;
        use soma_ui::prompt::prompt_input::PromptInput;
        use soma_ui::prompt::prompt_wait::PromptWait;

        use super::{begin, recording_prompt, waiting_item};
        use crate::prompt::dispatch;
        use crate::test_fixtures::root::clients::register_test_client;
        use crate::test_fixtures::{
            self, CommandFixture, drain_global_queue, recorded_runs, recording_command, test_core,
        };

        /// The weak block and retained client witness ownership without exposing UI internals.
        fn prompt(
            core: &CommandFixture,
            waiting: Option<PromptWait>,
            client: Option<ClientKey>,
        ) -> (Box<Prompt>, Weak<CmdList>) {
            let mut continuation = recording_prompt(core, PromptFlags::empty(), None);
            let PromptContinuation::CommandPrompt(state) = &mut continuation else {
                unreachable!()
            };
            let prepared = state.state();
            let capture = Rc::downgrade(
                prepared
                    .commands()
                    .as_ref()
                    .unwrap(),
            );
            state
                .state_mut()
                .set_retained_client(client.map(|client| {
                    core.client_borrow()
                        .pins()
                        .retain(client)
                }));
            let prompt = Prompt::new(
                core.ui_borrow()
                    .prompt(),
                PromptOptions {
                    continuation: Some(continuation),
                    waiting,
                    ..Default::default()
                },
            );
            (prompt, capture)
        }

        /// Bare drop of both callbacks, as at whole-repository shutdown, only disposes the shared slot.
        #[test]
        fn dropping_the_callbacks_keeps_the_capture_until_both_are_gone() {
            let core = test_core();
            let (mut free, _) = prompt(&core, None, None);
            let input = begin(&core, &mut free);
            let capture = Rc::downgrade(&input.identity);
            drop(input);
            assert!(
                capture
                    .upgrade()
                    .is_some()
            );
            drop(free);
            assert!(
                capture
                    .upgrade()
                    .is_none()
            );
        }

        #[test]
        fn input_policy_and_free_share_the_original_take_once_token() {
            let core = test_core();
            let client = register_test_client(&core, b"prompt-pin");
            let queued = core
                .client_borrow()
                .admission()
                .append(None, test_fixtures::empty_command(core.client_borrow()));
            let (waiting, mut closed) = PromptWait::new(queued);
            let (mut free, capture) = prompt(&core, Some(waiting), Some(client));
            let mut call = begin(&core, &mut free);
            let item = Rc::clone(&call.identity);
            let result = dispatch::deliver(core.command_borrow(), None, &mut call);
            PromptInput::new(
                core.ui_borrow()
                    .prompt(),
                |edit: &mut dyn FnMut(&mut Prompt)| edit(&mut free),
            )
            .finish_input(call, result);
            assert!(result == PromptResult::PROMPT_CLOSE);
            assert_eq!(item.waiting_item(), None);
            use std::future::Future;
            use std::pin::Pin;
            use std::task::{Context, Poll, Waker};

            assert_eq!(
                Pin::new(&mut closed).poll(&mut Context::from_waker(Waker::noop())),
                Poll::Ready(Some(()))
            );
            assert!(
                capture
                    .upgrade()
                    .is_some()
            );
            assert_eq!(
                core.client_borrow()
                    .with_clients(|clients| clients.client_pins(client)),
                Some(2)
            );
            free.free()
                .release(
                    core.client_borrow()
                        .pins(),
                    core.ui_borrow()
                        .prompt()
                        .panes(),
                );
            assert!(
                capture
                    .upgrade()
                    .is_none(),
                "free releases the captured command block"
            );
            assert_eq!(
                core.client_borrow()
                    .with_clients(|clients| clients.client_pins(client)),
                Some(1)
            );
            drain_global_queue(core);
        }

        /// A free while input runs continues the item at once but leaves the release to that input.
        #[test]
        fn a_free_during_input_defers_the_release_to_the_input() {
            let core = test_core();
            let client = register_test_client(&core, b"prompt-pin");
            let queued = core
                .client_borrow()
                .admission()
                .append(None, test_fixtures::empty_command(core.client_borrow()));
            let (waiting, mut closed) = PromptWait::new(queued);
            let (mut owner, capture) = prompt(&core, Some(waiting), Some(client));
            let running = begin(&core, &mut owner);
            let item = Rc::clone(&running.identity);

            owner
                .free()
                .release(
                    core.client_borrow()
                        .pins(),
                    core.ui_borrow()
                        .prompt()
                        .panes(),
                );
            assert_eq!(item.waiting_item(), None, "free continues the item");
            use std::future::Future;
            use std::pin::Pin;
            use std::task::{Context, Poll, Waker};

            assert_eq!(
                Pin::new(&mut closed).poll(&mut Context::from_waker(Waker::noop())),
                Poll::Ready(Some(()))
            );
            assert!(
                capture
                    .upgrade()
                    .is_some(),
                "the running input still owns the state"
            );
            assert_eq!(
                core.client_borrow()
                    .with_clients(|clients| clients.client_pins(client)),
                Some(2)
            );
            let (_, mut released) = PromptInput::new(
                core.ui_borrow()
                    .prompt(),
                |_: &mut dyn FnMut(&mut Prompt)| {},
            )
            .finish_input(running, PromptResult::PROMPT_CONTINUE);
            released
                .take()
                .unwrap()
                .release(
                    core.client_borrow()
                        .pins(),
                );

            assert!(
                capture
                    .upgrade()
                    .is_none(),
                "the input released the state"
            );
            assert_eq!(
                core.client_borrow()
                    .with_clients(|clients| clients.client_pins(client)),
                Some(1)
            );
            assert!(released.is_none());
            drain_global_queue(core);
        }

        /// C cmd-command-prompt.c:262–278 lets input or free continue the waiting item, never both.
        #[test]
        fn input_and_teardown_cannot_continue_an_already_retired_item() {
            use soma_command::queue::queues::{CommandQueues, cmdq_next};
            use soma_queue::queue_state;
            use soma_test_harness::local_runtime::run_local as run_role;

            use crate::test_fixtures::IoFixture;

            run_role(|| async {
                let owner = test_core();
                let core = owner.shared_state();
                let command = core.command_borrow();
                let clients = core.client_borrow();
                let ui = core.ui_borrow();
                let mut driver = IoFixture::start(owner).unwrap();
                for free_first in [false, true] {
                    let queues = CommandQueues::new(command);
                    let (item, waiting) = waiting_item(&core, None);
                    let resumed = Rc::new(queue_state::QueueState::default());
                    clients
                        .admission()
                        .append(None, recording_command(core.client_borrow(), Rc::clone(&resumed), b"resumed"));
                    assert_eq!(cmdq_next(command, None, &mut driver.io_context()), 1);
                    assert!(
                        queues
                            .item(item)
                            .is_current()
                    );
                    let (owner, capture) = prompt(&core, Some(waiting), None);
                    let mut free = Some(owner);
                    if free_first {
                        free.take()
                            .unwrap()
                            .free()
                            .release(
                                core.client_borrow()
                                    .pins(),
                                ui.prompt()
                                    .panes(),
                            );
                    } else {
                        let owner = free
                            .as_mut()
                            .unwrap();
                        let call = begin(&core, owner);
                        let token = Rc::clone(&call.identity);
                        let mut input =
                            PromptInput::new(ui.prompt(), |edit: &mut dyn FnMut(&mut Prompt)| edit(owner));
                        assert!(dispatch::fire(command, None, &mut input, call));
                        assert_eq!(token.waiting_item(), None);
                    }
                    assert_eq!(cmdq_next(command, None, &mut driver.io_context()), 2);
                    // The continued item finished in that turn, so it has left the queue.
                    assert!(
                        !queues
                            .item(item)
                            .is_current()
                    );
                    // The original item no longer exists: a second continuation would fail, not merely be idempotent.
                    // A freed prompt never fires input again, so only the input-first order can retry input.
                    if let Some(mut free) = free {
                        let call = begin(&core, &mut free);
                        let mut input =
                            PromptInput::new(ui.prompt(), |edit: &mut dyn FnMut(&mut Prompt)| edit(&mut free));
                        assert!(dispatch::fire(command, None, &mut input, call));
                        free.free()
                            .release(
                                core.client_borrow()
                                    .pins(),
                                ui.prompt()
                                    .panes(),
                            );
                    }
                    assert_eq!(cmdq_next(command, None, &mut driver.io_context()), 0);
                    assert_eq!(recorded_runs(&resumed, b"resumed"), 1);
                    assert!(
                        capture
                            .upgrade()
                            .is_none()
                    );
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// C cmd-command-prompt.c:262–278 frees the prompt from its own input: free continues the item once
        /// and the prepared state is released once, by the time input dispatch returns.
        #[test]
        fn freeing_from_the_input_callback_continues_and_releases_once() {
            use soma_command::command_borrow::CommandBorrow;
            use soma_command::queue::executor::Executor;
            use soma_command::queue::queues::cmdq_next;
            use soma_key::key::Key;
            use soma_queue::queue_state;
            use soma_test_harness::local_runtime::run_local as run_role;
            use soma_ui::prompt::prompt_input::{PromptFire, PromptKeyAction};
            use soma_ui::prompt::prompt_kind::PromptKind;
            use soma_ui::status::prompt_spec::StatusPromptSpec;
            use soma_ui::status::view::StatusView;

            use crate::prompt::command_prompt::{prompt_entries, set_status_prompt};
            use crate::prompt::dispatch;
            use crate::test_fixtures;
            use crate::test_fixtures::root::clients::{register_test_client_with_session, session};
            use crate::test_fixtures::{IoFixture, mock};

            fn clear(
                command: CommandBorrow<'_>,
                client: Option<ClientKey>,
                fire: &mut PromptFire,
            ) -> PromptResult {
                let result = dispatch::deliver(command, client, fire);
                assert!(result == PromptResult::PROMPT_CONTINUE, "the first answer keeps the prompt open");
                StatusView::new(command.ui()).clear_prompt(client.unwrap());
                assert!(
                    !fire
                        .identity
                        .get()
                );
                assert_eq!(
                    fire.identity
                        .waiting_item(),
                    None,
                    "free continued the outstanding item"
                );
                assert_eq!(
                    command
                        .clients()
                        .with_clients(|clients| clients.client_pins(client.unwrap())),
                    Some(4),
                    "the registry and both queued items retain the client alongside in-flight input"
                );
                result
            }
            static EXECUTOR: Executor = Executor::new(mock::command, mock::continuation, clear);

            run_role(|| async {
                let owner = Rc::new(CommandFixture::with_executor(&EXECUTOR));
                let core = owner.shared_state();
                let command = core.command_borrow();
                let ui = core.ui_borrow();
                let session = session(&core, b"inflight");
                test_fixtures::link_window(core.server_borrow(), session, 0, b"inflight");
                let client = register_test_client_with_session(&core, b"inflight", session);
                let mut driver = IoFixture::start(owner).unwrap();
                let (_item, waiting) = waiting_item(&core, Some(client));
                let resumed = Rc::new(queue_state::QueueState::default());
                core.client_borrow()
                    .admission()
                    .append(
                        Some(client),
                        recording_command(core.client_borrow(), Rc::clone(&resumed), b"resumed"),
                    );
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 1);
                let mut prepared = recording_prompt(&core, PromptFlags::empty(), None);
                let PromptContinuation::CommandPrompt(state) = &mut prepared else {
                    unreachable!();
                };
                state.set_prompts(prompt_entries(b"one,two", None, false, false));
                state
                    .state_mut()
                    .set_retained_client(Some(
                        core.client_borrow()
                            .pins()
                            .retain(client),
                    ));
                let commands = state
                    .state()
                    .commands();
                let capture = Rc::downgrade(
                    commands
                        .as_ref()
                        .unwrap(),
                );
                let spec = StatusPromptSpec {
                    target: None,
                    message: Some(b"one"),
                    input: None,
                    flags: PromptFlags::empty(),
                    kind: PromptKind::PROMPT_TYPE_COMMAND,
                };
                set_status_prompt(command, client, spec, prepared, Some(waiting));
                let status = StatusView::new(ui);
                let mut input = status.prompt_input(client);
                let mut redraw = 0;
                let pending = input.handle_key(Key::from_char('\r'), &mut redraw);
                let PromptKeyAction::Callback(call, _) = &pending else {
                    panic!("acceptance must deliver the real continuation");
                };
                let token = Rc::clone(&call.identity);
                assert_eq!(Rc::strong_count(&token), 3);

                dispatch::action(command, Some(client), &mut input, pending, &mut redraw);

                assert_eq!(token.waiting_item(), None, "free continued the outstanding item");
                assert_eq!(Rc::strong_count(&token), 1, "the prepared state was released");
                assert!(
                    capture
                        .upgrade()
                        .is_none(),
                    "the command block was released"
                );
                assert_eq!(
                    core.client_borrow()
                        .with_clients(|clients| clients.client_pins(client)),
                    Some(3),
                    "only the prompt's pin is released before the queued items run"
                );
                assert!(
                    ui.with_client_view(client, |view| {
                        view.prompt()
                            .is_none()
                    })
                    .unwrap()
                );
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 2);
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 0);
                assert_eq!(recorded_runs(&resumed, b"resumed"), 1, "the item is continued exactly once");
                assert_eq!(
                    core.client_borrow()
                        .with_clients(|clients| clients.client_pins(client)),
                    Some(1)
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    mod command_prompt_state {
        use soma_ui::prompt::options::PromptOptions;
        use soma_ui::prompt::prompt::Prompt;
        use soma_ui::prompt::prompt_input::PromptFire;

        use super::super::{
            CommandPromptState, PromptContinuation, PromptFlags, PromptKeyResult, PromptKind, PromptResult,
            handle_input, prompt_entries,
        };

        mod completion {
            use soma_ui::prompt::prompt_wait::PromptWait;

            use super::*;
            use crate::test_fixtures;
            use crate::test_fixtures::drain_global_queue;

            /// A waiting prompt with one pending command and no pane or client.
            fn waiting_prompt(
                core: &test_fixtures::CommandFixture,
                flags: PromptFlags,
            ) -> (Box<Prompt>, PromptFire) {
                let item = core
                    .client_borrow()
                    .admission()
                    .append(None, test_fixtures::empty_command(core.client_borrow()));
                let state = CommandPromptState::new(
                    Box::default(),
                    flags,
                    PromptKind::PROMPT_TYPE_COMMAND,
                    None,
                    prompt_entries(b"one,two", None, false, false),
                    0,
                    Vec::new(),
                );
                let mut owner = Prompt::new(
                    core.ui_borrow()
                        .prompt(),
                    PromptOptions {
                        continuation: Some(PromptContinuation::CommandPrompt(state)),
                        waiting: Some(PromptWait::new(item).0),
                        ..Default::default()
                    },
                );
                let call = super::super::begin(core, &mut owner);
                (owner, call)
            }

            /// Given a waiting prompt, when cancelled, then it clears its item without accepting any input.
            #[test]
            fn cancellation_clears_the_waiting_item_once() {
                use crate::test_fixtures;
                // Given
                let core = test_fixtures::test_core();
                let (owner, mut call) = waiting_prompt(&core, PromptFlags::empty());
                let PromptContinuation::CommandPrompt(prompt) = &mut call.continuation else {
                    unreachable!();
                };
                // When / Then
                assert!(
                    handle_input(
                        prompt,
                        core.command_borrow(),
                        None,
                        &call.identity,
                        None,
                        PromptKeyResult::PROMPT_KEY_CLOSE
                    ) == PromptResult::PROMPT_CLOSE,
                    "cancelled prompt stayed open"
                );
                assert!(
                    call.identity
                        .waiting_item()
                        .is_none(),
                    "cancelled prompt retained its queue item"
                );
                assert!(
                    prompt
                        .argv()
                        .is_empty(),
                    "cancelled input became a command argument"
                );
                call.continuation
                    .release(
                        core.client_borrow()
                            .pins(),
                    );
                owner
                    .free()
                    .release(
                        core.client_borrow()
                            .pins(),
                        core.ui_borrow()
                            .prompt()
                            .panes(),
                    );
                drain_global_queue(core);
            }

            /// Given an incremental prompt, when close arrives with text, then the close does not accept the text.
            #[test]
            fn incremental_close_does_not_advance_or_accept_text() {
                use crate::test_fixtures;
                // Given
                let core = test_fixtures::test_core();
                let (owner, mut call) = waiting_prompt(&core, PromptFlags::INCREMENTAL);
                let PromptContinuation::CommandPrompt(prompt) = &mut call.continuation else {
                    unreachable!();
                };
                // When / Then
                assert!(
                    handle_input(
                        prompt,
                        core.command_borrow(),
                        None,
                        &call.identity,
                        Some(b"ignored"),
                        PromptKeyResult::PROMPT_KEY_CLOSE
                    ) == PromptResult::PROMPT_CLOSE,
                    "incremental close stayed open"
                );
                assert_eq!(prompt.current(), 0, "incremental close advanced the prompt");
                assert!(
                    prompt
                        .argv()
                        .is_empty(),
                    "incremental close accepted text"
                );
                assert!(
                    call.identity
                        .waiting_item()
                        .is_none(),
                    "incremental close retained its queue item"
                );
                call.continuation
                    .release(
                        core.client_borrow()
                            .pins(),
                    );
                owner
                    .free()
                    .release(
                        core.client_borrow()
                            .pins(),
                        core.ui_borrow()
                            .prompt()
                            .panes(),
                    );
                drain_global_queue(core);
            }
        }

        mod entries {
            use super::*;

            /// Given empty comma-separated fields, when prompts are split, then none vanish and missing inputs are empty.
            #[test]
            fn empty_fields_and_exhausted_inputs_are_preserved() {
                // Given / When
                let entries = prompt_entries(b"first,,last,", Some(b"one,,three"), false, true);
                let prompts: Vec<_> = entries
                    .iter()
                    .map(|entry| {
                        entry
                            .prompt
                            .as_slice()
                    })
                    .collect();
                let inputs: Vec<_> = entries
                    .iter()
                    .map(|entry| {
                        entry
                            .input
                            .as_ref()
                            .map(|input| input.as_slice())
                    })
                    .collect();
                // Then
                assert_eq!(prompts, [b"first ".as_slice(), b" ", b"last ", b" "], "{prompts:?}");
                assert_eq!(
                    inputs,
                    [Some(b"one".as_slice()), Some(b""), Some(b"three"), Some(b"")],
                    "{inputs:?}"
                );
            }

            /// Given literal prompt bytes and no input, when prepared, then commas and the missing input stay literal.
            #[test]
            fn literal_prompts_do_not_split_or_add_a_space() {
                // Given / When
                let entries = prompt_entries(b"a,\xff", None, true, true);
                // Then
                assert_eq!(entries.len(), 1, "literal prompt became {} entries", entries.len());
                assert_eq!(
                    entries[0]
                        .prompt
                        .as_slice(),
                    b"a,\xff"
                );
                assert_eq!(entries[0].input, None);
            }

            /// Given raw bytes containing a NUL, when split, then only the legacy C-string prefix is visible.
            #[test]
            fn raw_bytes_keep_the_legacy_nul_cut() {
                // Given / When
                let entries = prompt_entries(b"\xff,\0hidden", Some(b"\xfe\0,hidden"), false, false);
                // Then
                assert_eq!(entries.len(), 2, "NUL suffix created extra prompts");
                assert_eq!(
                    entries[0]
                        .prompt
                        .as_slice(),
                    b"\xff"
                );
                assert_eq!(
                    entries[0]
                        .input
                        .as_ref()
                        .map(|input| input.as_slice()),
                    Some(b"\xfe".as_slice())
                );
                assert!(
                    entries[1]
                        .prompt
                        .is_empty(),
                    "{:?}",
                    entries[1].prompt
                );
                assert_eq!(
                    entries[1]
                        .input
                        .as_ref()
                        .map(|input| input.as_slice()),
                    Some(b"".as_slice())
                );
            }
        }
    }
}
