use super::argument_rules::commands_or_string;
use crate::argument_parse_spec::ArgumentParseSpec;
use crate::command_id::CommandId;
use crate::command_spec::{CmdEntryFlags, CommandSpec, CommandTargetSpec};

pub(crate) static CMD_BIND_KEY_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::BindKey,
    name: "bind-key",
    description: "Bind a key to one or more commands.",
    alias: Some("bind"),
    args: ArgumentParseSpec {
        template: "nrN:T:",
        lower: 1,
        upper: u32::MAX,
        cb: Some(commands_or_string),
    },
    usage: "[-nr] [-T key-table] [-N note] key [command [argument ...]]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
};

/// The `list-keys` grammar for formatted or ordered binding listings, permitted to start a server.
pub static CMD_LIST_KEYS_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ListKeys,
    name: "list-keys",
    description: "List key bindings.",
    alias: Some("lsk"),
    args: ArgumentParseSpec {
        template: "1aF:NO:P:rT:",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: "[-1aNr] [-F format] [-O order] [-P prefix-string][-T key-table] [key]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::START_SERVER.union(CmdEntryFlags::AFTER_HOOK),
};

pub(crate) static CMD_UNBIND_KEY_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::UnbindKey,
    name: "unbind-key",
    description: "Remove key bindings.",
    alias: Some("unbind"),
    args: ArgumentParseSpec {
        template: "anqT:",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: "[-anq] [-T key-table] key",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
};
