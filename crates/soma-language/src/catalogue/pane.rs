use soma_kernel::target::{FindFlags, TargetKind};

use crate::argument_parse_spec::ArgumentParseSpec;
use crate::command_id::CommandId;
use crate::command_spec::{CmdEntryFlags, CommandSpec, CommandTargetSpec};

/// Defines `break-pane` with a source pane and a destination window index that need not exist yet.
pub static CMD_BREAK_PANE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::BreakPane,
    name: "break-pane",
    description: "Move a pane into its own window or make it floating.",
    alias: Some("breakp"),
    args: ArgumentParseSpec {
        template: "abdPF:n:s:t:Wx:X:y:Y:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "[-abdPW] [-F format] [-n window-name] [-s src-pane] [-t dst-window] [-x width] [-y height] [-X x-position] [-Y y-position]",
    source: CommandTargetSpec {
        flag: Some(b's'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::WINDOW_INDEX,
    },
    flags: CmdEntryFlags::empty(),
};

/// Defines `capture-pane` with pane targeting, line ranges and capture/output format flags.
pub static CMD_CAPTURE_PANE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::CapturePane,
    name: "capture-pane",
    description: "Capture pane content.",
    alias: Some("capturep"),
    args: ArgumentParseSpec {
        template: "ab:CeE:FHIJLMNpPqRS:Tt:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "[-aCeFHIJLMNpPqRT] [-b buffer-name] [-E end-line] [-S start-line] [-t target-pane]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

/// Defines `clear-history` as a pane-targeted command with an after hook and no positional arguments.
pub static CMD_CLEAR_HISTORY_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ClearHistory,
    name: "clear-history",
    description: "Clear a pane's history.",
    alias: Some("clearhist"),
    args: ArgumentParseSpec {
        template: "Ht:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "[-H] [-t target-pane]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

/// Defines `join-pane`, defaulting its source to the marked pane and resolving a destination pane.
pub static CMD_JOIN_PANE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::JoinPane,
    name: "join-pane",
    description: "Move a pane into another window.",
    alias: Some("joinp"),
    args: ArgumentParseSpec {
        template: "bdfhvp:l:s:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "[-bdfhv] [-l size] [-s src-pane] [-t dst-pane]",
    source: CommandTargetSpec {
        flag: Some(b's'),
        r#type: TargetKind::Pane,
        flags: FindFlags::DEFAULT_MARKED,
    },
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};

/// Defines `kill-pane` with a target pane and optional filtering of additional panes.
pub static CMD_KILL_PANE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::KillPane,
    name: "kill-pane",
    description: "Destroy one or more panes.",
    alias: Some("killp"),
    args: ArgumentParseSpec {
        template: "af:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "[-a] [-f filter] [-t target-pane]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

/// Defines `last-pane` against a target window rather than a pane identifier.
pub static CMD_LAST_PANE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::LastPane,
    name: "last-pane",
    description: "Select the previously active pane.",
    alias: Some("lastp"),
    args: ArgumentParseSpec {
        template: "det:Z",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "[-deZ] [-t target-window]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};

/// Defines `list-panes` with window targeting, listing scope, filtering and sort options.
pub static CMD_LIST_PANES_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ListPanes,
    name: "list-panes",
    description: "List panes and their state.",
    alias: Some("lsp"),
    args: ArgumentParseSpec {
        template: "aF:f:O:rst:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "[-asr] [-F format] [-f filter] [-O order][-t target-window]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

/// Defines `move-pane` source/destination selection and tiled or floating placement arguments.
pub static CMD_MOVE_PANE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::MovePane,
    name: "move-pane",
    description: "Move a pane or reposition a floating pane.",
    alias: Some("movep"),
    args: ArgumentParseSpec {
        template: "bdD::fhMvl:L::P:R::s:t:U::X:Y:z:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "[-bdfhMv] [-D lines] [-l size] [-L columns] [-P position] [-R columns] [-s src-pane] [-t dst-pane] [-U lines] [-X x-position] [-Y y-position] [-z z-index]",
    source: CommandTargetSpec {
        flag: Some(b's'),
        r#type: TargetKind::Pane,
        flags: FindFlags::DEFAULT_MARKED,
    },
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};

/// Defines `new-pane` with floating-pane geometry and optional shell-command arguments.
pub static CMD_NEW_PANE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::NewPane,
    name: "new-pane",
    description: "Create a floating pane.",
    alias: Some("newp"),
    args: ArgumentParseSpec {
        template: "AbB:Cc:Dde:EfF:hIkl:KLMm:Op:PR:s:S:t:T:vWx:X:y:Y:Z",
        lower: 0,
        upper: u32::MAX,
        cb: None,
    },
    usage: "[-AbCDefhIkKLMOPvWZ] [-B border-lines] [-c start-directory] [-e environment] [-F format] [-l size] [-m message] [-p percentage] [-s style] [-S active-border-style] [-R inactive-border-style] [-T title] [-x width] [-y height] [-X x-position] [-Y y-position] [-t target-pane] [shell-command [argument ...]]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};

/// Defines `pipe-pane` with input/output direction flags and an optional shell command.
pub static CMD_PIPE_PANE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::PipePane,
    name: "pipe-pane",
    description: "Pipe pane input or output to a command.",
    alias: Some("pipep"),
    args: ArgumentParseSpec {
        template: "IOot:",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: "[-IOo] [-t target-pane] [shell-command]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

/// Defines `resize-pane` with directional, absolute-size and zoom controls for a target pane.
pub static CMD_RESIZE_PANE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ResizePane,
    name: "resize-pane",
    description: "Resize or zoom a pane.",
    alias: Some("resizep"),
    args: ArgumentParseSpec {
        template: "D::L::MR::Tt:U::x:y:Z",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: "[-MTZ] [-D lines] [-L columns] [-R columns] [-U lines] [-x width] [-y height] [-t target-pane]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

/// Defines `respawn-pane` with target selection, environment overrides and replacement command arguments.
pub static CMD_RESPAWN_PANE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::RespawnPane,
    name: "respawn-pane",
    description: "Restart a pane's command.",
    alias: Some("respawnp"),
    args: ArgumentParseSpec {
        template: "c:e:Ekt:",
        lower: 0,
        upper: u32::MAX,
        cb: None,
    },
    usage: "[-Ek] [-c start-directory] [-e environment] [-t target-pane] [shell-command [argument ...]]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};

/// Defines `select-pane` targeting and flags for focus, marks, input state, style and title.
pub static CMD_SELECT_PANE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::SelectPane,
    name: "select-pane",
    description: "Select or mark a pane.",
    alias: Some("selectp"),
    args: ArgumentParseSpec {
        template: "DdegLlMmP:RT:t:UZ",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "[-DdeLlMmRUZ] [-T title] [-t target-pane]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};

/// Defines `send-keys` with pane or client targeting, repeat counts and mode-command flags.
pub static CMD_SEND_KEYS_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::SendKeys,
    name: "send-keys",
    description: "Send keys to a pane or client.",
    alias: Some("send"),
    args: ArgumentParseSpec {
        template: "c:FHKlMN:Rt:X",
        lower: 0,
        upper: u32::MAX,
        cb: None,
    },
    usage: "[-FHKlMRX] [-c target-client] [-N repeat-count] [-t target-pane] [key ...]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK
        .union(CmdEntryFlags::CLIENT_C_FLAG)
        .union(CmdEntryFlags::CLIENT_CAN_FAIL)
        .union(CmdEntryFlags::READ_ONLY),
};

/// Defines `send-prefix` with target-pane selection and a flag for the secondary prefix key.
pub static CMD_SEND_PREFIX_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::SendPrefix,
    name: "send-prefix",
    description: "Send the prefix key to a pane.",
    alias: None,
    args: ArgumentParseSpec {
        template: "2t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "[-2] [-t target-pane]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

/// Defines `split-window` around a target pane, with split geometry and optional shell-command arguments.
pub static CMD_SPLIT_WINDOW_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::SplitWindow,
    name: "split-window",
    description: "Create a new pane by splitting a window.",
    alias: Some("splitw"),
    args: ArgumentParseSpec {
        template: "bB:c:de:EfF:hIkl:m:p:PR:s:S:t:T:vWZ",
        lower: 0,
        upper: u32::MAX,
        cb: None,
    },
    usage: "[-bdefhIklPvWZ] [-B border-lines] [-c start-directory] [-e environment] [-F format] [-l size] [-m message] [-p percentage] [-s style] [-S active-border-style] [-R inactive-border-style] [-T title] [-t target-pane] [shell-command [argument ...]]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};

/// Defines `swap-pane` with source/destination panes and the marked pane as the default source.
pub static CMD_SWAP_PANE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::SwapPane,
    name: "swap-pane",
    description: "Swap two panes.",
    alias: Some("swapp"),
    args: ArgumentParseSpec {
        template: "dDs:t:UZ",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "[-dDUZ] [-s src-pane] [-t dst-pane]",
    source: CommandTargetSpec {
        flag: Some(b's'),
        r#type: TargetKind::Pane,
        flags: FindFlags::DEFAULT_MARKED,
    },
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};
