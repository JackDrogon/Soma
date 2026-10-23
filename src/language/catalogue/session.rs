use super::usage::CMD_TARGET_SESSION_USAGE;
use crate::kernel::target::{FindFlags, TargetKind};
use crate::language::{ArgumentParseSpec, CmdEntryFlags, CommandId, CommandSpec, CommandTargetSpec};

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
