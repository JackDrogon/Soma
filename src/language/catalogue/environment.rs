use crate::kernel::target::{FindFlags, TargetKind};
use crate::language::{ArgumentParseSpec, CmdEntryFlags, CommandId, CommandSpec, CommandTargetSpec};

pub static CMD_SET_ENVIRONMENT_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::SetEnvironment,
    name: "set-environment",
    description: "Set or remove an environment variable.",
    alias: Some("setenv"),
    args: ArgumentParseSpec {
        template: "Fhgrt:u",
        lower: 1,
        upper: 2,
        cb: None,
    },
    usage: "[-Fhgru] [-t target-session] variable [value]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

pub static CMD_SHOW_ENVIRONMENT_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ShowEnvironment,
    name: "show-environment",
    description: "Show environment variables.",
    alias: Some("showenv"),
    args: ArgumentParseSpec {
        template: "hgst:",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: "[-hgs] [-t target-session] [variable]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};
