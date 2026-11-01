use soma_kernel::target::{FindFlags, TargetKind};

use super::usage::CMD_TARGET_SESSION_USAGE;
use crate::argument_parse_spec::ArgumentParseSpec;
use crate::command_id::CommandId;
use crate::command_spec::{CmdEntryFlags, CommandSpec, CommandTargetSpec};

/// Defines `attach-session` attachment flags; the handler resolves its session rather than the queue.
pub static CMD_ATTACH_SESSION_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::AttachSession,
    name: "attach-session",
    description: "Attach to an existing session.",
    alias: Some("attach"),
    args: ArgumentParseSpec {
        template: "c:dEf:rt:x",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "[-dErx] [-c working-directory] [-f flags] [-t target-session]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::START_SERVER.union(CmdEntryFlags::READ_ONLY),
};

/// Defines `has-session` as a session-target lookup with no positional arguments or server-start flag.
pub static CMD_HAS_SESSION_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::HasSession,
    name: "has-session",
    description: "Check whether a session exists.",
    alias: Some("has"),
    args: ArgumentParseSpec {
        template: "t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: CMD_TARGET_SESSION_USAGE,
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};

/// Defines `kill-session` with session targeting and flags for grouped or filtered selection.
pub static CMD_KILL_SESSION_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::KillSession,
    name: "kill-session",
    description: "Destroy one or more sessions.",
    alias: None,
    args: ArgumentParseSpec {
        template: "aCgf:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "[-aCg] [-f filter] [-t target-session]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};

/// Defines `list-sessions` formatting, filtering and ordering without requiring a current target.
pub static CMD_LIST_SESSIONS_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ListSessions,
    name: "list-sessions",
    description: "List sessions and their state.",
    alias: Some("ls"),
    args: ArgumentParseSpec {
        template: "F:f:O:r",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "[-r] [-F format] [-f filter] [-O order]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
};

/// Defines `new-session` startup, attachment and shell-command arguments, allowing an absent target session.
pub static CMD_NEW_SESSION_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::NewSession,
    name: "new-session",
    description: "Create a new session.",
    alias: Some("new"),
    args: ArgumentParseSpec {
        template: "Ac:dDe:EF:f:n:Ps:t:x:Xy:",
        lower: 0,
        upper: u32::MAX,
        cb: None,
    },
    usage: "[-AdDEPX] [-c start-directory] [-e environment] [-F format] [-f flags] [-n window-name] [-s session-name] [-t target-session] [-x width] [-y height] [shell-command [argument ...]]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::START_SERVER,
};

/// Defines `rename-session` with a resolved session and exactly one new name.
pub static CMD_RENAME_SESSION_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::RenameSession,
    name: "rename-session",
    description: "Rename a session.",
    alias: Some("rename"),
    args: ArgumentParseSpec {
        template: "t:",
        lower: 1,
        upper: 1,
        cb: None,
    },
    usage: "[-t target-session] new-name",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};
