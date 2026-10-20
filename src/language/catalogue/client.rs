use super::usage::{CMD_TARGET_CLIENT_USAGE, CMD_TARGET_SESSION_USAGE};
use crate::kernel::target::{FindFlags, TargetKind};
use crate::language::{ArgumentParseSpec, CmdEntryFlags, CommandId, CommandSpec, CommandTargetSpec};

pub static CMD_DETACH_CLIENT_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::DetachClient,
    name: c"detach-client",
    description: c"Detach one or more clients.",
    alias: Some(c"detach"),
    args: ArgumentParseSpec {
        template: c"aE:s:t:P",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-aP] [-E shell-command] [-s target-session] [-t target-client]",
    source: CommandTargetSpec {
        flag: Some(b's'),
        r#type: TargetKind::Session,
        flags: FindFlags::CAN_FAIL,
    },
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::READ_ONLY.union(CmdEntryFlags::CLIENT_T_FLAG),
};

pub static CMD_LIST_CLIENTS_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ListClients,
    name: c"list-clients",
    description: c"List connected clients.",
    alias: Some(c"lsc"),
    args: ArgumentParseSpec {
        template: c"F:f:O:rt:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-F format] [-f filter] [-O order][-t target-session]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::READ_ONLY.union(CmdEntryFlags::AFTER_HOOK),
};

pub static CMD_LOCK_CLIENT_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::LockClient,
    name: c"lock-client",
    description: c"Lock a client.",
    alias: Some(c"lockc"),
    args: ArgumentParseSpec {
        template: c"t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: CMD_TARGET_CLIENT_USAGE,
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK.union(CmdEntryFlags::CLIENT_T_FLAG),
};

pub static CMD_LOCK_SERVER_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::LockServer,
    name: c"lock-server",
    description: c"Lock every client.",
    alias: Some(c"lock"),
    args: ArgumentParseSpec {
        template: c"",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
};

pub static CMD_LOCK_SESSION_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::LockSession,
    name: c"lock-session",
    description: c"Lock every client attached to a session.",
    alias: Some(c"locks"),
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
    flags: CmdEntryFlags::AFTER_HOOK,
};

pub static CMD_REFRESH_CLIENT_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::RefreshClient,
    name: c"refresh-client",
    description: c"Refresh or resize a client.",
    alias: Some(c"refresh"),
    args: ArgumentParseSpec {
        template: c"A:B:cC:Df:r:F:lLRSt:U",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-cDlLRSU] [-A pane:state] [-B name:what:format] [-C XxY] [-f flags] [-r pane:report] [-t target-client] [adjustment]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK.union(CmdEntryFlags::CLIENT_T_FLAG),
};

pub static CMD_SUSPEND_CLIENT_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::SuspendClient,
    name: c"suspend-client",
    description: c"Suspend a client.",
    alias: Some(c"suspendc"),
    args: ArgumentParseSpec {
        template: c"t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: CMD_TARGET_CLIENT_USAGE,
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::CLIENT_T_FLAG,
};

pub static CMD_SWITCH_CLIENT_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::SwitchClient,
    name: c"switch-client",
    description: c"Switch a client to another session.",
    alias: Some(c"switchc"),
    args: ArgumentParseSpec {
        template: c"c:EFlnO:pt:rT:Z",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-ElnprZ] [-c target-client] [-t target-session] [-T key-table] [-O order]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::READ_ONLY.union(CmdEntryFlags::CLIENT_C_FLAG),
};
