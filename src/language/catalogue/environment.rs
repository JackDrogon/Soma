use crate::kernel::target::{FindFlags, TargetKind};
use crate::language::{ArgumentParseSpec, CmdEntryFlags, CommandId, CommandSpec, CommandTargetSpec};

pub static CMD_SET_ENVIRONMENT_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::SetEnvironment,
    name: c"set-environment",
    description: c"Set or remove an environment variable.",
    alias: Some(c"setenv"),
    args: ArgumentParseSpec {
        template: c"Fhgrt:u",
        lower: 1,
        upper: 2,
        cb: None,
    },
    usage: c"[-Fhgru] [-t target-session] variable [value]",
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
    name: c"show-environment",
    description: c"Show environment variables.",
    alias: Some(c"showenv"),
    args: ArgumentParseSpec {
        template: c"hgst:",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-hgs] [-t target-session] [variable]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};
