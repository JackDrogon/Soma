use super::usage::CMD_BUFFER_USAGE;
use crate::kernel::target::{FindFlags, TargetKind};
use crate::language::{ArgumentParseSpec, CmdEntryFlags, CommandId, CommandSpec, CommandTargetSpec};

pub static CMD_DELETE_BUFFER_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::DeleteBuffer,
    name: "delete-buffer",
    description: "Delete a paste buffer.",
    alias: Some("deleteb"),
    args: ArgumentParseSpec {
        template: "b:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: CMD_BUFFER_USAGE,
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
};

pub static CMD_LIST_BUFFERS_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ListBuffers,
    name: "list-buffers",
    description: "List paste buffers.",
    alias: Some("lsb"),
    args: ArgumentParseSpec {
        template: "F:f:O:r",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "[-F format] [-f filter] [-O order]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
};

pub static CMD_LOAD_BUFFER_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::LoadBuffer,
    name: "load-buffer",
    description: "Load a file into a paste buffer.",
    alias: Some("loadb"),
    args: ArgumentParseSpec {
        template: "b:t:w",
        lower: 1,
        upper: 1,
        cb: None,
    },
    usage: "[-b buffer-name] [-t target-client] path",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK
        .union(CmdEntryFlags::CLIENT_T_FLAG)
        .union(CmdEntryFlags::CLIENT_CAN_FAIL),
};

pub static CMD_PASTE_BUFFER_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::PasteBuffer,
    name: "paste-buffer",
    description: "Paste a buffer into a pane.",
    alias: Some("pasteb"),
    args: ArgumentParseSpec {
        template: "db:prSs:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "[-dprS] [-s separator] [-b buffer-name] [-t target-pane]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
};

pub static CMD_SAVE_BUFFER_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::SaveBuffer,
    name: "save-buffer",
    description: "Save a paste buffer to a file.",
    alias: Some("saveb"),
    args: ArgumentParseSpec {
        template: "ab:",
        lower: 1,
        upper: 1,
        cb: None,
    },
    usage: "[-a] [-b buffer-name] path",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
};

pub static CMD_SET_BUFFER_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::SetBuffer,
    name: "set-buffer",
    description: "Create or modify a paste buffer.",
    alias: Some("setb"),
    args: ArgumentParseSpec {
        template: "ab:t:n:w",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: "[-aw] [-b buffer-name] [-n new-buffer-name] [-t target-client] [data]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK
        .union(CmdEntryFlags::CLIENT_T_FLAG)
        .union(CmdEntryFlags::CLIENT_CAN_FAIL),
};

pub static CMD_SHOW_BUFFER_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ShowBuffer,
    name: "show-buffer",
    description: "Print a paste buffer.",
    alias: Some("showb"),
    args: ArgumentParseSpec {
        template: "b:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: CMD_BUFFER_USAGE,
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
};
