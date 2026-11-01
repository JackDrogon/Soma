use soma_kernel::error::Result;
use soma_kernel::target::{FindFlags, TargetKind};

use crate::args::Args;
use crate::argument_parse_spec::{ArgumentParseKind, ArgumentParseSpec};
use crate::command_id::CommandId;
use crate::command_spec::{CmdEntryFlags, CommandSpec, CommandTargetSpec};

pub(crate) static CMD_DISPLAY_MENU_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::DisplayMenu,
    name: "display-menu",
    description: "Display an interactive menu.",
    alias: Some("menu"),
    args: ArgumentParseSpec {
        template: "b:c:C:H:s:S:MOt:T:x:y:",
        lower: 1,
        upper: u32::MAX,
        cb: Some(cmd_display_menu_args_parse),
    },
    usage: "[-MO] [-b border-lines] [-c target-client] [-C starting-choice] [-H selected-style] [-s style] [-S border-style] [-t target-pane] [-T title] [-x position] [-y position] name [key] [command] ...",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK.union(CmdEntryFlags::CLIENT_C_FLAG),
};

/// The `display-message` grammar, permitting absent client and pane targets for format-only output.
pub static CMD_DISPLAY_MESSAGE_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::DisplayMessage,
    name: "display-message",
    description: "Display a message or expand formats.",
    alias: Some("display"),
    args: ArgumentParseSpec {
        template: "aCc:d:jlINpt:F:v",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: "[-aCIjlNpv] [-c target-client] [-d delay] [-F format] [-t target-pane] [message]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::AFTER_HOOK
        .union(CmdEntryFlags::CLIENT_C_FLAG)
        .union(CmdEntryFlags::CLIENT_CAN_FAIL),
};

/// The `display-popup` compatibility grammar for client selection, geometry and shell-command arguments.
pub static CMD_DISPLAY_POPUP_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::DisplayPopup,
    name: "display-popup",
    description: "Create a floating pane (compatibility command).",
    alias: Some("popup"),
    args: ArgumentParseSpec {
        template: "Bb:Cc:d:e:Eh:ks:S:t:T:w:x:y:",
        lower: 0,
        upper: u32::MAX,
        cb: None,
    },
    usage: "[-BCEk] [-b border-lines] [-c target-client] [-d start-directory] [-e environment] [-h height] [-s style] [-S border-style] [-t target-pane] [-T title] [-w width] [-x position] [-y position] [shell-command [argument ...]]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK.union(CmdEntryFlags::CLIENT_C_FLAG),
};

/// Port of `cmd_display_menu_args_parse()`: classifies separator/name/key/command slots.
/// `next_item` tracks the next item's name as parsing advances; only command slots accept lists.
fn cmd_display_menu_args_parse(
    arguments: &Args,
    index: usize,
    next_item: &mut usize,
) -> Result<ArgumentParseKind> {
    // The name is available on the next call: separators take one slot, other items three.
    if index > *next_item {
        let value = arguments
            .string(*next_item)
            .expect("argument index is in range");
        *next_item += if value.is_empty() { 1 } else { 3 };
    }
    if index + 1 == *next_item {
        Ok(ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING)
    } else {
        Ok(ArgumentParseKind::ARGS_PARSE_STRING)
    }
}
