use soma_kernel::target::{FindFlags, TargetKind};

use super::argument_rules::commands_or_string;
use super::usage::CMD_TARGET_PANE_USAGE;
use crate::argument_parse_spec::ArgumentParseSpec;
use crate::command_id::CommandId;
use crate::command_spec::{CmdEntryFlags, CommandSpec, CommandTargetSpec};

/// Defines `choose-buffer` with a target pane and an optional command block or string template.
pub static CMD_CHOOSE_BUFFER_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ChooseBuffer,
    name: "choose-buffer",
    description: "Choose a paste buffer interactively.",
    alias: None,
    args: ArgumentParseSpec {
        template: "F:f:K:kNO:rt:yZ",
        lower: 0,
        upper: 1,
        cb: Some(commands_or_string),
    },
    usage: "[-kNrZ] [-F format] [-f filter] [-K key-format] [-O sort-order] [-t target-pane] [template]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};

/// Defines `choose-client` with chooser formatting, filtering and an optional selection command.
pub static CMD_CHOOSE_CLIENT_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ChooseClient,
    name: "choose-client",
    description: "Choose a client interactively.",
    alias: None,
    args: ArgumentParseSpec {
        template: "F:f:hiK:kNO:rt:yZ",
        lower: 0,
        upper: 1,
        cb: Some(commands_or_string),
    },
    usage: "[-hikNrZ] [-F format] [-f filter] [-K key-format] [-O sort-order] [-t target-pane] [template]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};

/// Defines `choose-tree` with session/window filtering and an optional selection command.
pub static CMD_CHOOSE_TREE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ChooseTree,
    name: "choose-tree",
    description: "Browse sessions and windows interactively.",
    alias: None,
    args: ArgumentParseSpec {
        template: "F:f:GhK:kNO:rst:wyZ",
        lower: 0,
        upper: 1,
        cb: Some(commands_or_string),
    },
    usage: "[-GhkNrswZ] [-F format] [-f filter] [-K key-format] [-O sort-order] [-t target-pane] [template]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};

/// Defines `clock-mode` as a pane-targeted command with an after hook and no positional arguments.
pub static CMD_CLOCK_MODE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ClockMode,
    name: "clock-mode",
    description: "Show a large clock in a pane.",
    alias: None,
    args: ArgumentParseSpec {
        template: "t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: CMD_TARGET_PANE_USAGE,
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

/// Defines `copy-mode` with separate source and target panes, permitted for read-only clients.
pub static CMD_COPY_MODE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::CopyMode,
    name: "copy-mode",
    description: "Enter copy mode.",
    alias: None,
    args: ArgumentParseSpec {
        template: "dekHMqSs:t:u",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "[-dekHMqSu] [-s src-pane] [-t target-pane]",
    source: CommandTargetSpec {
        flag: Some(b's'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK.union(CmdEntryFlags::READ_ONLY),
};

/// Defines `customize-mode` with pane targeting and display filters, without a command template.
pub static CMD_CUSTOMIZE_MODE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::CustomizeMode,
    name: "customize-mode",
    description: "Browse and edit options and key bindings.",
    alias: None,
    args: ArgumentParseSpec {
        template: "F:f:kNt:yZ",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "[-kNZ] [-F format] [-f filter] [-t target-pane]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};

/// Defines `display-panes` with a source window, target pane and optional selection command.
pub static CMD_DISPLAY_PANES_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::DisplayPanes,
    name: "display-panes",
    description: "Display pane numbers.",
    alias: Some("displayp"),
    args: ArgumentParseSpec {
        template: "d:kNs:t:Z",
        lower: 0,
        upper: 1,
        cb: Some(commands_or_string),
    },
    usage: "[-kNZ] [-d duration] [-s source-window] [-t target-pane] [template]",
    source: CommandTargetSpec {
        flag: Some(b's'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

/// Defines `switch-mode` with pane targeting and an optional command block or string.
pub static CMD_SWITCH_MODE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::SwitchMode,
    name: "switch-mode",
    description: "Switch the active pane mode.",
    alias: None,
    args: ArgumentParseSpec {
        template: "F:kO:rst:wZ",
        lower: 0,
        upper: 1,
        cb: Some(commands_or_string),
    },
    usage: "[-krsZw] [-F format] [-O sort-order] [-t target-pane] [command]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};
