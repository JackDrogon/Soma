use std::borrow::Cow;

use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_format::format_tree::{FormatContext, FormatFlags, FormatTree};
use soma_format::jobs::cache_identity::FormatTag;
use soma_kernel::queue_item::QueueFlow;
use soma_language::catalogue::registration::{CMD_TABLE, cmd_find};
use soma_language::command::Command;
use soma_language::command_spec::CommandSpec;
use soma_platform::text_diagnostics::WidthTableExt;

pub(crate) const LIST_COMMANDS_TEMPLATE: &[u8] =
    b"#{command_list_name}#{?command_list_alias, (#{command_list_alias}),} #{command_list_usage}";
const LIST_COMMANDS_HELP_TEMPLATE: &[u8] =
    b"#{p|#{command_list_name_width}:command_list_name} #{command_list_description}";
pub(crate) const CMD_LIST_COMMANDS_EXEC: CmdExec = cmd_list_commands;
/// Replaces the command metadata keys and prints the expanded template unless it is empty.
fn print_command_entry(entry: &CommandSpec, tree: &mut FormatTree<'_>, template: &[u8], ctx: &CmdCtx<'_, '_>) {
    tree.add(b"command_list_name", |value| {
        value.bytes(
            entry
                .name
                .as_bytes(),
        )
    });
    tree.add(b"command_list_alias", |value| {
        value.bytes(
            entry
                .alias
                .unwrap_or("")
                .as_bytes(),
        )
    });
    tree.add(b"command_list_usage", |value| {
        value.bytes(
            entry
                .usage
                .as_bytes(),
        )
    });
    tree.add(b"command_list_description", |value| {
        value.bytes(
            entry
                .description
                .as_bytes(),
        )
    });
    let line = tree.expand(template);
    if !line.is_empty() {
        ctx.print_data(&line);
    }
}
/// Executes `list-commands`, port of `cmd_list_commands()` in `cmd-list-commands.c`.
/// Prints syntax, short help or verbose help; `-F` overrides the built-in template. Command lookup errors
/// are reported, and no session/window/pane target is required.
fn cmd_list_commands(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let template: Cow<'_, [u8]> = match arguments.get(b'F') {
        Some(template) => Cow::Borrowed(template),
        None => match arguments.flag_count(b'h') {
            0 => Cow::Borrowed(LIST_COMMANDS_TEMPLATE),
            1 => Cow::Borrowed(LIST_COMMANDS_HELP_TEMPLATE),
            _ => Cow::Owned([LIST_COMMANDS_TEMPLATE, b"\n    #{command_list_description}"].concat()),
        },
    };
    let only = match arguments.string(0) {
        Some(command) => match cmd_find(command) {
            Ok(entry) => Some(entry),
            Err(error) => {
                ctx.report(&error);
                return Err(error);
            }
        },
        None => None,
    };
    let command_pack = ctx.command_borrow();
    let mut tree = FormatTree::new_for_keys(
        command_pack.formats(),
        FormatContext::Jobs,
        ctx.client_key(),
        ctx.item_id(),
        FormatTag::None,
        FormatFlags::empty(),
    );
    tree.defaults_by_key(None, None, None, None);
    let name_width = |entry: &CommandSpec| {
        command_pack
            .mux()
            .widths()
            .width(
                entry
                    .name
                    .as_bytes(),
            )
    };
    let width = match only {
        Some(entry) => name_width(entry),
        None => CMD_TABLE
            .iter()
            .map(|entry| name_width(entry))
            .max()
            .expect("command registry is not empty"),
    };
    tree.add(b"command_list_name_width", |value| write!(value, "{width}"));
    if let Some(entry) = only {
        print_command_entry(entry, &mut tree, &template, ctx);
    } else {
        for entry in CMD_TABLE {
            print_command_entry(entry, &mut tree, &template, ctx);
        }
    }
    Ok(QueueFlow::Normal)
}

#[cfg(test)]
mod tests {
    use soma_command::parser;
    use soma_command::queue::queues::cmdq_next;
    use soma_kernel::client_flags::ClientFlags;
    use soma_queue::queue_item_batch::cmdq_get_command;
    use soma_test_harness::local_runtime::run_local as run_role;

