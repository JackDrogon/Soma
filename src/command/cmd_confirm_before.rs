use crate::app::core::CoreState;
use crate::app::server_client::ClientFlags;
use crate::command::arguments::Args;
use crate::command::arguments::args_make_commands_now;
use crate::command::cmd::{CmdError, CmdFlow, CmdList, CmdResult, Command};
use crate::command::cmd_queue::{QueueItemId, cmdq_get_command};
use crate::command::command_queues::CommandQueues;
use crate::mux::model::ClientKey;
use crate::ui::prompt::PromptFlags;
pub use crate::ui::prompt::{PromptKind, PromptResult};
use crate::ui::status_prompt_spec::StatusPromptSpec;
use std::rc::Rc;

pub use crate::command::arguments::{ArgumentParseKind, ArgumentParseSpec};
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::CommandTargetSpec;

use crate::platform::bytes::build_c_string;
struct ConfirmBeforeState {
    item: Option<QueueItemId>,
    cmdlist: Rc<CmdList>,
    confirm_key: u8,
    default_yes: bool,
}
use crate::command::cmd::CmdEntryFlags;

pub static CMD_CONFIRM_BEFORE_ENTRY: CommandEntry = CommandEntry {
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
        build_c_string(|output| {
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
        build_c_string(|output| {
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
        flags: PromptFlags::SINGLE,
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
                    .flags()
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
                client.set_exit_status(i32::from(!confirmed));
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
        use crate::app::driver::{RoleDriver, run_role};
        use crate::command::cmd_queue::cmdq_next;

        /// Given a live client, when confirmation arrives, then only the configured key or default enter queues commands.
        #[test]
        fn only_confirmed_input_queues_the_command() {
            run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                crate::command::test_support::initialize_options(core);
                let mut driver = RoleDriver::start(owner).unwrap();
                let client = crate::app::server_client::test_support::register_test_client(core, b"confirm");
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
                        cmdlist: CmdList::parse(core, command.as_bytes(), None)
                            .unwrap_or_else(|_| panic!("test confirmation command")),
                        confirm_key,
                        default_yes,
                    };

                    // When
                    let result = cmd_confirm_before_callback(core, client, &state, input);

                    // Then
                    assert!(result == PromptResult::PROMPT_CLOSE);
                    let queued = cmdq_next(Some(client), &mut driver.io_context());
                    assert_eq!(queued, expected, "key {confirm_key}, default {default_yes}, input {input:?}");
                    let buffer = crate::app::paste::paste_get(core, name.as_bytes());
                    assert_eq!(
                        buffer.map(|buffer| buffer
                            .data()
                            .to_vec()),
                        (expected == 1).then(|| b"accepted".to_vec())
                    );
                    assert_eq!(cmdq_next(Some(client), &mut driver.io_context()), 0);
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
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = RoleDriver::start(owner).unwrap();
                let client = crate::app::server_client::test_support::register_test_client_with_flags(
                    core,
                    b"dead",
                    ClientFlags::DEAD,
                );
                let state = ConfirmBeforeState {
                    item: None,
                    cmdlist: CmdList::parse(core, b"set-buffer -b confirmed accepted", None)
                        .unwrap_or_else(|_| panic!("test confirmation command")),
                    confirm_key: b'y',
                    default_yes: true,
                };

                // When
                let result = cmd_confirm_before_callback(core, client, &state, Some(b"y"));

                // Then
                assert!(result == PromptResult::PROMPT_CLOSE);
                assert_eq!(cmdq_next(Some(client), &mut driver.io_context()), 0);
                assert!(crate::app::paste::paste_get(core, b"confirmed").is_none());
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }
}
