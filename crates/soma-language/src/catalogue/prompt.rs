use super::argument_rules::commands_or_string;
use crate::argument_parse_spec::ArgumentParseSpec;
use crate::command_id::CommandId;
use crate::command_spec::{CmdEntryFlags, CommandSpec, CommandTargetSpec};

/// Defines `clear-prompt-history` with an optional prompt-type filter and no target lookup.
pub static CMD_CLEAR_PROMPT_HISTORY_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ClearPromptHistory,
    name: "clear-prompt-history",
    description: "Clear interactive prompt history.",
    alias: Some("clearphist"),
    args: ArgumentParseSpec {
        template: "T:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "[-T prompt-type]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
};

/// Defines `command-prompt` with client targeting, initial inputs and an optional command template.
pub static CMD_COMMAND_PROMPT_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::CommandPrompt,
    name: "command-prompt",
    description: "Open an interactive command prompt.",
    alias: None,
    args: ArgumentParseSpec {
        template: "1CbeFiklI:NPp:t:T:",
        lower: 0,
        upper: 1,
        cb: Some(commands_or_string),
    },
    usage: "[-1CbeFiklNP] [-I inputs] [-p prompts] [-t target-client] [-T prompt-type] [template]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::CLIENT_T_FLAG,
};

/// Defines `confirm-before` with client targeting and exactly one command block or string to confirm.
pub static CMD_CONFIRM_BEFORE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ConfirmBefore,
    name: "confirm-before",
    description: "Ask for confirmation before a command.",
    alias: Some("confirm"),
    args: ArgumentParseSpec {
        template: "bc:p:t:y",
        lower: 1,
        upper: 1,
        cb: Some(commands_or_string),
    },
    usage: "[-by] [-c confirm-key] [-p prompt] [-t target-client] command",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::CLIENT_T_FLAG,
};

/// Defines `show-prompt-history` with an optional prompt-type filter and no target lookup.
pub static CMD_SHOW_PROMPT_HISTORY_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ShowPromptHistory,
    name: "show-prompt-history",
    description: "Show interactive prompt history.",
    alias: Some("showphist"),
    args: ArgumentParseSpec {
        template: "T:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "[-T prompt-type]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
};
