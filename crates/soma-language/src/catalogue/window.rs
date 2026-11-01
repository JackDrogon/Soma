use soma_kernel::target::{FindFlags, TargetKind};

use super::usage::{CMD_TARGET_SESSION_USAGE, CMD_TARGET_WINDOW_USAGE};
use crate::argument_parse_spec::ArgumentParseSpec;
use crate::command_id::CommandId;
use crate::command_spec::{CmdEntryFlags, CommandSpec, CommandTargetSpec};

/// Defines `find-window` with a target pane for presenting results and one search string.
pub static CMD_FIND_WINDOW_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::FindWindow,
    name: "find-window",
    description: "Find windows by content or name.",
    alias: Some("findw"),
    args: ArgumentParseSpec {
        template: "CiNrt:TZ",
        lower: 1,
        upper: 1,
        cb: None,
    },
    usage: "[-CiNrTZ] [-t target-pane] match-string",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};

/// Defines `kill-window` with a target window and optional filtering of additional windows.
pub static CMD_KILL_WINDOW_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::KillWindow,
    name: "kill-window",
    description: "Destroy one or more windows.",
    alias: Some("killw"),
    args: ArgumentParseSpec {
        template: "af:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "[-a] [-f filter] [-t target-window]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};

/// Defines `last-window` against a session whose previously active window will be selected.
pub static CMD_LAST_WINDOW_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::LastWindow,
    name: "last-window",
    description: "Select the previously active window.",
    alias: Some("last"),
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
    flags: CmdEntryFlags::empty(),
};

/// Defines `link-window` with a resolved source window and handler-managed destination indexing.
pub static CMD_LINK_WINDOW_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::LinkWindow,
    name: "link-window",
    description: "Link a window into another session.",
    alias: Some("linkw"),
    args: ArgumentParseSpec {
        template: "abdks:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "[-abdk] [-s src-window] [-t dst-window]",
    source: CommandTargetSpec {
        flag: Some(b's'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::empty(),
};

/// Defines `list-windows` with session targeting, listing scope, filtering and sort options.
pub static CMD_LIST_WINDOWS_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ListWindows,
    name: "list-windows",
    description: "List windows and their state.",
    alias: Some("lsw"),
    args: ArgumentParseSpec {
        template: "aF:f:O:rt:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "[-ar] [-F format] [-f filter] [-O order][-t target-session]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

/// Defines `move-window` with a source window and handler-managed destination or renumbering flags.
pub static CMD_MOVE_WINDOW_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::MoveWindow,
    name: "move-window",
    description: "Move a window between sessions.",
    alias: Some("movew"),
    args: ArgumentParseSpec {
        template: "abdkrs:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "[-abdkr] [-s src-window] [-t dst-window]",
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
    name: "new-window",
    description: "Create a window.",
    alias: Some("neww"),
    args: ArgumentParseSpec {
        template: "abc:de:EF:kn:PSt:",
        lower: 0,
        upper: u32::MAX,
        cb: None,
    },
    usage: "[-abdEkPS] [-c start-directory] [-e environment] [-F format] [-n window-name] [-t target-window] [shell-command [argument ...]]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::WINDOW_INDEX,
    },
    flags: CmdEntryFlags::empty(),
};

/// Defines `next-layout` as a window-targeted command that advances the preset layout cycle.
pub static CMD_NEXT_LAYOUT_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::NextLayout,
    name: "next-layout",
    description: "Select the next layout.",
    alias: Some("nextl"),
    args: ArgumentParseSpec {
        template: "t:",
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

/// Defines `next-window` with session targeting and optional restriction to windows with alerts.
pub static CMD_NEXT_WINDOW_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::NextWindow,
    name: "next-window",
    description: "Select the next window.",
    alias: Some("next"),
    args: ArgumentParseSpec {
        template: "at:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "[-a] [-t target-session]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};

/// Defines `previous-layout` as a window-targeted command that reverses the preset layout cycle.
pub static CMD_PREVIOUS_LAYOUT_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::PreviousLayout,
    name: "previous-layout",
    description: "Select the previous layout.",
    alias: Some("prevl"),
    args: ArgumentParseSpec {
        template: "t:",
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

/// Defines `previous-window` with session targeting and optional restriction to windows with alerts.
pub static CMD_PREVIOUS_WINDOW_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::PreviousWindow,
    name: "previous-window",
    description: "Select the previous window.",
    alias: Some("prev"),
    args: ArgumentParseSpec {
        template: "at:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "[-a] [-t target-session]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};

/// Defines `rename-window` with a resolved window and exactly one new name.
pub static CMD_RENAME_WINDOW_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::RenameWindow,
    name: "rename-window",
    description: "Rename a window.",
    alias: Some("renamew"),
    args: ArgumentParseSpec {
        template: "t:",
        lower: 1,
        upper: 1,
        cb: None,
    },
    usage: "[-t target-window] new-name",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

/// Defines `resize-window` with directional adjustments or explicit dimensions for a target window.
pub static CMD_RESIZE_WINDOW_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ResizeWindow,
    name: "resize-window",
    description: "Resize a window.",
    alias: Some("resizew"),
    args: ArgumentParseSpec {
        template: "aADLRt:Ux:y:",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: "[-aADLRU] [-x width] [-y height] [-t target-window] [adjustment]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

/// Defines `respawn-window` with window targeting, environment overrides and replacement command arguments.
pub static CMD_RESPAWN_WINDOW_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::RespawnWindow,
    name: "respawn-window",
    description: "Restart every pane in a window.",
    alias: Some("respawnw"),
    args: ArgumentParseSpec {
        template: "c:e:Ekt:",
        lower: 0,
        upper: u32::MAX,
        cb: None,
    },
    usage: "[-Ek] [-c start-directory] [-e environment] [-t target-window] [shell-command [argument ...]]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};

/// Defines `rotate-window` with target selection, rotation direction and zoom preservation flags.
pub static CMD_ROTATE_WINDOW_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::RotateWindow,
    name: "rotate-window",
    description: "Rotate panes in a window.",
    alias: Some("rotatew"),
    args: ArgumentParseSpec {
        template: "Dt:UZ",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "[-DUZ] [-t target-window]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};

/// Defines `select-layout` with a target pane and an optional preset name or serialized layout.
pub static CMD_SELECT_LAYOUT_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::SelectLayout,
    name: "select-layout",
    description: "Choose or apply a layout.",
    alias: Some("selectl"),
    args: ArgumentParseSpec {
        template: "Enopt:",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: "[-Enop] [-t target-pane] [layout-name]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

/// Defines `select-window` with a window target and flags for relative or last-window selection.
pub static CMD_SELECT_WINDOW_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::SelectWindow,
    name: "select-window",
    description: "Select a window.",
    alias: Some("selectw"),
    args: ArgumentParseSpec {
        template: "lnpTt:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "[-lnpT] [-t target-window]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};

/// Defines `swap-window` with source/destination windows and the marked window as the default source.
pub static CMD_SWAP_WINDOW_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::SwapWindow,
    name: "swap-window",
    description: "Swap two windows.",
    alias: Some("swapw"),
    args: ArgumentParseSpec {
        template: "ds:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "[-d] [-s src-window] [-t dst-window]",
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

/// Defines `unlink-window` with a target link and permission to remove a window's final link via `-k`.
pub static CMD_UNLINK_WINDOW_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::UnlinkWindow,
    name: "unlink-window",
    description: "Unlink a window from a session.",
    alias: Some("unlinkw"),
    args: ArgumentParseSpec {
        template: "kt:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "[-k] [-t target-window]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};
