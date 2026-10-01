use crate::app::core::CoreState;
use crate::app::server_client::ClientFlags;
use crate::command::arguments::Args;
use crate::command::arguments::args_make_commands_now;
use crate::command::cmd::{CmdError, CmdFlow, CmdList, CmdResult, Command};
use crate::command::cmd_queue::{QueueItemId, cmdq_get_command};
use crate::command::command_queues::CommandQueues;
use crate::mux::model::ClientKey;
pub use crate::ui::prompt::{PromptKind, PromptResult};
use crate::ui::status_prompt_spec::StatusPromptSpec;
use std::rc::Rc;

pub use crate::command::arguments::{ArgumentParseKind, ArgumentParseSpec};
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::CommandTargetSpec;

use crate::platform::bytes::build_c_string_or_fatal;
struct ConfirmBeforeState {
    item: Option<QueueItemId>,
    cmdlist: Rc<CmdList>,
    confirm_key: u8,
    default_yes: bool,
}
use crate::command::cmd::CmdEntryFlags;
pub const PROMPT_SINGLE: i32 = 0x1;

pub static cmd_confirm_before_entry: CommandEntry = CommandEntry {
    name: c"confirm-before",
    alias: Some(c"confirm"),
    args: ArgumentParseSpec {
        template: c"bc:p:t:y",
        lower: 1,
        upper: 1,
        cb: Some(cmd_confirm_before_args_parse),
    },
    usage: c"[-by] [-c confirm-key] [-p prompt] [-t target-client] command",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::CLIENT_T_FLAG,
    exec: cmd_confirm_before_exec,
};
fn cmd_confirm_before_args_parse(
    _args: &Args,
    _index: usize,
) -> Result<ArgumentParseKind, crate::command::arguments::ArgsError> {
    Ok(ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING)
}
fn cmd_confirm_before_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let wait = arguments.flag_count(b'b') == 0;
    let cmdlist = args_make_commands_now(ctx.core(), command, ctx.item_id(), 0, true);
    let Some(cmdlist) = cmdlist else { return Err(CmdError) };
    let queue_item = ctx
        .core()
        .command_queues()
        .item(ctx.item_id());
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
            ctx.error_fmt(|message| message.bytes(b"invalid confirm key"));
            return Err(CmdError);
        }
        state.confirm_key = confirm_key[0];
    }
    let new_prompt = if let Some(prompt) = arguments.get(b'p') {
        build_c_string_or_fatal(|output| {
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
        build_c_string_or_fatal(|output| {
            output.bytes(b"Confirm '");
            output.bytes(command_name.to_bytes());
            output.bytes(b"'? (");
            output.bytes(&[state.confirm_key]);
            output.bytes(b"/n) ");
        })
    };
    let spec = StatusPromptSpec {
        target: Some(ctx.target()),
        message: Some(&new_prompt),
        input: None,
        flags: PROMPT_SINGLE,
        kind: PromptKind::PROMPT_TYPE_COMMAND,
    };
    ctx.core()
        .status_line()
        .set_prompt(
            client_key,
            spec,
            Box::new(move |core, _client, input, _key| {
                cmd_confirm_before_callback(core, client_key, &state, input)
            }),
            None,
        );
    Ok(if wait { CmdFlow::Wait } else { CmdFlow::Normal })
}
fn cmd_confirm_before_callback(
    core: &CoreState,
    client: ClientKey,
    state: &ConfirmBeforeState,
    input: Option<&[u8]>,
) -> PromptResult {
    let item = state.item;
    let alive = core.with_registry(|registry| {
        registry
            .client(client)
            .is_some_and(|client| {
                !client
                    .flags
                    .contains(ClientFlags::DEAD)
            })
    });
    let confirmed = alive
        && input.is_some_and(|input| {
            let key = input
                .first()
                .copied()
                .unwrap_or(0);
            key == state.confirm_key || (key == b'\r' && state.default_yes)
        });
    if confirmed {
        if let Some(item) = item {
            let queue_state = CommandQueues::new(core)
                .item(item)
                .state();
            let new_item = cmdq_get_command(Rc::clone(&state.cmdlist), Some(queue_state));
            CommandQueues::new(core).insert_after(item, new_item);
        } else {
            let new_item = cmdq_get_command(Rc::clone(&state.cmdlist), None);
            CommandQueues::new(core).append(Some(client), new_item);
        }
    }
    if let Some(item) = item {
        let item_client = CommandQueues::new(core)
            .item(item)
            .client_key();
        core.with_registry_mut(|registry| {
            if let Some(client) = item_client.and_then(|key| registry.client_mut(key))
                && client
                    .session_key()
                    .is_none()
            {
                client.retval = i32::from(!confirmed);
            }
        });
        CommandQueues::new(core).continue_item(item);
    }
    PromptResult::PROMPT_CLOSE
}

#[cfg(test)]
mod tests {
    use super::*;

    mod confirmation {
        use super::*;
        use crate::app::server_client::Client;
        use crate::command::cmd_queue::QueueOwner;

        /// Given a live client, when confirmation arrives, then only the configured key or default enter queues commands.
        #[test]
        fn only_confirmed_input_queues_the_command() {
            for (confirm_key, default_yes, input, expected) in [
                (b'y', false, Some(b"y".as_slice()), 1),
                (b'x', false, Some(b"x"), 1),
                (b'x', false, Some(b"y"), 0),
                (b'y', true, Some(b"\r"), 1),
                (b'y', false, Some(b"\r"), 0),
                (b'y', true, Some(b"n"), 0),
                (b'y', true, Some(b""), 0),
                (b'y', true, Some(b"\xff"), 0),
                (b'y', true, None, 0),
            ] {
                // Given
                let core = crate::app::core::test_core();
                let client = core.with_registry_mut(|registry| {
                    let key = registry
                        .try_insert_client(Box::new(Client::empty()))
                        .ok()
                        .expect("test client registry");
                    let client = registry
                        .client_mut(key)
                        .unwrap();
                    client.model_key = Some(key);
                    client.core_handle = Some(core.handle());
                    key
                });
                let state = ConfirmBeforeState {
                    item: None,
                    cmdlist: CmdList::parse(&core, b"display-message accepted", None)
                        .unwrap_or_else(|_| panic!("test confirmation command")),
                    confirm_key,
                    default_yes,
                };

                // When
                let result = cmd_confirm_before_callback(&core, client, &state, input);

                // Then
                assert_eq!(result.0, PromptResult::PROMPT_CLOSE.0);
                let queued = core
                    .command_state()
                    .with_queue(QueueOwner::Client(client), |queue| {
                        queue
                            .items
                            .len()
                    });
                assert_eq!(queued, expected, "key {confirm_key}, default {default_yes}, input {input:?}");
                core.command_state()
                    .with_queue(QueueOwner::Client(client), |queue| {
                        queue
                            .items
                            .clear()
                    });
            }
        }

        /// Given a dead client, when the confirmation key arrives, then no command is queued.
        #[test]
        fn dead_clients_cannot_confirm_commands() {
            // Given
            let core = crate::app::core::test_core();
            let mut client = Box::new(Client::empty());
            client
                .flags
                .insert(ClientFlags::DEAD);
            let client = core.with_registry_mut(|registry| {
                registry
                    .try_insert_client(client)
                    .ok()
                    .expect("test client registry")
            });
            let state = ConfirmBeforeState {
                item: None,
                cmdlist: CmdList::parse(&core, b"display-message accepted", None)
                    .unwrap_or_else(|_| panic!("test confirmation command")),
                confirm_key: b'y',
                default_yes: true,
            };

            // When
            let result = cmd_confirm_before_callback(&core, client, &state, Some(b"y"));

            // Then
            assert_eq!(result.0, PromptResult::PROMPT_CLOSE.0);
            assert!(
                core.command_state()
                    .with_queue(QueueOwner::Client(client), |queue| queue
                        .items
                        .is_empty())
            );
        }
    }
}
