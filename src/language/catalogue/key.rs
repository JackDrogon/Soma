use super::argument_rules::commands_or_string;
use crate::language::{ArgumentParseSpec, CmdEntryFlags, CommandId, CommandSpec, CommandTargetSpec};

pub static CMD_BIND_KEY_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::BindKey,
    name: c"bind-key",
    description: c"Bind a key to one or more commands.",
    alias: Some(c"bind"),
    args: ArgumentParseSpec {
        template: c"nrN:T:",
        lower: 1,
        upper: u32::MAX,
        cb: Some(commands_or_string),
    },
    usage: c"[-nr] [-T key-table] [-N note] key [command [argument ...]]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
};

pub static CMD_LIST_KEYS_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ListKeys,
    name: c"list-keys",
    description: c"List key bindings.",
    alias: Some(c"lsk"),
    args: ArgumentParseSpec {
        template: c"1aF:NO:P:rT:",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-1aNr] [-F format] [-O order] [-P prefix-string][-T key-table] [key]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::START_SERVER.union(CmdEntryFlags::AFTER_HOOK),
};

pub static CMD_UNBIND_KEY_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::UnbindKey,
    name: c"unbind-key",
    description: c"Remove key bindings.",
    alias: Some(c"unbind"),
    args: ArgumentParseSpec {
        template: c"anqT:",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-anq] [-T key-table] key",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
};
