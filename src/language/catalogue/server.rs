use crate::language::{ArgumentParseSpec, CmdEntryFlags, CommandId, CommandSpec, CommandTargetSpec};

pub static CMD_KILL_SERVER_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::KillServer,
    name: "kill-server",
    description: "Stop the tmux server.",
    alias: None,
    args: ArgumentParseSpec {
        template: "",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::empty(),
};

pub static CMD_LIST_COMMANDS_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ListCommands,
    name: "list-commands",
    description: "List commands or show command syntax.",
    alias: Some("lscm"),
    args: ArgumentParseSpec {
        template: "F:h",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: "[-h] [-F format] [command]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::START_SERVER.union(CmdEntryFlags::AFTER_HOOK),
};

pub static CMD_SERVER_ACCESS_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ServerAccess,
    name: "server-access",
    description: "Manage access to the tmux server.",
    alias: None,
    args: ArgumentParseSpec {
        template: "adglrw",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: "[-adglrw] [-t target-pane] [user|group]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::CLIENT_CAN_FAIL,
};

pub static CMD_SHOW_MESSAGES_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ShowMessages,
    name: "show-messages",
    description: "Show server and client messages.",
    alias: Some("showmsgs"),
    args: ArgumentParseSpec {
        template: "JTt:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "[-JT] [-t target-client]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK
        .union(CmdEntryFlags::CLIENT_T_FLAG)
        .union(CmdEntryFlags::CLIENT_CAN_FAIL),
};

pub static CMD_START_SERVER_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::StartServer,
    name: "start-server",
    description: "Start the tmux server.",
    alias: Some("start"),
    args: ArgumentParseSpec {
        template: "",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::START_SERVER,
};
