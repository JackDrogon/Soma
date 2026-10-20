use crate::kernel::target::{FindFlags, TargetKind};
use crate::language::{ArgumentParseSpec, CmdEntryFlags, CommandId, CommandSpec, CommandTargetSpec};

pub static CMD_BREAK_PANE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::BreakPane,
    name: c"break-pane",
    description: c"Move a pane into its own window or make it floating.",
    alias: Some(c"breakp"),
    args: ArgumentParseSpec {
        template: c"abdPF:n:s:t:Wx:X:y:Y:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-abdPW] [-F format] [-n window-name] [-s src-pane] [-t dst-window] [-x width] [-y height] [-X x-position] [-Y y-position]",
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

pub static CMD_CAPTURE_PANE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::CapturePane,
    name: c"capture-pane",
    description: c"Capture pane content.",
    alias: Some(c"capturep"),
    args: ArgumentParseSpec {
        template: c"ab:CeE:FHIJLMNpPqRS:Tt:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-aCeFHIJLMNpPqRT] [-b buffer-name] [-E end-line] [-S start-line] [-t target-pane]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

pub static CMD_CLEAR_HISTORY_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ClearHistory,
    name: c"clear-history",
    description: c"Clear a pane's history.",
    alias: Some(c"clearhist"),
    args: ArgumentParseSpec {
        template: c"Ht:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-H] [-t target-pane]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

pub static CMD_JOIN_PANE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::JoinPane,
    name: c"join-pane",
    description: c"Move a pane into another window.",
    alias: Some(c"joinp"),
    args: ArgumentParseSpec {
        template: c"bdfhvp:l:s:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-bdfhv] [-l size] [-s src-pane] [-t dst-pane]",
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

pub static CMD_KILL_PANE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::KillPane,
    name: c"kill-pane",
    description: c"Destroy one or more panes.",
    alias: Some(c"killp"),
    args: ArgumentParseSpec {
        template: c"af:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-a] [-f filter] [-t target-pane]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

pub static CMD_LAST_PANE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::LastPane,
    name: c"last-pane",
    description: c"Select the previously active pane.",
    alias: Some(c"lastp"),
    args: ArgumentParseSpec {
        template: c"det:Z",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-deZ] [-t target-window]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};

pub static CMD_LIST_PANES_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ListPanes,
    name: c"list-panes",
    description: c"List panes and their state.",
    alias: Some(c"lsp"),
    args: ArgumentParseSpec {
        template: c"aF:f:O:rst:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-asr] [-F format] [-f filter] [-O order][-t target-window]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

pub static CMD_MOVE_PANE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::MovePane,
    name: c"move-pane",
    description: c"Move a pane or reposition a floating pane.",
    alias: Some(c"movep"),
    args: ArgumentParseSpec {
        template: c"bdD::fhMvl:L::P:R::s:t:U::X:Y:z:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-bdfhMv] [-D lines] [-l size] [-L columns] [-P position] [-R columns] [-s src-pane] [-t dst-pane] [-U lines] [-X x-position] [-Y y-position] [-z z-index]",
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

pub static CMD_NEW_PANE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::NewPane,
    name: c"new-pane",
    description: c"Create a floating pane.",
    alias: Some(c"newp"),
    args: ArgumentParseSpec {
        template: c"AbB:Cc:Dde:EfF:hIkl:KLMm:Op:PR:s:S:t:T:vWx:X:y:Y:Z",
        lower: 0,
        upper: u32::MAX,
        cb: None,
    },
    usage: c"[-AbCDefhIkKLMOPvWZ] [-B border-lines] [-c start-directory] [-e environment] [-F format] [-l size] [-m message] [-p percentage] [-s style] [-S active-border-style] [-R inactive-border-style] [-T title] [-x width] [-y height] [-X x-position] [-Y y-position] [-t target-pane] [shell-command [argument ...]]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};

pub static CMD_PIPE_PANE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::PipePane,
    name: c"pipe-pane",
    description: c"Pipe pane input or output to a command.",
    alias: Some(c"pipep"),
    args: ArgumentParseSpec {
        template: c"IOot:",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-IOo] [-t target-pane] [shell-command]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

pub static CMD_RESIZE_PANE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ResizePane,
    name: c"resize-pane",
    description: c"Resize or zoom a pane.",
    alias: Some(c"resizep"),
    args: ArgumentParseSpec {
        template: c"D::L::MR::Tt:U::x:y:Z",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-MTZ] [-D lines] [-L columns] [-R columns] [-U lines] [-x width] [-y height] [-t target-pane]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

pub static CMD_RESPAWN_PANE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::RespawnPane,
    name: c"respawn-pane",
    description: c"Restart a pane's command.",
    alias: Some(c"respawnp"),
    args: ArgumentParseSpec {
        template: c"c:e:Ekt:",
        lower: 0,
        upper: u32::MAX,
        cb: None,
    },
    usage: c"[-Ek] [-c start-directory] [-e environment] [-t target-pane] [shell-command [argument ...]]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};

pub static CMD_SELECT_PANE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::SelectPane,
    name: c"select-pane",
    description: c"Select or mark a pane.",
    alias: Some(c"selectp"),
    args: ArgumentParseSpec {
        template: c"DdegLlMmP:RT:t:UZ",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-DdeLlMmRUZ] [-T title] [-t target-pane]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};

pub static CMD_SEND_KEYS_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::SendKeys,
    name: c"send-keys",
    description: c"Send keys to a pane or client.",
    alias: Some(c"send"),
    args: ArgumentParseSpec {
        template: c"c:FHKlMN:Rt:X",
        lower: 0,
        upper: u32::MAX,
        cb: None,
    },
    usage: c"[-FHKlMRX] [-c target-client] [-N repeat-count] [-t target-pane] [key ...]",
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

pub static CMD_SEND_PREFIX_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::SendPrefix,
    name: c"send-prefix",
    description: c"Send the prefix key to a pane.",
    alias: None,
    args: ArgumentParseSpec {
        template: c"2t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-2] [-t target-pane]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

pub static CMD_SPLIT_WINDOW_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::SplitWindow,
    name: c"split-window",
    description: c"Create a new pane by splitting a window.",
    alias: Some(c"splitw"),
    args: ArgumentParseSpec {
        template: c"bB:c:de:EfF:hIkl:m:p:PR:s:S:t:T:vWZ",
        lower: 0,
        upper: u32::MAX,
        cb: None,
    },
    usage: c"[-bdefhIklPvWZ] [-B border-lines] [-c start-directory] [-e environment] [-F format] [-l size] [-m message] [-p percentage] [-s style] [-S active-border-style] [-R inactive-border-style] [-T title] [-t target-pane] [shell-command [argument ...]]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
};

pub static CMD_SWAP_PANE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::SwapPane,
    name: c"swap-pane",
    description: c"Swap two panes.",
    alias: Some(c"swapp"),
    args: ArgumentParseSpec {
        template: c"dDs:t:UZ",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-dDUZ] [-s src-pane] [-t dst-pane]",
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
