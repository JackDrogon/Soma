use crate::language::{ArgumentParseSpec, CmdEntryFlags, CommandId, CommandSpec, CommandTargetSpec};

pub static CMD_KILL_SERVER_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::KillServer,
    name: c"kill-server",
    description: c"Stop the tmux server.",
    alias: None,
    args: ArgumentParseSpec {
        template: c"",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::empty(),
};

pub static CMD_LIST_COMMANDS_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ListCommands,
    name: c"list-commands",
    description: c"List commands or show command syntax.",
    alias: Some(c"lscm"),
    args: ArgumentParseSpec {
        template: c"F:h",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-h] [-F format] [command]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::START_SERVER.union(CmdEntryFlags::AFTER_HOOK),
};

pub static CMD_SERVER_ACCESS_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ServerAccess,
    name: c"server-access",
    description: c"Manage access to the tmux server.",
    alias: None,
    args: ArgumentParseSpec {
        template: c"adglrw",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-adglrw] [-t target-pane] [user|group]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::CLIENT_CAN_FAIL,
};

pub static CMD_SHOW_MESSAGES_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ShowMessages,
    name: c"show-messages",
    description: c"Show server and client messages.",
    alias: Some(c"showmsgs"),
    args: ArgumentParseSpec {
        template: c"JTt:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-JT] [-t target-client]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK
        .union(CmdEntryFlags::CLIENT_T_FLAG)
        .union(CmdEntryFlags::CLIENT_CAN_FAIL),
};

pub static CMD_START_SERVER_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::StartServer,
    name: c"start-server",
    description: c"Start the tmux server.",
    alias: Some(c"start"),
    args: ArgumentParseSpec {
        template: c"",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::START_SERVER,
};
