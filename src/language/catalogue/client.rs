use super::usage::{CMD_TARGET_CLIENT_USAGE, CMD_TARGET_SESSION_USAGE};
use crate::kernel::target::{FindFlags, TargetKind};
use crate::language::{ArgumentParseSpec, CmdEntryFlags, CommandId, CommandSpec, CommandTargetSpec};

pub static CMD_DETACH_CLIENT_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::DetachClient,
    name: "detach-client",
    description: "Detach one or more clients.",
    alias: Some("detach"),
    args: ArgumentParseSpec {
        template: "aE:s:t:P",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "[-aP] [-E shell-command] [-s target-session] [-t target-client]",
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
    name: "list-clients",
    description: "List connected clients.",
    alias: Some("lsc"),
    args: ArgumentParseSpec {
        template: "F:f:O:rt:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "[-F format] [-f filter] [-O order][-t target-session]",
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
    name: "lock-client",
    description: "Lock a client.",
    alias: Some("lockc"),
    args: ArgumentParseSpec {
        template: "t:",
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
    name: "lock-server",
    description: "Lock every client.",
    alias: Some("lock"),
    args: ArgumentParseSpec {
        template: "",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
};

pub static CMD_LOCK_SESSION_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::LockSession,
    name: "lock-session",
    description: "Lock every client attached to a session.",
    alias: Some("locks"),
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
    flags: CmdEntryFlags::AFTER_HOOK,
};

pub static CMD_REFRESH_CLIENT_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::RefreshClient,
    name: "refresh-client",
    description: "Refresh or resize a client.",
    alias: Some("refresh"),
    args: ArgumentParseSpec {
        template: "A:B:cC:Df:r:F:lLRSt:U",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: "[-cDlLRSU] [-A pane:state] [-B name:what:format] [-C XxY] [-f flags] [-r pane:report] [-t target-client] [adjustment]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK.union(CmdEntryFlags::CLIENT_T_FLAG),
};

pub static CMD_SUSPEND_CLIENT_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::SuspendClient,
    name: "suspend-client",
    description: "Suspend a client.",
    alias: Some("suspendc"),
    args: ArgumentParseSpec {
        template: "t:",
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
    name: "switch-client",
    description: "Switch a client to another session.",
    alias: Some("switchc"),
    args: ArgumentParseSpec {
        template: "c:EFlnO:pt:rT:Z",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "[-ElnprZ] [-c target-client] [-t target-session] [-T key-table] [-O order]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::READ_ONLY.union(CmdEntryFlags::CLIENT_C_FLAG),
};
