use super::usage::CMD_TARGET_SESSION_USAGE;
use crate::kernel::target::{FindFlags, TargetKind};
use crate::language::{ArgumentParseSpec, CmdEntryFlags, CommandId, CommandSpec, CommandTargetSpec};

pub static CMD_ATTACH_SESSION_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::AttachSession,
    name: c"attach-session",
    description: c"Attach to an existing session.",
    alias: Some(c"attach"),
    args: ArgumentParseSpec {
        template: c"c:dEf:rt:x",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-dErx] [-c working-directory] [-f flags] [-t target-session]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::START_SERVER.union(CmdEntryFlags::READ_ONLY),
};

pub static CMD_HAS_SESSION_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::HasSession,
    name: c"has-session",
    description: c"Check whether a session exists.",
    alias: Some(c"has"),
    args: ArgumentParseSpec {
        template: c"t:",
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
    name: c"kill-session",
    description: c"Destroy one or more sessions.",
    alias: None,
    args: ArgumentParseSpec {
        template: c"aCgf:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-aCg] [-f filter] [-t target-session]",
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
    name: c"list-sessions",
    description: c"List sessions and their state.",
    alias: Some(c"ls"),
    args: ArgumentParseSpec {
        template: c"F:f:O:r",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-r] [-F format] [-f filter] [-O order]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
};

pub static CMD_NEW_SESSION_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::NewSession,
    name: c"new-session",
    description: c"Create a new session.",
    alias: Some(c"new"),
    args: ArgumentParseSpec {
        template: c"Ac:dDe:EF:f:n:Ps:t:x:Xy:",
        lower: 0,
        upper: u32::MAX,
        cb: None,
    },
    usage: c"[-AdDEPX] [-c start-directory] [-e environment] [-F format] [-f flags] [-n window-name] [-s session-name] [-t target-session] [-x width] [-y height] [shell-command [argument ...]]",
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
    name: c"rename-session",
    description: c"Rename a session.",
    alias: Some(c"rename"),
    args: ArgumentParseSpec {
        template: c"t:",
        lower: 1,
        upper: 1,
        cb: None,
    },
    usage: c"[-t target-session] new-name",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};
