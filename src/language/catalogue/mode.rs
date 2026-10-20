use super::argument_rules::commands_or_string;
use super::usage::CMD_TARGET_PANE_USAGE;
use crate::kernel::target::{FindFlags, TargetKind};
use crate::language::{ArgumentParseSpec, CmdEntryFlags, CommandId, CommandSpec, CommandTargetSpec};

pub static CMD_CHOOSE_BUFFER_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ChooseBuffer,
    name: c"choose-buffer",
    description: c"Choose a paste buffer interactively.",
    alias: None,
    args: ArgumentParseSpec {
        template: c"F:f:K:kNO:rt:yZ",
        lower: 0,
        upper: 1,
        cb: Some(commands_or_string),
    },
    usage: c"[-kNrZ] [-F format] [-f filter] [-K key-format] [-O sort-order] [-t target-pane] [template]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};

pub static CMD_CHOOSE_CLIENT_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ChooseClient,
    name: c"choose-client",
    description: c"Choose a client interactively.",
    alias: None,
    args: ArgumentParseSpec {
        template: c"F:f:hiK:kNO:rt:yZ",
        lower: 0,
        upper: 1,
        cb: Some(commands_or_string),
    },
    usage: c"[-hikNrZ] [-F format] [-f filter] [-K key-format] [-O sort-order] [-t target-pane] [template]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};

pub static CMD_CHOOSE_TREE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ChooseTree,
    name: c"choose-tree",
    description: c"Browse sessions and windows interactively.",
    alias: None,
    args: ArgumentParseSpec {
        template: c"F:f:GhK:kNO:rst:wyZ",
        lower: 0,
        upper: 1,
        cb: Some(commands_or_string),
    },
    usage: c"[-GhkNrswZ] [-F format] [-f filter] [-K key-format] [-O sort-order] [-t target-pane] [template]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};

pub static CMD_CLOCK_MODE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ClockMode,
    name: c"clock-mode",
    description: c"Show a large clock in a pane.",
    alias: None,
    args: ArgumentParseSpec {
        template: c"t:",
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

pub static CMD_COPY_MODE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::CopyMode,
    name: c"copy-mode",
    description: c"Enter copy mode.",
    alias: None,
    args: ArgumentParseSpec {
        template: c"dekHMqSs:t:u",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-dekHMqSu] [-s src-pane] [-t target-pane]",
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

pub static CMD_CUSTOMIZE_MODE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::CustomizeMode,
    name: c"customize-mode",
    description: c"Browse and edit options and key bindings.",
    alias: None,
    args: ArgumentParseSpec {
        template: c"F:f:kNt:yZ",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-kNZ] [-F format] [-f filter] [-t target-pane]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};

pub static CMD_DISPLAY_PANES_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::DisplayPanes,
    name: c"display-panes",
    description: c"Display pane numbers.",
    alias: Some(c"displayp"),
    args: ArgumentParseSpec {
        template: c"d:kNs:t:Z",
        lower: 0,
        upper: 1,
        cb: Some(commands_or_string),
    },
    usage: c"[-kNZ] [-d duration] [-s source-window] [-t target-pane] [template]",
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

pub static CMD_SWITCH_MODE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::SwitchMode,
    name: c"switch-mode",
    description: c"Switch the active pane mode.",
    alias: None,
    args: ArgumentParseSpec {
        template: c"F:kO:rst:wZ",
        lower: 0,
        upper: 1,
        cb: Some(commands_or_string),
    },
    usage: c"[-krsZw] [-F format] [-O sort-order] [-t target-pane] [command]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};
