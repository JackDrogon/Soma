use soma_kernel::error::Result;
use soma_kernel::target::{FindFlags, TargetKind};

use crate::args::Args;
use crate::argument_parse_spec::{ArgumentParseKind, ArgumentParseSpec};
use crate::command_id::CommandId;
use crate::command_spec::{CmdEntryFlags, CommandSpec, CommandTargetSpec};

/// The `if-shell` grammar: a string condition followed by one or two string-or-block command branches.
pub static CMD_IF_SHELL_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::IfShell,
    name: "if-shell",
    description: "Run a command conditionally.",
    alias: Some("if"),
    args: ArgumentParseSpec {
        template: "bFt:",
        lower: 2,
        upper: 3,
        cb: Some(cmd_if_shell_args_parse),
    },
    usage: "[-bF] [-t target-pane] shell-command command [command]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::empty(),
};

pub(crate) static CMD_RUN_SHELL_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::RunShell,
    name: "run-shell",
    description: "Run a shell command.",
    alias: Some("run"),
    args: ArgumentParseSpec {
        template: "bd:Ct:Es:c:",
        lower: 0,
        upper: u32::MAX,
        cb: Some(cmd_run_shell_args_parse),
    },
    usage: "[-bCE] [-c start-directory] [-d delay] [-t target-pane] [shell-command [argument ...]]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::empty(),
};

pub(crate) static CMD_SOURCE_FILE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::SourceFile,
    name: "source-file",
    description: "Load commands from a configuration file.",
    alias: Some("source"),
    args: ArgumentParseSpec {
        template: "t:Fnqv",
        lower: 1,
        upper: u32::MAX,
        cb: None,
    },
    usage: "[-Fnqv] [-t target-pane] path ...",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::empty(),
};

pub(crate) static CMD_WAIT_FOR_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::WaitFor,
    name: "wait-for",
    description: "Wait for or signal named channels and events.",
    alias: Some("wait"),
    args: ArgumentParseSpec {
        template: "EF:LSUlvw:",
        lower: 1,
        upper: 1,
        cb: None,
    },
    usage: "[-ELSUlv] [-F format] [-w waiter] name",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::empty(),
};

/// Ports `cmd_if_shell_args_parse()` from `cmd-if-shell.c`: only branch arguments accept command blocks.
fn cmd_if_shell_args_parse(_args: &Args, index: usize, _cursor: &mut usize) -> Result<ArgumentParseKind> {
    if index == 1 || index == 2 {
        return Ok(ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING);
    }
    Ok(ArgumentParseKind::ARGS_PARSE_STRING)
}

/// Ports `cmd_run_shell_args_parse()` from `cmd-run-shell.c`: `-C` accepts command blocks as well as strings.
fn cmd_run_shell_args_parse(args: &Args, _index: usize, _cursor: &mut usize) -> Result<ArgumentParseKind> {
    if args.flag_count(b'C') != 0 {
        return Ok(ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING);
    }
    Ok(ArgumentParseKind::ARGS_PARSE_STRING)
}

#[cfg(test)]
mod tests {
    use super::{CMD_IF_SHELL_ENTRY, CMD_RUN_SHELL_ENTRY};
    use crate::args::Args;
    use crate::argument_parse_spec::ArgumentParseKind;

    /// The shell condition stays a string; only the two branch positions accept command blocks.
    #[test]
    fn if_shell_accepts_commands_only_in_branches() {
        let args = Args::default();
        let callback = CMD_IF_SHELL_ENTRY
            .args
            .cb
            .unwrap();
        let mut cursor = 0;
        for (index, expected) in [
            ArgumentParseKind::ARGS_PARSE_STRING,
            ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING,
            ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING,
            ArgumentParseKind::ARGS_PARSE_STRING,
        ]
        .into_iter()
        .enumerate()
        {
            assert!(callback(&args, index, &mut cursor).unwrap() == expected);
            assert_eq!(cursor, 0);
        }
    }

    /// Command mode accepts blocks at every position without consuming the callback cursor.
    #[test]
    fn run_shell_accepts_commands_only_with_command_mode() {
        let callback = CMD_RUN_SHELL_ENTRY
            .args
            .cb
            .unwrap();
        for command_mode in [false, true] {
            let mut args = Args::default();
            if command_mode {
                args.set(b'C', None, false);
            }
            let expected = if command_mode {
                ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING
            } else {
                ArgumentParseKind::ARGS_PARSE_STRING
            };
            let mut cursor = 7;
            for index in 0..4 {
                assert!(callback(&args, index, &mut cursor).unwrap() == expected);
                assert_eq!(cursor, 7);
            }
        }
    }
}
