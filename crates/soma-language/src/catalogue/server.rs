use crate::argument_parse_spec::ArgumentParseSpec;
use crate::command_id::CommandId;
use crate::command_spec::{CmdEntryFlags, CommandSpec, CommandTargetSpec};

/// Defines the argument-free `kill-server` command without requesting server startup.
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

/// Defines `list-commands` with optional command-name filtering and permission to start the server.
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

/// Defines `server-access` permission flags and an optional user or group selector.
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

/// Defines `show-messages` diagnostic selectors, allowing the target client to be absent.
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

/// Defines the argument-free `start-server` command whose entry flag requests server startup.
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
