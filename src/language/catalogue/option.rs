use crate::kernel::error::Result;
use crate::kernel::target::{FindFlags, TargetKind};
use crate::language::{
    Args, ArgumentParseKind, ArgumentParseSpec, CmdEntryFlags, CommandId, CommandSpec, CommandTargetSpec,
};

pub static CMD_SET_HOOK_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::SetHook,
    name: c"set-hook",
    description: c"Set or remove a hook.",
    alias: None,
    args: ArgumentParseSpec {
        template: c"agpERTt:uB:w",
        lower: 0,
        upper: 2,
        cb: Some(cmd_set_option_args_parse),
    },
    usage: c"[-agpERTuw] [-B name:what:format] [-t target-pane] [hook] [command]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

pub static CMD_SET_OPTION_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::SetOption,
    name: c"set-option",
    description: c"Set a server, session, or pane option.",
    alias: Some(c"set"),
    args: ArgumentParseSpec {
        template: c"aFgopqst:uUw",
        lower: 1,
        upper: 2,
        cb: Some(cmd_set_option_args_parse),
    },
    usage: c"[-aFgopqsuUw] [-t target-pane] option [value]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

pub static CMD_SET_WINDOW_OPTION_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::SetWindowOption,
    name: c"set-window-option",
    description: c"Set a window option.",
    alias: Some(c"setw"),
    args: ArgumentParseSpec {
        template: c"aFgoqt:u",
        lower: 1,
        upper: 2,
        cb: Some(cmd_set_option_args_parse),
    },
    usage: c"[-aFgoqu] [-t target-window] option [value]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

pub static CMD_SHOW_HOOKS_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ShowHooks,
    name: c"show-hooks",
    description: c"Show hooks.",
    alias: None,
    args: ArgumentParseSpec {
        template: c"BF:gpt:w",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-Bgpw] [-F format] [-t target-pane] [hook]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

pub static CMD_SHOW_OPTIONS_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ShowOptions,
    name: c"show-options",
    description: c"Show server, session, or pane options.",
    alias: Some(c"show"),
    args: ArgumentParseSpec {
        template: c"AgF:Hpqst:vw",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-AgHpqsvw] [-F format] [-t target-pane] [option]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

pub static CMD_SHOW_WINDOW_OPTIONS_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ShowWindowOptions,
    name: c"show-window-options",
    description: c"Show window options.",
    alias: Some(c"showw"),
    args: ArgumentParseSpec {
        template: c"F:gvt:",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-gv] [-F format] [-t target-window] [option]",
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
    use crate::language::{Args, ArgumentParseKind};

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