    use crate::test_fixtures;
    use crate::test_fixtures::root::control::{queued_client, replies};
    use crate::test_fixtures::{IoFixture, initialize_options};

    fn command_replies(commands: &[&[u8]]) -> Vec<(Vec<u8>, bool)> {
        run_role(|| async {
            let owner = test_fixtures::test_core();
            let core = owner.shared_state();
            initialize_options(core.mux_borrow());
            let client = queued_client(&core);
            core.client_borrow()
                .with_clients_mut(|clients| {
                    clients
                        .client_mut(client)
                        .unwrap()
                        .apply_flags(ClientFlags::CONTROL | ClientFlags::UTF8, ClientFlags::empty());
                });
            let mut driver = IoFixture::start(owner).unwrap();
            let mut output = Vec::new();
            for command in commands {
                let before = replies(&core, client).len();
                let list = parser::entry::parse(core.command_borrow(), command, None).unwrap();
                core.client_borrow()
                    .admission()
                    .append(Some(client), cmdq_get_command(list, None));
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);
                let lines = replies(&core, client);
                let lines = &lines[before..];
                assert!(lines[0].starts_with(b"%begin "));
                let success = lines
                    .last()
                    .unwrap()
                    .starts_with(b"%end ");
                output.push((lines[1..lines.len() - 1].join(b"\n".as_slice()), success));
            }
            driver
                .shutdown()
                .await
                .unwrap();
            output
        })
        .unwrap()
    }

    #[test]
    fn help_aligns_all_commands_but_not_a_single_resolved_name() {
        let replies = command_replies(&[b"list-commands -h", b"list-commands -h ls"]);
        let (output, success) = &replies[0];
        assert!(*success);
        let lines: Vec<_> = output
            .split(|&byte| byte == b'\n')
            .collect();
        assert_eq!(lines.len(), 92);
        assert_eq!(lines[0], b"attach-session       Attach to an existing session.");
        assert_eq!(lines[8], b"clear-prompt-history Clear interactive prompt history.");
        assert_eq!(replies[1], (b"list-sessions List sessions and their state.".to_vec(), true));
    }

    #[test]
    fn repeated_help_adds_description_after_syntax() {
        for reply in command_replies(&[b"list-commands -hh kill-server", b"list-commands -hhh kill-server"]) {
            assert_eq!(reply, (b"kill-server \n    Stop the tmux server.".to_vec(), true));
        }
    }

    #[test]
    fn custom_format_overrides_help_and_exposes_description_and_width() {
        let replies = command_replies(&[
            b"list-commands -hh -F '#{command_list_name_width}|#{command_list_name}|#{command_list_alias}|#{command_list_usage}|#{command_list_description}' lscm",
            b"list-commands -F '#{command_list_name_width}|#{command_list_description}'",
            b"list-commands -hh -F ''",
        ]);
        assert_eq!(
            replies[0],
            (
                b"13|list-commands|lscm|[-h] [-F format] [command]|List commands or show command syntax."
                    .to_vec(),
                true
            )
        );
        let (output, success) = &replies[1];
        assert!(*success);
        assert!(
            output
                .split(|&byte| byte == b'\n')
                .all(|line| line.starts_with(b"20|"))
        );
        assert_eq!(replies[2], (Vec::new(), true));
    }

    #[test]
    fn help_alias_keeps_the_help_flag_when_a_command_is_supplied() {
        let replies = command_replies(&[b"help kill-server", b"help -h kill-server"]);
        assert_eq!(replies[0], (b"kill-server Stop the tmux server.".to_vec(), true));
        assert_eq!(replies[1], (b"kill-server \n    Stop the tmux server.".to_vec(), true));
    }

    #[test]
    fn unknown_commands_keep_the_lookup_error_and_error_frame() {
        assert_eq!(
            command_replies(&[b"list-commands no-such-command"])[0],
            (b"unknown command: no-such-command".to_vec(), false)
        );
    }
}
