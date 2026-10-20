use super::usage::CMD_BUFFER_USAGE;
use crate::kernel::target::{FindFlags, TargetKind};
use crate::language::{ArgumentParseSpec, CmdEntryFlags, CommandId, CommandSpec, CommandTargetSpec};

pub static CMD_DELETE_BUFFER_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::DeleteBuffer,
    name: c"delete-buffer",
    description: c"Delete a paste buffer.",
    alias: Some(c"deleteb"),
    args: ArgumentParseSpec {
        template: c"b:",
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
    name: c"list-buffers",
    description: c"List paste buffers.",
    alias: Some(c"lsb"),
    args: ArgumentParseSpec {
        template: c"F:f:O:r",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-F format] [-f filter] [-O order]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
};

pub static CMD_LOAD_BUFFER_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::LoadBuffer,
    name: c"load-buffer",
    description: c"Load a file into a paste buffer.",
    alias: Some(c"loadb"),
    args: ArgumentParseSpec {
        template: c"b:t:w",
        lower: 1,
        upper: 1,
        cb: None,
    },
    usage: c"[-b buffer-name] [-t target-client] path",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK
        .union(CmdEntryFlags::CLIENT_T_FLAG)
        .union(CmdEntryFlags::CLIENT_CAN_FAIL),
};

pub static CMD_PASTE_BUFFER_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::PasteBuffer,
    name: c"paste-buffer",
    description: c"Paste a buffer into a pane.",
    alias: Some(c"pasteb"),
    args: ArgumentParseSpec {
        template: c"db:prSs:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-dprS] [-s separator] [-b buffer-name] [-t target-pane]",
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
    name: c"save-buffer",
    description: c"Save a paste buffer to a file.",
    alias: Some(c"saveb"),
    args: ArgumentParseSpec {
        template: c"ab:",
        lower: 1,
        upper: 1,
        cb: None,
    },
    usage: c"[-a] [-b buffer-name] path",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
};

pub static CMD_SET_BUFFER_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::SetBuffer,
    name: c"set-buffer",
    description: c"Create or modify a paste buffer.",
    alias: Some(c"setb"),
    args: ArgumentParseSpec {
        template: c"ab:t:n:w",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-aw] [-b buffer-name] [-n new-buffer-name] [-t target-client] [data]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK
        .union(CmdEntryFlags::CLIENT_T_FLAG)
        .union(CmdEntryFlags::CLIENT_CAN_FAIL),
};

pub static CMD_SHOW_BUFFER_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::ShowBuffer,
    name: c"show-buffer",
    description: c"Print a paste buffer.",
    alias: Some(c"showb"),
    args: ArgumentParseSpec {
        template: c"b:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: CMD_BUFFER_USAGE,
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
};
