use crate::command::CommandBorrow;
use crate::command::args::{args_make_commands_prepare, command_name, commands};

use crate::command::queue::CmdCtx;
use crate::command::queue::queues::CommandQueues;
use crate::command::table::{CmdExec, CmdResult};
use crate::events::{PanePromptNotification, pane_prompt_notification};
use crate::kernel::error::{Error, Result, UiError};
use crate::kernel::model_key::{ClientKey, PaneKey};
use crate::kernel::queue_item::QueueFlow;
use crate::kernel::queue_item::QueueItemId;
use crate::language::Command;
use crate::queue::{cmdq_get_command, cmdq_get_error};
use crate::ui::pane::prompt::{PanePromptSpec, PanePrompts, prompt_option_scope};
use crate::ui::prompt::continuation::{CommandPromptEntry, CommandPromptState};
use crate::ui::prompt::{
    PromptContinuation, PromptFlags, PromptIdentity, PromptKeyResult, PromptKind, PromptResult,
};
use crate::ui::status::prompt_spec::StatusPromptSpec;
use crate::ui::status::view::{PromptAutoAccept, StatusView};
use bstr::BString;

use crate::platform::bytes::built_bytes;
use crate::text::c_string_bytes;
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
        return close(command, identity);
    };
    if key == PromptKeyResult::PROMPT_KEY_MOVE {
        return close(command, identity);
    }
    if key == PromptKeyResult::PROMPT_KEY_CLOSE {
        if data
            .flags()
            .contains(PromptFlags::INCREMENTAL)
        {
            return close(command, identity);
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
    close(command, identity)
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
fn configure(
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

/// Takes and continues the optional waiting item, then tells the prompt owner to close.
fn close(command: CommandBorrow<'_>, identity: &PromptIdentity) -> PromptResult {
    if let Some(item) = identity.take_waiting_item() {
        command
            .clients()
            .queue()
            .continue_item(item);
    }
    PromptResult::PROMPT_CLOSE
}

pub(crate) const CMD_COMMAND_PROMPT_EXEC: CmdExec = cmd_command_prompt_exec;

/// Executes `command-prompt`, port of `cmd_command_prompt_exec()` in `cmd-command-prompt.c`.
/// Opens `-t` status or `-P` pane prompts using `-p`/`-I`, literal `-l`, `-T` kind, input-mode flags,
/// `-C` no-freeze, and `-F` prepared-command expansion. Existing prompts do nothing; invalid kinds fail.
/// Foreground prompts wait with teardown continuation; `-b` or incremental `-i` returns immediately.
fn cmd_command_prompt_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    // Step 1: leave an occupied or unavailable destination alone before creating continuation ownership.
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let client = ctx.target_client_key();
    let target = ctx.target();
    let pane = if arguments.flag_count(b'P') != 0 {
        target.pane_key()
    } else {
        None
    };
    let pane_prompt = arguments.flag_count(b'P') != 0;
    if prompt_destination_occupied(command_pack, pane_prompt, pane, client) {
        return Ok(QueueFlow::Normal);
    }

    // Step 2: prepare commands and configure prompts; a failure continues the item and releases them here.
    let wait = arguments.flag_count(b'b') == 0 && arguments.flag_count(b'i') == 0;
    let mut data = CommandPromptState::new(
        args_make_commands_prepare(
            command_pack,
            command,
            ctx.item_id(),
            0,
            Some(b"%1"),
            wait,
            arguments.flag_count(b'F') != 0,
        ),
        PromptFlags::empty(),
        PromptKind::PROMPT_TYPE_COMMAND,
        pane,
        Vec::new(),
        0,
        Vec::new(),
    );
    let waiting_item = wait.then_some(ctx.item_id());
    if let Err(error) = configure(&mut data, command, ctx, pane_prompt) {
        if let Some(item) = waiting_item {
            command_pack
                .clients()
                .queue()
                .continue_item(item);
        }
        PromptContinuation::CommandPrompt(data).release(
            command_pack
                .clients()
                .pins(),
        );
        return Err(error);
    }

    // Step 3: transfer policy and teardown together only after all fallible preparation has succeeded.
    install_command_prompt(command_pack, target, data, client, waiting_item);
    Ok(if wait { QueueFlow::Wait } else { QueueFlow::Normal })
}

/// Installs the prepared command prompt only after configuration succeeds, preserving its waiting token.
fn install_command_prompt(
    command: CommandBorrow<'_>,
    target: &crate::command::target::FindState,
    data: CommandPromptState,
    client: Option<ClientKey>,
    waiting_item: Option<QueueItemId>,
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
        set_pane_prompt(command, pane, client, spec, continuation, waiting_item);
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
        set_status_prompt(command, client.expect("target prompt client key"), spec, continuation, waiting_item);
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
    waiting_item: Option<QueueItemId>,
) {
    // Step 1: sample the opening scope before old-prompt cleanup can remove the client.
    let ui = command.ui();
    let prompts = PanePrompts::new(ui, ui.prompt());
    let scope = prompt_option_scope(command.formats(), client);
    crate::server::pane_prompt::clear_prompt(command.server(), pane);
    // Step 2: install copied inputs and finish the initial incremental callback before publishing opened.
    let kind = spec.kind;
    let fire = prompts.install(pane, client, scope, spec, continuation, waiting_item);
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
    crate::server::event_dispatch::fire(command.server(), notification);
}

/// Installs a status prompt, then queues its automatic acceptance when the prompt asks for one.
/// C `status_prompt_set()` appends that item last, after the owner and incremental input are in place.
pub(crate) fn set_status_prompt(
    command: CommandBorrow<'_>,
    client: ClientKey,
    spec: StatusPromptSpec<'_>,
    continuation: PromptContinuation,
    waiting_item: Option<QueueItemId>,
) {
    let status = StatusView::new(command.ui());
    let (accept, fire) = status.set_prompt(client, spec, continuation, waiting_item);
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
fn prompt_destination_occupied(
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
pub(crate) mod tests {
    use crate::command::table::CmdExec;
    use crate::command::test_support::{recorded_runs, synthetic_command};
    use crate::language::{ArgumentParseSpec, CommandSpec};
    use crate::ui::test_support as U;
    use std::rc::Rc;

    static TAIL: CommandSpec = CommandSpec {
        name: "test-prompt-tail",
        args: ArgumentParseSpec {
            template: "",
            lower: 2,
            upper: 2,
            cb: None,
        },
        ..crate::command::test_support::WAIT_ENTRY
    };
    pub(crate) static HANDLERS: &[(&CommandSpec, CmdExec)] = &[(&TAIL, |command, context| {
        let command_pack = context.command_borrow();
        let name = command
            .args()
            .string(0)
            .unwrap();
        let background = command
            .args()
            .string(1)
            .unwrap()
            == b"background";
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
        Ok(super::QueueFlow::Normal)
    })];

    fn begin(
        core: &crate::command::test_support::CommandFixture,
        prompt: &mut crate::ui::prompt::Prompt,
    ) -> crate::ui::prompt::PromptFire {
        use crate::ui::prompt::{PromptInput, PromptKeyAction};
        let action = PromptInput::new(
            core.ui_borrow()
                .prompt(),
            |edit: &mut dyn FnMut(&mut crate::ui::prompt::Prompt)| edit(prompt),
        )
        .handle_key(crate::kernel::key::Key::from_char('\u{1b}'), &mut 0);
        let PromptKeyAction::Callback(call, _) = action else {
            panic!("cancellation delivers the prompt continuation");
        };
        call
    }

    mod teardown {
        use super::*;
        use crate::client::test_support::client_registry;
        use crate::command::prompt::command::set_pane_prompt;
        use crate::command::prompt::dispatch;
        use crate::command::test_support::CommandFixture;
        use crate::command::test_support::prompt_probe;
        use crate::command::test_support::root::inert_prompt_continuation;
        use crate::events::Events;
        use crate::kernel::geometry::Size;
        use crate::kernel::key::Key;
        use crate::kernel::model_key::PaneKey;
        use crate::mux::test_support::model_registry;
        use crate::mux::window::PaneFlags;
        use crate::server::pane_prompt::clear_prompt;
        use crate::server::test_support::probe;
        use crate::ui::pane::prompt::PanePromptSpec;
        use crate::ui::prompt::continuation::probe::PromptProbe;
        use crate::ui::prompt::{PromptContinuation, PromptFlags, PromptKeyResult, PromptKind};
        use std::cell::{Cell as ValueCell, RefCell};

        struct InputCapture(Rc<RefCell<Vec<&'static str>>>);

        impl Drop for InputCapture {
            fn drop(&mut self) {
                self.0
                    .borrow_mut()
                    .push("input-drop");
            }
        }

        /// Notification payloads must not become the fixture window's only lifetime pin.
        fn prompt_pane(core: &CommandFixture) -> PaneKey {
            let pane = crate::command::test_support::root::pane(
                core,
                Size {
                    width: 20,
                    height: 4,
                },
            );
            core.mux_borrow()
                .with_registry_mut(|registry| {
                    let owner = registry
                        .pane(pane)
                        .unwrap();
                    let window = owner
                        .window_key()
                        .unwrap();
                    model_registry::pin_window(registry, window).unwrap();
                });
            pane
        }

        /// C window.c:1965–1970 publishes pane metadata, then runs incremental input before the opened notice.
        #[test]
        fn incremental_input_precedes_the_opened_notice_and_set_return() {
            let core = crate::command::test_support::test_core();
            crate::command::test_support::initialize_options(core.mux_borrow());
            let pane = prompt_pane(&core);
            let trace = Rc::new(RefCell::new(Vec::new()));
            let input_trace = Rc::clone(&trace);
            let notice_trace = Rc::clone(&trace);
            let sink = Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .add_sink(
                b"pane-prompt-opened",
                probe::sink(move |_| {
                    assert_eq!(*notice_trace.borrow(), ["input"]);
                    notice_trace
                        .borrow_mut()
                        .push("opened");
                }),
            );
            set_pane_prompt(
                core.command_borrow(),
                pane,
                None,
                PanePromptSpec {
                    input: b"initial",
                    flags: PromptFlags::INCREMENTAL,
                    ..Default::default()
                },
                prompt_probe::input(move |command, client, input, key| {
                    assert_eq!(client, None);
                    assert_eq!(input, Some(b"=".as_slice()));
                    assert!(key == PromptKeyResult::PROMPT_KEY_HANDLED);
                    command
                        .ui()
                        .with_pane_ui_mut(pane, |ui| {
                            assert!(ui.has_prompt());
                            assert!(U::pane_ui::prompt_data(ui).is_some());
                        });
                    input_trace
                        .borrow_mut()
                        .push("input");
                    crate::ui::prompt::PromptResult::PROMPT_CONTINUE
                }),
                None,
            );
            trace
                .borrow_mut()
                .push("returned");
            assert_eq!(*trace.borrow(), ["input", "opened", "returned"]);
            Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .remove_sink(sink);
            clear_prompt(core.server_borrow(), pane);
        }

        /// Replacement closes the old kind before incremental input and the new kind's opened notice.
        #[test]
        fn replacement_closes_the_old_kind_before_incremental_input_and_opened() {
            let core = crate::command::test_support::test_core();
            let events = core.events_borrow();
            crate::command::test_support::initialize_options(core.mux_borrow());
            let pane = prompt_pane(&core);
            set_pane_prompt(
                core.command_borrow(),
                pane,
                None,
                PanePromptSpec {
                    kind: PromptKind::PROMPT_TYPE_COMMAND,
                    ..Default::default()
                },
                inert_prompt_continuation(),
                None,
            );
            let trace = Rc::new(RefCell::new(Vec::new()));
            let closed_trace = Rc::clone(&trace);
            let closed = Events::new(events.dispatch()).add_sink(
                b"pane-prompt-closed",
                probe::sink(move |context| {
                    assert_eq!(
                        context
                            .data()
                            .get(b"prompt_type"),
                        Some(bstr::BStr::new(b"command"))
                    );
                    closed_trace
                        .borrow_mut()
                        .push("closed-command");
                }),
            );
            let opened_trace = Rc::clone(&trace);
            let opened = Events::new(events.dispatch()).add_sink(
                b"pane-prompt-opened",
                probe::sink(move |context| {
                    assert_eq!(
                        context
                            .data()
                            .get(b"prompt_type"),
                        Some(bstr::BStr::new(b"search"))
                    );
                    opened_trace
                        .borrow_mut()
                        .push("opened-search");
                }),
            );
            let input_trace = Rc::clone(&trace);
            set_pane_prompt(
                core.command_borrow(),
                pane,
                None,
                PanePromptSpec {
                    kind: PromptKind::PROMPT_TYPE_SEARCH,
                    flags: PromptFlags::INCREMENTAL,
                    ..Default::default()
                },
                prompt_probe::input(move |_, _, _, _| {
                    input_trace
                        .borrow_mut()
                        .push("incremental");
                    crate::ui::prompt::PromptResult::PROMPT_CONTINUE
                }),
                None,
            );
            assert_eq!(*trace.borrow(), ["closed-command", "incremental", "opened-search"]);
            Events::new(events.dispatch()).remove_sink(closed);
            Events::new(events.dispatch()).remove_sink(opened);
            clear_prompt(core.server_borrow(), pane);
        }

        /// C samples the opening session before free can remove the client; its vi options still apply.
        #[test]
        fn opening_scope_is_sampled_before_cleanup_removes_the_client() {
            use crate::command::test_support::root::clients::{register_test_client_with_session, session};

            let core = crate::command::test_support::test_core();
            crate::command::test_support::initialize_options(core.mux_borrow());
            let pane = prompt_pane(&core);
            let session = session(&core, b"opening-scope");
            core.mux_borrow()
                .with_registry_mut(|models| {
                    let session = models
                        .session_mut(session)
                        .unwrap();
                    session
                        .options_mut()
                        .set_number(b"status-keys", 1);
                });
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_session_options()
                .borrow_mut()
                .set_number(b"status-keys", 0);
            let client = register_test_client_with_session(&core, b"opening-scope", session);
            let weak_core = std::rc::Rc::downgrade(&core.shared_state());
            set_pane_prompt(
                core.command_borrow(),
                pane,
                None,
                PanePromptSpec::default(),
                PromptContinuation::Probe(PromptProbe::new(
                    prompt_probe::observer(|_, _, _, _| crate::ui::prompt::PromptResult::PROMPT_CONTINUE),
                    Some(Box::new(move || {
                        let core = weak_core
                            .upgrade()
                            .unwrap();
                        let removed = core
                            .client_borrow()
                            .with_clients_mut(|clients| {
                                assert!(clients.detach_client(client));
                                assert_eq!(client_registry::unpin_client(clients, client), Ok(0));
                                clients
                                    .remove_client(client)
                                    .unwrap()
                            });
                        drop(removed);
                    })),
                )),
                None,
            );
            set_pane_prompt(
                core.command_borrow(),
                pane,
                Some(client),
                PanePromptSpec::default(),
                prompt_probe::input(|_, _, _, _| panic!("vi Escape must switch mode without invoking input")),
                None,
            );
            assert!(
                core.client_borrow()
                    .with_clients(|clients| {
                        clients
                            .client(client)
                            .is_none()
                    })
            );
            let result = dispatch::pane_key(core.command_borrow(), pane, None, Key::from_char('\u{1b}'), None);
            assert!(result.result == PromptKeyResult::PROMPT_KEY_HANDLED);
            assert!(!result.close);
            assert_eq!(
                core.ui_borrow()
                    .with_pane_ui(pane, |ui| ui.has_prompt()),
                Some(true)
            );
            clear_prompt(core.server_borrow(), pane);
        }

        /// C window.c window_pane_clear_prompt() marks redraw before the closed notice and skips destroyed panes.
        #[test]
        fn the_closed_notice_follows_redraw_and_skips_destroyed_panes() {
            use crate::emulator::pane_screens::ScreenFlags;

            let core = crate::command::test_support::test_core();
            let mux = core.mux_borrow();
            crate::command::test_support::initialize_options(core.mux_borrow());
            let pane = prompt_pane(&core);
            let closed = Rc::new(ValueCell::new(0));
            let notices = Rc::clone(&closed);
            let sink = Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .add_sink(
                b"pane-prompt-closed",
                probe::sink(move |context| {
                    let mux = context
                        .server()
                        .mux();
                    let screens = mux.screens();
                    assert!(screens.pane_redraw_pending(pane), "redraw is requested before the notice");
                    notices.set(notices.get() + 1);
                }),
            );
            let open = || {
                set_pane_prompt(
                    core.command_borrow(),
                    pane,
                    None,
                    PanePromptSpec::default(),
                    inert_prompt_continuation(),
                    None,
                );
                mux.screens()
                    .remove_flags(pane, ScreenFlags::REDRAW);
            };

            open();
            clear_prompt(core.server_borrow(), pane);
            assert_eq!(closed.get(), 1);

            open();
            mux.with_registry_mut(|registry| {
                registry
                    .pane_mut(pane)
                    .unwrap()
                    .insert_flags(PaneFlags::DESTROYED);
            });
            clear_prompt(core.server_borrow(), pane);
            assert_eq!(closed.get(), 1, "a destroyed pane must not publish the closed notice");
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
        fn on_free_can_reenter_set_before_the_input_capture_is_dropped() {
            let core = crate::command::test_support::test_core();
            crate::command::test_support::initialize_options(core.mux_borrow());
            let pane = prompt_pane(&core);
            let trace = Rc::new(RefCell::new(Vec::new()));
            let capture = InputCapture(Rc::clone(&trace));
            let free_trace = Rc::clone(&trace);
            let weak_core = std::rc::Rc::downgrade(&core.shared_state());
            set_pane_prompt(
                core.command_borrow(),
                pane,
                None,
                PanePromptSpec::default(),
                PromptContinuation::Probe(PromptProbe::new(
                    prompt_probe::observer(move |_, _, _, _| {
                        let _ = &capture;
                        crate::ui::prompt::PromptResult::PROMPT_CONTINUE
                    }),
                    Some(Box::new(move || {
                        let root = weak_core
                            .upgrade()
                            .unwrap();
                        let core = root.as_ref();
                        core.ui_borrow()
                            .with_pane_ui(pane, |ui| {
                                assert!(!ui.has_prompt());
                                assert!(U::pane_ui::prompt_data(ui).is_none());
                            });
                        free_trace
                            .borrow_mut()
                            .push("free");
                        set_pane_prompt(
                            core.command_borrow(),
                            pane,
                            None,
                            PanePromptSpec {
                                message: b"replacement",
                                ..Default::default()
                            },
                            inert_prompt_continuation(),
                            None,
                        );
                        free_trace
                            .borrow_mut()
                            .push("reentered");
                    })),
                )),
                None,
            );
            clear_prompt(core.server_borrow(), pane);
            assert_eq!(*trace.borrow(), ["free", "reentered", "input-drop"]);
            core.ui_borrow()
                .with_pane_ui(pane, |ui| {
                    assert!(ui.has_prompt());
                    assert!(U::pane_ui::prompt_data(ui).is_some());
                });
            clear_prompt(core.server_borrow(), pane);
        }

        #[test]
        fn closing_input_does_not_clear_a_reentrant_replacement_or_its_client() {
            use crate::command::test_support::root::clients::register_test_client;
            use crate::ui::prompt::PromptResult;

            let core = crate::command::test_support::test_core();
            crate::command::test_support::initialize_options(core.mux_borrow());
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
                prompt_probe::input(move |command, input_client, input, _| {
                    assert_eq!(input_client, Some(client));
                    assert_eq!(input, Some(b"x".as_slice()));
                    set_pane_prompt(
                        command,
                        pane,
                        Some(client),
                        PanePromptSpec::default(),
                        inert_prompt_continuation(),
                        None,
                    );
                    PromptResult::PROMPT_CLOSE
                }),
                None,
            );
            let result =
                dispatch::pane_key(core.command_borrow(), pane, Some(client), Key::from_char('x'), None);
            assert!(result.result == PromptKeyResult::PROMPT_KEY_CLOSE);
            assert!(!result.close, "a reentrant replacement is not eligible for clearing");
            core.ui_borrow()
                .with_pane_ui(pane, |ui| {
                    assert!(ui.has_prompt());
                    assert_eq!(
                        U::pane_ui::prompt_data(ui)
                            .unwrap()
                            .client(),
                        Some(client)
                    );
                });
            clear_prompt(core.server_borrow(), pane);
        }
    }

    mod prompt_callbacks {
        use super::*;
        use crate::command::prompt::dispatch;
        use crate::command::queue::queues::CommandQueues;
        use crate::command::test_support::CommandFixture;
        use crate::command::test_support::prompt_probe as probe;
        use crate::command::test_support::root::clients::register_test_client;
        use crate::config::options::OptionDef;
        use crate::kernel::model_key::ClientKey;
        use crate::ui::prompt::{PromptFlags, PromptResult};
        use crate::ui::status::prompt_spec::StatusPromptSpec;
        use crate::ui::status::view::{PromptAutoAccept, StatusView};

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

        /// C status.c:600–612 queues automatic acceptance only after the owner is published and incremental
        /// input has run; `set_prompt` reports it and its caller queues it on return.
        #[test]
        fn automatic_acceptance_is_queued_by_the_caller_after_owner_and_incremental_input() {
            use crate::command::queue::cmdq_next;
            use crate::command::test_support::{IoFixture, run_role};

            run_role(|| async {
                let owner = crate::command::test_support::test_core();
                let core = owner.shared_state();
                let mut driver = IoFixture::start(owner).unwrap();
                let client = prompt_client(&core);
                let trace = Rc::new(std::cell::RefCell::new(Vec::new()));
                let observed = Rc::clone(&trace);
                let (accept, initial) = StatusView::new(core.ui_borrow()).set_prompt(
                    client,
                    StatusPromptSpec {
                        target: None,
                        message: Some(b"Accept: "),
                        input: None,
                        flags: PromptFlags::SINGLE | PromptFlags::ACCEPT | PromptFlags::INCREMENTAL,
                        kind: crate::ui::prompt::PromptKind::PROMPT_TYPE_COMMAND,
                    },
                    probe::input(move |command, _, _, _| {
                        let installed = command
                            .ui()
                            .with_client_view(client, |view| {
                                view.prompt()
                                    .is_some()
                            })
                            .unwrap();
                        assert!(installed, "prompt input ran before its owner was published");
                        let mut trace = observed.borrow_mut();
                        let step = if trace.is_empty() { "incremental" } else { "accepted" };
                        trace.push(step);
                        if trace.len() == 1 {
                            PromptResult::PROMPT_CONTINUE
                        } else {
                            PromptResult::PROMPT_CLOSE
                        }
                    }),
                    None,
                );
                dispatch::fire(
                    core.command_borrow(),
                    Some(client),
                    &mut StatusView::new(core.ui_borrow()).prompt_input(client),
                    initial.unwrap(),
                );
                trace
                    .borrow_mut()
                    .push("returned");
                assert_eq!(accept, PromptAutoAccept::Queue);
                assert_eq!(
                    cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()),
                    0,
                    "ui must not queue acceptance"
                );

                CommandQueues::new(core.command_borrow()).queue_prompt_accept(client);
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);

                // An incremental prompt also reports the accepted edit, so only the order prefix is fixed.
                assert_eq!(trace.borrow()[..3], ["incremental", "returned", "accepted"]);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    mod binding {
        use super::super::*;
        use super::{Rc, U, begin};
        use crate::command::prompt::dispatch;
        use crate::command::test_support::CommandFixture;
        use crate::command::test_support::test_core;
        use crate::command::test_support::{drain_global_queue, recorded_runs, recording_command};

        use crate::ui::prompt::{Prompt, PromptInput, options::PromptOptions};

        fn state() -> CommandPromptState {
            CommandPromptState::new(
                Box::default(),
                PromptFlags::empty(),
                PromptKind::PROMPT_TYPE_COMMAND,
                None,
                prompt_entries(b"one", None, false, false),
                0,
                Vec::new(),
            )
        }

        fn prompt(core: &CommandFixture, item: Option<QueueItemId>) -> Box<Prompt> {
            Prompt::new(
                core.ui_borrow()
                    .prompt(),
                PromptOptions {
                    continuation: Some(PromptContinuation::CommandPrompt(state())),
                    waiting_item: item,
                    ..Default::default()
                },
            )
        }

        /// Bare drop of both callbacks, as at whole-repository shutdown, only disposes the shared slot.
        #[test]
        fn dropping_the_callbacks_keeps_the_capture_until_both_are_gone() {
            let core = test_core();
            let mut free = prompt(&core, None);
            let capture = Rc::downgrade(&U::prompt::identity(&free));
            let input = begin(&core, &mut free);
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
            let queued = core
                .client_borrow()
                .admission()
                .append(None, crate::command::test_support::empty_command(core.client_borrow()));
            let mut free = prompt(&core, Some(queued));
            let item = U::prompt::identity(&free);
            let mut call = begin(&core, &mut free);
            let result = dispatch::deliver(core.command_borrow(), None, &mut call);
            let input = Rc::clone(&call.identity);
            PromptInput::new(
                core.ui_borrow()
                    .prompt(),
                |edit: &mut dyn FnMut(&mut Prompt)| edit(&mut free),
            )
            .finish_input(call, result);
            assert!(result == PromptResult::PROMPT_CLOSE);
            assert_eq!(item.waiting_item(), None);
            assert_eq!(Rc::strong_count(&item), 3);
            free.free()
                .release(
                    core.client_borrow()
                        .queue(),
                    core.client_borrow()
                        .pins(),
                    core.ui_borrow()
                        .prompt()
                        .panes(),
                );
            assert_eq!(Rc::strong_count(&item), 2, "free releases the state");
            drop(input);
            assert_eq!(Rc::strong_count(&item), 1);
            drain_global_queue(core);
        }

        /// A free while input runs continues the item at once but leaves the release to that input.
        #[test]
        fn a_free_during_input_defers_the_release_to_the_input() {
            let core = test_core();
            let queued = core
                .client_borrow()
                .admission()
                .append(None, crate::command::test_support::empty_command(core.client_borrow()));
            let mut owner = prompt(&core, Some(queued));
            let item = U::prompt::identity(&owner);
            let slot = Rc::clone(&item);
            let running = begin(&core, &mut owner);

            owner
                .free()
                .release(
                    core.client_borrow()
                        .queue(),
                    core.client_borrow()
                        .pins(),
                    core.ui_borrow()
                        .prompt()
                        .panes(),
                );
            assert_eq!(item.waiting_item(), None, "free continues the item");
            assert_eq!(Rc::strong_count(&item), 3, "the running input still owns the state");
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

            assert_eq!(Rc::strong_count(&item), 2, "the input released the state");
            assert!(released.is_none());
            drop(slot);
            drain_global_queue(core);
        }

        /// C cmd-command-prompt.c:262–278 lets input or free continue the waiting item, never both.
        #[test]
        fn input_and_teardown_cannot_continue_an_already_retired_item() {
            use crate::command::queue::cmdq_next;
            use crate::command::test_support::{IoFixture, run_role};

            run_role(|| async {
                let owner = test_core();
                let core = owner.shared_state();
                let command = core.command_borrow();
                let clients = core.client_borrow();
                let ui = core.ui_borrow();
                let mut driver = IoFixture::start(owner).unwrap();
                for free_first in [false, true] {
                    let queues = CommandQueues::new(command);
                    let item = clients
                        .admission()
                        .append(None, crate::command::test_support::waiting_command(core.client_borrow()));
                    let resumed = Rc::new(crate::queue::QueueState::default());
                    clients
                        .admission()
                        .append(None, recording_command(core.client_borrow(), Rc::clone(&resumed), b"resumed"));
                    assert_eq!(cmdq_next(command, None, &mut driver.io_context()), 0);
                    assert!(
                        queues
                            .find_waiting(item)
                            .is_some()
                    );
                    let mut free = Some(prompt(&core, Some(item)));
                    let token = U::prompt::identity(
                        free.as_ref()
                            .unwrap(),
                    );
                    if free_first {
                        free.take()
                            .unwrap()
                            .free()
                            .release(
                                clients.queue(),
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
                        let mut input =
                            PromptInput::new(ui.prompt(), |edit: &mut dyn FnMut(&mut Prompt)| edit(owner));
                        assert!(dispatch::fire(command, None, &mut input, call));
                    }
                    assert_eq!(token.waiting_item(), None);
                    assert_eq!(cmdq_next(command, None, &mut driver.io_context()), 1);
                    // The original item no longer exists: a second continuation would fail, not merely be idempotent.
                    // A freed prompt never fires input again, so only the input-first order can retry input.
                    if let Some(mut free) = free {
                        let call = begin(&core, &mut free);
                        let mut input =
                            PromptInput::new(ui.prompt(), |edit: &mut dyn FnMut(&mut Prompt)| edit(&mut free));
                        assert!(dispatch::fire(command, None, &mut input, call));
                        free.free()
                            .release(
                                clients.queue(),
                                core.client_borrow()
                                    .pins(),
                                ui.prompt()
                                    .panes(),
                            );
                    }
                    assert_eq!(cmdq_next(command, None, &mut driver.io_context()), 0);
                    assert_eq!(recorded_runs(&resumed, b"resumed"), 1);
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
            use crate::command::queue::cmdq_next;
            use crate::command::test_support::root::clients::{register_test_client_with_session, session};
            use crate::command::test_support::{IoFixture, run_role};
            use crate::kernel::key::Key;

            run_role(|| async {
                let owner = test_core();
                let core = owner.shared_state();
                let command = core.command_borrow();
                let ui = core.ui_borrow();
                let session = session(&core, b"inflight");
                crate::command::test_support::link_window(core.server_borrow(), session, 0, b"inflight");
                let client = register_test_client_with_session(&core, b"inflight", session);
                let mut driver = IoFixture::start(owner).unwrap();
                let item = core
                    .client_borrow()
                    .admission()
                    .append(Some(client), crate::command::test_support::waiting_command(core.client_borrow()));
                let resumed = Rc::new(crate::queue::QueueState::default());
                core.client_borrow()
                    .admission()
                    .append(
                        Some(client),
                        recording_command(core.client_borrow(), Rc::clone(&resumed), b"resumed"),
                    );
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 0);
                let mut prepared = state();
                prepared.set_prompts(prompt_entries(b"one,two", None, false, false));
                let wrapper =
                    crate::command::test_support::prompt_probe::input(move |command, client, input, key| {
                        let identity = command
                            .ui()
                            .with_client_view(client.unwrap(), |view| {
                                U::prompt::identity(
                                    view.prompt()
                                        .unwrap(),
                                )
                            })
                            .unwrap();
                        let result = handle_input(&mut prepared, command, client, &identity, input, key);
                        assert!(
                            result == PromptResult::PROMPT_CONTINUE,
                            "the first answer keeps the prompt open"
                        );
                        StatusView::new(command.ui()).clear_prompt(client.unwrap());
                        result
                    });
                let spec = StatusPromptSpec {
                    target: None,
                    message: Some(b"one"),
                    input: None,
                    flags: PromptFlags::empty(),
                    kind: PromptKind::PROMPT_TYPE_COMMAND,
                };
                set_status_prompt(command, client, spec, wrapper, Some(item));
                let token = ui
                    .with_client_view(client, |view| {
                        U::prompt::identity(
                            view.prompt()
                                .unwrap(),
                        )
                    })
                    .unwrap();
                let status = StatusView::new(ui);
                let mut input = status.prompt_input(client);
                let mut redraw = 0;
                let pending = input.handle_key(Key::from_char('\r'), &mut redraw);
                assert_eq!(Rc::strong_count(&token), 3);

                dispatch::action(command, Some(client), &mut input, pending, &mut redraw);

                assert_eq!(token.waiting_item(), None, "free continued the outstanding item");
                assert_eq!(Rc::strong_count(&token), 1, "the prepared state was released");
                assert!(
                    ui.with_client_view(client, |view| {
                        view.prompt()
                            .is_none()
                    })
                    .unwrap()
                );
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 1);
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 0);
                assert_eq!(recorded_runs(&resumed, b"resumed"), 1, "the item is continued exactly once");
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    mod queue_order {
        use super::super::*;
        use super::{TAIL, U, recorded_runs, synthetic_command};
        use crate::command::queue::cmdq_next;
        use crate::command::test_support::CommandFixture;
        use crate::command::test_support::root::clients::{register_test_client_with_session, session};
        use crate::command::test_support::{IoFixture, run_role};
        use crate::kernel::geometry::Size;
        use crate::kernel::key::Key;
        use std::rc::Rc;

        /// C cmd-command-prompt.c:213–249 updates the next prompt before expansion, then inserts or appends.
        #[test]
        fn multipart_updates_before_expansion_and_preserves_foreground_and_background_queue_positions() {
            run_role(|| async {
                let owner = crate::command::test_support::test_core();
                let core = owner.shared_state();
                let command = core.command_borrow();
                let clients = core.client_borrow();
                let ui = core.ui_borrow();
                let buffers = core
                    .format_borrow()
                    .buffers();
                let session = session(&core, b"multipart");
                crate::command::test_support::link_window(core.server_borrow(), session, 0, b"multipart");
                let client = register_test_client_with_session(&core, b"multipart", session);
                crate::command::test_support::root::clients::install_status_deadline_orders(&core, client);
                ui.with_client_and_view_mut(client, |client, view| {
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
                    let list = crate::command::parser::parse(command, text.as_bytes(), None).unwrap();
                    let queues = CommandQueues::new(command);
                    let item = clients
                        .admission()
                        .append(Some(client), cmdq_get_command(list, None));
                    assert_eq!(
                        cmdq_next(command, Some(client), &mut driver.io_context()),
                        u32::from(background)
                    );
                    assert_eq!(
                        clients.with_clients(|clients| clients.client_pins(client)),
                        Some(if background { 2 } else { 3 })
                    );
                    let tail_ran = Rc::new(crate::queue::QueueState::default());
                    clients
                        .admission()
                        .append(
                            Some(client),
                            synthetic_command(
                                core.client_borrow(),
                                &TAIL,
                                &[name.as_bytes(), name.as_bytes()],
                                Some(Rc::clone(&tail_ran)),
                            ),
                        );
                    assert!(
                        crate::command::prompt::dispatch::status_key(
                            command,
                            client,
                            Key::from_char('\r'),
                            None
                        ) == PromptKeyResult::PROMPT_KEY_HANDLED
                    );
                    assert!(
                        buffers
                            .get(name.as_bytes())
                            .is_none()
                    );
                    assert_eq!(
                        queues
                            .find_waiting(item)
                            .is_some(),
                        !background
                    );
                    U::status_view::redraw_prompt(&StatusView::new(ui), client);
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
                    assert!(
                        crate::command::prompt::dispatch::status_key(
                            command,
                            client,
                            Key::from_char('\r'),
                            None
                        ) == PromptKeyResult::PROMPT_KEY_CLOSE
                    );
                    assert_eq!(
                        clients
                            .queue()
                            .running(crate::queue::QueueOwner::Client(client)),
                        (!background).then_some(item)
                    );
                    assert_eq!(
                        clients.with_clients(|clients| clients.client_pins(client)),
                        Some(if background { 3 } else { 4 }),
                        "prompt free released its prepared pin before queued work runs"
                    );
                    assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 2);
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
                let invalid = crate::command::parser::parse(
                    command,
                    b"command-prompt -T invalid-kind 'display-message %1'",
                    None,
                )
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
            crate::command::test_support::link_window(core.server_borrow(), session, 0, name);
            let client = register_test_client_with_session(core, name, session);
            crate::command::test_support::root::clients::install_status_deadline_orders(core, client);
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
            run_role(|| async {
                let owner = crate::command::test_support::test_core();
                let core = owner.shared_state();
                let command = core.command_borrow();
                let clients = core.client_borrow();
                let client = status_client(&core, b"teardown");
                let mut driver = IoFixture::start(owner).unwrap();
                let list = crate::command::parser::parse(
                    command,
                    b"command-prompt -p first 'set-buffer -b unwanted %1'",
                    None,
                )
                .unwrap();
                let item = clients
                    .admission()
                    .append(Some(client), cmdq_get_command(list, None));
                let resumed = Rc::new(crate::queue::QueueState::default());
                clients
                    .admission()
                    .append(
                        Some(client),
                        crate::command::test_support::recording_command(
                            core.client_borrow(),
                            Rc::clone(&resumed),
                            b"resumed",
                        ),
                    );
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 0);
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
                        .running(crate::queue::QueueOwner::Client(client)),
                    Some(item),
                    "prompt free continues the item"
                );
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 1);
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

    mod command_prompt_state {
        use super::super::{
            CommandPromptState, PromptContinuation, PromptFlags, PromptKeyResult, PromptKind, PromptResult,
            handle_input, prompt_entries,
        };
        use crate::ui::prompt::{Prompt, PromptFire, options::PromptOptions};

        mod completion {
            use super::*;
            use crate::command::test_support::drain_global_queue;

            /// A waiting prompt with one pending command and no pane or client.
            fn waiting_prompt(
                core: &crate::command::test_support::CommandFixture,
                flags: PromptFlags,
            ) -> (Box<Prompt>, PromptFire) {
                let item = core
                    .client_borrow()
                    .admission()
                    .append(None, crate::command::test_support::empty_command(core.client_borrow()));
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
                        waiting_item: Some(item),
                        ..Default::default()
                    },
                );
                let call = super::super::begin(core, &mut owner);
                (owner, call)
            }

            /// Given a waiting prompt, when cancelled, then it clears its item without accepting any input.
            #[test]
            fn cancellation_clears_the_waiting_item_once() {
                // Given
                let core = crate::command::test_support::test_core();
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
                            .queue(),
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
                // Given
                let core = crate::command::test_support::test_core();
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
                            .queue(),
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
