use crate::command::cmd::{CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::CmdCtx;
use crate::error::{Error, UiError};
use crate::platform::bytes::c_string_bytes;
pub use crate::ui::prompt::PromptKind;
use bstr::BString;
use std::ptr;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::CommandTargetSpec;

use crate::command::cmd::CmdEntryFlags;
pub static CMD_SHOW_PROMPT_HISTORY_ENTRY: CommandEntry = CommandEntry {
    name: c"show-prompt-history",
    alias: Some(c"showphist"),
    args: ArgumentParseSpec {
        template: c"T:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-T prompt-type]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_show_prompt_history_exec,
};
pub static CMD_CLEAR_PROMPT_HISTORY_ENTRY: CommandEntry = CommandEntry {
    name: c"clear-prompt-history",
    alias: Some(c"clearphist"),
    args: ArgumentParseSpec {
        template: c"T:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-T prompt-type]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_show_prompt_history_exec,
};
fn cmd_show_prompt_history_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    let arguments = command.args();
    let requested_type = arguments.get(b'T');
    if ptr::eq(command.entry(), &CMD_CLEAR_PROMPT_HISTORY_ENTRY) {
        match requested_type {
            None => {
                for history_type in PromptKind::HISTORY_KINDS {
                    ctx.core()
                        .prompt_history()
                        .clear(history_type);
                }
            }
            Some(type_name) => {
                let history_type = PromptKind::from_name(c_string_bytes(type_name));
                if history_type == PromptKind::PROMPT_TYPE_INVALID {
                    let error = Error::from(UiError::PromptHistoryTypeInvalid {
                        name: BString::from(type_name),
                    });
                    ctx.report(&error);
                    return Err(error);
                }
                ctx.core()
                    .prompt_history()
                    .clear(history_type);
            }
        }
        return Ok(CmdFlow::Normal);
    }
    match requested_type {
        None => {
            for history_type in PromptKind::HISTORY_KINDS {
                print_history_heading(
                    ctx,
                    history_type
                        .name()
                        .to_bytes(),
                );
                let entries = ctx
                    .core()
                    .prompt_history()
                    .entries(history_type);
                for (index, value) in entries
                    .iter()
                    .enumerate()
                {
                    print_history_entry(ctx, index + 1, value);
                }
                ctx.print_data(b"");
            }
        }
        Some(type_name) => {
            let history_type = PromptKind::from_name(c_string_bytes(type_name));
            if history_type == PromptKind::PROMPT_TYPE_INVALID {
                let error = Error::from(UiError::PromptHistoryTypeInvalid {
                    name: BString::from(type_name),
                });
                ctx.report(&error);
                return Err(error);
            }
            print_history_heading(
                ctx,
                history_type
                    .name()
                    .to_bytes(),
            );
            let entries = ctx
                .core()
                .prompt_history()
                .entries(history_type);
            for (index, value) in entries
                .iter()
                .enumerate()
            {
                print_history_entry(ctx, index + 1, value);
            }
            ctx.print_data(b"");
        }
    }
    Ok(CmdFlow::Normal)
}

fn print_history_heading(ctx: &CmdCtx<'_, '_>, type_name: &[u8]) {
    ctx.print_fmt(|message| {
        message.bytes(b"History for ");
        message.bytes(type_name);
        message.bytes(b":\n");
    });
}

fn print_history_entry(ctx: &CmdCtx<'_, '_>, position: usize, value: &[u8]) {
    ctx.print_fmt(|message| {
        // The history position was printed with `%d`, so it keeps its signed
        // reading of the unsigned counter.
        write!(message, "{}: ", position as i32);
        message.bytes(value);
    });
}

#[cfg(test)]
mod tests {
    mod history_commands {
        use crate::app::core::CoreState;
        use crate::app::driver::{RoleDriver, run_role};
        use crate::app::server_client::ClientFlags;
        use crate::command::cmd::CmdList;
        use crate::command::cmd_queue::{cmdq_get_command, cmdq_next};
        use crate::control::test_support::{queued_client, replies};
        use crate::mux::model::ClientKey;
        use crate::ui::prompt::PromptKind;

        /// A real command queue dispatch, retaining only its history payload rather than dynamic control guards.
        fn execute(
            core: &CoreState,
            driver: &mut RoleDriver,
            client: ClientKey,
            command: &[u8],
        ) -> Vec<Vec<u8>> {
            let before = replies(core, client).len();
            let commands = CmdList::parse(core, command, None).unwrap_or_else(|_| panic!("command {command:?}"));
            core.command_queues()
                .append(Some(client), cmdq_get_command(commands, None));
            assert_eq!(cmdq_next(Some(client), &mut driver.io_context()), 1);
            let lines = replies(core, client)
                .into_iter()
                .skip(before);
            lines
                .filter(|line| !line.starts_with(b"%"))
                .collect()
        }

        /// A control client that preserves the history's non-UTF-8 bytes.
        fn client(core: &CoreState) -> ClientKey {
            crate::command::test_support::initialize_options(core);
            let client = queued_client(core);
            core.with_registry_mut(|registry| {
                let client = registry
                    .client_mut(client)
                    .unwrap();
                client.apply_flags(ClientFlags::CONTROL | ClientFlags::UTF8, ClientFlags::empty());
            });
            core.prompt_history()
                .add(b"command-\xff", PromptKind::PROMPT_TYPE_COMMAND);
            core.prompt_history()
                .add(b"search-\xfe", PromptKind::PROMPT_TYPE_SEARCH);
            client
        }

        /// Given both histories, when shown with and without -T, then headings, order and bytes stay exact.
        #[test]
        fn show_type_selection_preserves_headings_order_and_bytes() {
            run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = RoleDriver::start(owner).unwrap();
                let client = client(core);
                // When / Then
                for (command, expected) in [
                    (
                        b"show-prompt-history -T command".as_slice(),
                        vec![b"History for command:\n".to_vec(), b"1: command-\xff".to_vec(), vec![]],
                    ),
                    (
                        b"show-prompt-history -T search".as_slice(),
                        vec![b"History for search:\n".to_vec(), b"1: search-\xfe".to_vec(), vec![]],
                    ),
                    (
                        b"show-prompt-history".as_slice(),
                        vec![
                            b"History for command:\n".to_vec(),
                            b"1: command-\xff".to_vec(),
                            vec![],
                            b"History for search:\n".to_vec(),
                            b"1: search-\xfe".to_vec(),
                            vec![],
                        ],
                    ),
                ] {
                    assert_eq!(execute(core, &mut driver, client, command), expected, "command {command:?}");
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given both histories, when cleared with -T or without it, then only the selected kinds disappear.
        #[test]
        fn clear_selects_one_kind_or_all_kinds() {
            run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = RoleDriver::start(owner).unwrap();
                let client = client(core);
                // When / Then
                assert!(execute(core, &mut driver, client, b"clear-prompt-history -T search").is_empty());
                assert_eq!(
                    execute(core, &mut driver, client, b"show-prompt-history -T search"),
                    [b"History for search:\n".to_vec(), vec![]]
                );
                assert_eq!(
                    core.prompt_history()
                        .entries(PromptKind::PROMPT_TYPE_COMMAND),
                    [bstr::BString::from(b"command-\xff")]
                );
                assert!(execute(core, &mut driver, client, b"clear-prompt-history -T command").is_empty());
                assert!(
                    core.prompt_history()
                        .entries(PromptKind::PROMPT_TYPE_COMMAND)
                        .is_empty()
                );
                core.prompt_history()
                    .add(b"again", PromptKind::PROMPT_TYPE_COMMAND);
                core.prompt_history()
                    .add(b"again", PromptKind::PROMPT_TYPE_SEARCH);
                assert!(execute(core, &mut driver, client, b"clear-prompt-history").is_empty());
                assert_eq!(
                    execute(core, &mut driver, client, b"show-prompt-history"),
                    [b"History for command:\n".to_vec(), vec![], b"History for search:\n".to_vec(), vec![]]
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given invalid -T names, when either command runs, then the error bytes and histories are preserved.
        #[test]
        fn invalid_types_report_exact_errors_without_clearing_history() {
            run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = RoleDriver::start(owner).unwrap();
                let client = client(core);
                for command_name in [b"show-prompt-history".as_slice(), b"clear-prompt-history"] {
                    for name in [b"unknown".as_slice(), b"", b"Search", b"\xff"] {
                        let mut command = command_name.to_vec();
                        command.extend_from_slice(b" -T \"");
                        command.extend_from_slice(if name == b"\xff" { b"\\377" } else { name });
                        command.push(b'"');
                        let mut expected = b"invalid type: ".to_vec();
                        expected.extend_from_slice(name);
                        // When / Then
                        assert_eq!(execute(core, &mut driver, client, &command), [expected]);
                        assert_eq!(
                            core.prompt_history()
                                .entries(PromptKind::PROMPT_TYPE_COMMAND),
                            [bstr::BString::from(b"command-\xff")]
                        );
                        assert_eq!(
                            core.prompt_history()
                                .entries(PromptKind::PROMPT_TYPE_SEARCH),
                            [bstr::BString::from(b"search-\xfe")]
                        );
                        core.with_registry(|registry| {
                            let client = registry
                                .client(client)
                                .unwrap();
                            assert_eq!(client.exit_status(), 1);
                        });
                    }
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
