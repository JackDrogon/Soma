use super::usage::{CMD_TARGET_SESSION_USAGE, CMD_TARGET_WINDOW_USAGE};
use crate::kernel::target::{FindFlags, TargetKind};
use crate::language::{ArgumentParseSpec, CmdEntryFlags, CommandId, CommandSpec, CommandTargetSpec};

pub static CMD_FIND_WINDOW_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::FindWindow,
    name: c"find-window",
    description: c"Find windows by content or name.",
    alias: Some(c"findw"),
    args: ArgumentParseSpec {
        template: c"CiNrt:TZ",
        lower: 1,
        upper: 1,
        cb: None,
    },
    usage: c"[-CiNrTZ] [-t target-pane] match-string",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};

pub static CMD_KILL_WINDOW_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::KillWindow,
    name: c"kill-window",
    description: c"Destroy one or more windows.",
    alias: Some(c"killw"),
    args: ArgumentParseSpec {
        template: c"af:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-a] [-f filter] [-t target-window]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};

pub static CMD_LAST_WINDOW_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::LastWindow,
    name: c"last-window",
    description: c"Select the previously active window.",
    alias: Some(c"last"),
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
    flags: CmdEntryFlags::empty(),
};

pub static CMD_LINK_WINDOW_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::LinkWindow,
    name: c"link-window",
    description: c"Link a window into another session.",
    alias: Some(c"linkw"),
    args: ArgumentParseSpec {
        template: c"abdks:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-abdk] [-s src-window] [-t dst-window]",
    source: CommandTargetSpec {
        flag: Some(b's'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::empty(),
};

pub static CMD_LIST_WINDOWS_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ListWindows,
    name: c"list-windows",
    description: c"List windows and their state.",
    alias: Some(c"lsw"),
    args: ArgumentParseSpec {
        template: c"aF:f:O:rt:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-ar] [-F format] [-f filter] [-O order][-t target-session]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

pub static CMD_MOVE_WINDOW_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::MoveWindow,
    name: c"move-window",
    description: c"Move a window between sessions.",
    alias: Some(c"movew"),
    args: ArgumentParseSpec {
        template: c"abdkrs:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-abdkr] [-s src-window] [-t dst-window]",
    source: CommandTargetSpec {
        flag: Some(b's'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::empty(),
};

/// Registration and target-index resolution policy for tmux's `new-window` / `neww` command.
pub static CMD_NEW_WINDOW_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::NewWindow,
    name: c"new-window",
    description: c"Create a window.",
    alias: Some(c"neww"),
    args: ArgumentParseSpec {
        template: c"abc:de:EF:kn:PSt:",
        lower: 0,
        upper: u32::MAX,
        cb: None,
    },
    usage: c"[-abdEkPS] [-c start-directory] [-e environment] [-F format] [-n window-name] [-t target-window] [shell-command [argument ...]]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::WINDOW_INDEX,
    },
    flags: CmdEntryFlags::empty(),
};

pub static CMD_NEXT_LAYOUT_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::NextLayout,
    name: c"next-layout",
    description: c"Select the next layout.",
    alias: Some(c"nextl"),
    args: ArgumentParseSpec {
        template: c"t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: CMD_TARGET_WINDOW_USAGE,
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

pub static CMD_NEXT_WINDOW_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::NextWindow,
    name: c"next-window",
    description: c"Select the next window.",
    alias: Some(c"next"),
    args: ArgumentParseSpec {
        template: c"at:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-a] [-t target-session]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};

pub static CMD_PREVIOUS_LAYOUT_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::PreviousLayout,
    name: c"previous-layout",
    description: c"Select the previous layout.",
    alias: Some(c"prevl"),
    args: ArgumentParseSpec {
        template: c"t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: CMD_TARGET_WINDOW_USAGE,
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

pub static CMD_PREVIOUS_WINDOW_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::PreviousWindow,
    name: c"previous-window",
    description: c"Select the previous window.",
    alias: Some(c"prev"),
    args: ArgumentParseSpec {
        template: c"at:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-a] [-t target-session]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};

pub static CMD_RENAME_WINDOW_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::RenameWindow,
    name: c"rename-window",
    description: c"Rename a window.",
    alias: Some(c"renamew"),
    args: ArgumentParseSpec {
        template: c"t:",
        lower: 1,
        upper: 1,
        cb: None,
    },
    usage: c"[-t target-window] new-name",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

pub static CMD_RESIZE_WINDOW_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ResizeWindow,
    name: c"resize-window",
    description: c"Resize a window.",
    alias: Some(c"resizew"),
    args: ArgumentParseSpec {
        template: c"aADLRt:Ux:y:",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-aADLRU] [-x width] [-y height] [-t target-window] [adjustment]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

pub static CMD_RESPAWN_WINDOW_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::RespawnWindow,
    name: c"respawn-window",
    description: c"Restart every pane in a window.",
    alias: Some(c"respawnw"),
    args: ArgumentParseSpec {
        template: c"c:e:Ekt:",
        lower: 0,
        upper: u32::MAX,
        cb: None,
    },
    usage: c"[-Ek] [-c start-directory] [-e environment] [-t target-window] [shell-command [argument ...]]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};

pub static CMD_ROTATE_WINDOW_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::RotateWindow,
    name: c"rotate-window",
    description: c"Rotate panes in a window.",
    alias: Some(c"rotatew"),
    args: ArgumentParseSpec {
        template: c"Dt:UZ",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-DUZ] [-t target-window]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};

pub static CMD_SELECT_LAYOUT_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::SelectLayout,
    name: c"select-layout",
    description: c"Choose or apply a layout.",
    alias: Some(c"selectl"),
    args: ArgumentParseSpec {
        template: c"Enopt:",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-Enop] [-t target-pane] [layout-name]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

pub static CMD_SELECT_WINDOW_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::SelectWindow,
    name: c"select-window",
    description: c"Select a window.",
    alias: Some(c"selectw"),
    args: ArgumentParseSpec {
        template: c"lnpTt:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-lnpT] [-t target-window]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};

pub static CMD_SWAP_WINDOW_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::SwapWindow,
    name: c"swap-window",
    description: c"Swap two windows.",
    alias: Some(c"swapw"),
    args: ArgumentParseSpec {
        template: c"ds:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-d] [-s src-window] [-t dst-window]",
    source: CommandTargetSpec {
        flag: Some(b's'),
        r#type: TargetKind::Window,
        flags: FindFlags::DEFAULT_MARKED,
    },
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

pub static CMD_UNLINK_WINDOW_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::UnlinkWindow,
    name: c"unlink-window",
    description: c"Unlink a window from a session.",
    alias: Some(c"unlinkw"),
    args: ArgumentParseSpec {
        template: c"kt:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-k] [-t target-window]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};
