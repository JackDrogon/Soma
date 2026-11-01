use soma_kernel::error::Result;
use soma_kernel::target::{FindFlags, TargetKind};

use crate::args::Args;
use crate::argument_parse_spec::{ArgumentParseKind, ArgumentParseSpec};
use crate::command_id::CommandId;
use crate::command_spec::{CmdEntryFlags, CommandSpec, CommandTargetSpec};

/// Defines `set-hook`, allowing command blocks as hook values and tolerating unresolved pane targets.
pub static CMD_SET_HOOK_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::SetHook,
    name: "set-hook",
    description: "Set or remove a hook.",
    alias: None,
    args: ArgumentParseSpec {
        template: "agpERTt:uB:w",
        lower: 0,
        upper: 2,
        cb: Some(cmd_set_option_args_parse),
    },
    usage: "[-agpERTuw] [-B name:what:format] [-t target-pane] [hook] [command]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

/// Defines `set-option` scope flags and string-or-command values, with an optional pane target.
pub static CMD_SET_OPTION_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::SetOption,
    name: "set-option",
    description: "Set a server, session, or pane option.",
    alias: Some("set"),
    args: ArgumentParseSpec {
        template: "aFgopqst:uUw",
        lower: 1,
        upper: 2,
        cb: Some(cmd_set_option_args_parse),
    },
    usage: "[-aFgopqsuUw] [-t target-pane] option [value]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

/// Defines the window-targeted `set-window-option` grammar, sharing option-value parsing with `set-option`.
pub static CMD_SET_WINDOW_OPTION_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::SetWindowOption,
    name: "set-window-option",
    description: "Set a window option.",
    alias: Some("setw"),
    args: ArgumentParseSpec {
        template: "aFgoqt:u",
        lower: 1,
        upper: 2,
        cb: Some(cmd_set_option_args_parse),
    },
    usage: "[-aFgoqu] [-t target-window] option [value]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

/// Defines `show-hooks` with scope selection, formatting and an optional hook name.
pub static CMD_SHOW_HOOKS_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ShowHooks,
    name: "show-hooks",
    description: "Show hooks.",
    alias: None,
    args: ArgumentParseSpec {
        template: "BF:gpt:w",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: "[-Bgpw] [-F format] [-t target-pane] [hook]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

/// Defines `show-options` with scope selection, formatting and an optional option name.
pub static CMD_SHOW_OPTIONS_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ShowOptions,
    name: "show-options",
    description: "Show server, session, or pane options.",
    alias: Some("show"),
    args: ArgumentParseSpec {
        template: "AgF:Hpqst:vw",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: "[-AgHpqsvw] [-F format] [-t target-pane] [option]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

/// Defines `show-window-options` with window targeting and optional single-option output.
pub static CMD_SHOW_WINDOW_OPTIONS_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ShowWindowOptions,
    name: "show-window-options",
    description: "Show window options.",
    alias: Some("showw"),
    args: ArgumentParseSpec {
        template: "F:gvt:",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: "[-gv] [-F format] [-t target-window] [option]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

/// Port of `cmd_set_option_args_parse()`: accepts command groups for monitor arguments or option values.
/// Other option names must be strings; this callback neither advances the cursor nor rejects a kind.
fn cmd_set_option_args_parse(arguments: &Args, index: usize, _cursor: &mut usize) -> Result<ArgumentParseKind> {
    if arguments.flag_count(b'B') != 0 || index == 1 {
        Ok(ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING)
    } else {
        Ok(ArgumentParseKind::ARGS_PARSE_STRING)
    }
}

#[cfg(test)]
mod tests {
    use super::{CMD_SET_HOOK_ENTRY, CMD_SET_OPTION_ENTRY, CMD_SET_WINDOW_OPTION_ENTRY};
    use crate::args::Args;
    use crate::argument_parse_spec::ArgumentParseKind;

    /// Only values accept blocks, unless monitor mode permits them at every position.
    #[test]
    fn option_commands_accept_blocks_for_values_or_monitor_arguments() {
        for spec in [&CMD_SET_HOOK_ENTRY, &CMD_SET_OPTION_ENTRY, &CMD_SET_WINDOW_OPTION_ENTRY] {
            let callback = spec
                .args
                .cb
                .unwrap();
            for monitor in [false, true] {
                let mut args = Args::default();
                if monitor {
                    args.set(b'B', None, false);
                }
                let mut cursor = 7;
                for index in 0..4 {
                    let expected = if monitor || index == 1 {
                        ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING
                    } else {
                        ArgumentParseKind::ARGS_PARSE_STRING
                    };
                    assert!(callback(&args, index, &mut cursor).unwrap() == expected);
                    assert_eq!(cursor, 7);
                }
            }
        }
    }
}
