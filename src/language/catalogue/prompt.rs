use super::argument_rules::commands_or_string;
use crate::language::{ArgumentParseSpec, CmdEntryFlags, CommandId, CommandSpec, CommandTargetSpec};

pub static CMD_CLEAR_PROMPT_HISTORY_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ClearPromptHistory,
    name: c"clear-prompt-history",
    description: c"Clear interactive prompt history.",
    alias: Some(c"clearphist"),
    args: ArgumentParseSpec {
        template: c"T:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-T prompt-type]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
};

pub static CMD_COMMAND_PROMPT_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::CommandPrompt,
    name: c"command-prompt",
    description: c"Open an interactive command prompt.",
    alias: None,
    args: ArgumentParseSpec {
        template: c"1CbeFiklI:NPp:t:T:",
        lower: 0,
        upper: 1,
        cb: Some(commands_or_string),
    },
    usage: c"[-1CbeFiklNP] [-I inputs] [-p prompts] [-t target-client] [-T prompt-type] [template]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::CLIENT_T_FLAG,
};

pub static CMD_CONFIRM_BEFORE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ConfirmBefore,
    name: c"confirm-before",
    description: c"Ask for confirmation before a command.",
    alias: Some(c"confirm"),
    args: ArgumentParseSpec {
        template: c"bc:p:t:y",
        lower: 1,
        upper: 1,
        cb: Some(commands_or_string),
    },
    usage: c"[-by] [-c confirm-key] [-p prompt] [-t target-client] command",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::CLIENT_T_FLAG,
};

pub static CMD_SHOW_PROMPT_HISTORY_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ShowPromptHistory,
    name: c"show-prompt-history",
    description: c"Show interactive prompt history.",
    alias: Some(c"showphist"),
    args: ArgumentParseSpec {
        template: c"T:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-T prompt-type]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
};
