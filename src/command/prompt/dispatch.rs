use crate::command::CommandBorrow;
use crate::command::queue::queues::CommandQueues;
use crate::kernel::key::Key;
use crate::kernel::model_key::ClientKey;
use crate::kernel::model_key::PaneKey;
use crate::kernel::mouse::MouseEvent;
use crate::platform::bytes::c_string_bytes;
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

#[cfg(not(test))]
mod probe_dispatch {
    use super::*;
    /// Eliminates the unreachable production observer.
    pub(super) fn run(
        _: CommandBorrow<'_>,
        _: Option<ClientKey>,
        _: Option<&[u8]>,
        _: PromptKeyResult,
        probe: &mut crate::ui::prompt::continuation::probe::PromptProbe,
    ) -> PromptResult {
        match *probe {}
    }
}

#[cfg(test)]
mod probe_dispatch {
    use super::*;
    pub(super) fn run(
        command: CommandBorrow<'_>,
        client: Option<ClientKey>,
        input: Option<&[u8]>,
        key: PromptKeyResult,
        probe: &mut crate::ui::prompt::continuation::probe::PromptProbe,
    ) -> PromptResult {
        (probe.input_mut())(command, client, input, key)
    }
}
