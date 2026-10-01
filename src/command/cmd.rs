use std::ffi::CStr;

use bstr::{BStr, BString};

use crate::app::core::CoreState;
use crate::command::arguments::Args;
use crate::command::arguments::args_parse;
pub use crate::command::arguments::{ArgValue, ArgumentParseSpec};
pub use crate::command::cmd_find::{FindFlags, TargetKind};
use crate::command::cmd_queue::CmdCtx;
use crate::command::target_finder::TargetFinder;
use crate::mux::model::{PaneKey, SessionKey, WinLinkKey};
pub use crate::mux::window::Pane;
use crate::terminal::tty_keys::MouseEvent;

use crate::app::log::LogBytes;
use crate::command::arguments::{ArgsError, args_escape};
use crate::command::cmd_attach_session::cmd_attach_session_entry;
use crate::command::cmd_bind_key::cmd_bind_key_entry;
use crate::command::cmd_break_pane::cmd_break_pane_entry;
use crate::command::cmd_capture_pane::{cmd_capture_pane_entry, cmd_clear_history_entry};
use crate::command::cmd_choose_tree::{
    cmd_choose_buffer_entry, cmd_choose_client_entry, cmd_choose_tree_entry, cmd_customize_mode_entry,
    cmd_display_panes_entry, cmd_switch_mode_entry,
};
use crate::command::cmd_command_prompt::cmd_command_prompt_entry;
use crate::command::cmd_confirm_before::cmd_confirm_before_entry;
use crate::command::cmd_copy_mode::{cmd_clock_mode_entry, cmd_copy_mode_entry};
use crate::command::cmd_detach_client::{cmd_detach_client_entry, cmd_suspend_client_entry};
use crate::command::cmd_display_menu::{cmd_display_menu_entry, cmd_display_popup_entry};
use crate::command::cmd_display_message::cmd_display_message_entry;
use crate::command::cmd_find_window::cmd_find_window_entry;
use crate::command::cmd_if_shell::cmd_if_shell_entry;
use crate::command::cmd_join_pane::{cmd_join_pane_entry, cmd_move_pane_entry};
use crate::command::cmd_kill_pane::cmd_kill_pane_entry;
use crate::command::cmd_kill_server::{cmd_kill_server_entry, cmd_start_server_entry};
use crate::command::cmd_kill_session::cmd_kill_session_entry;
use crate::command::cmd_kill_window::{cmd_kill_window_entry, cmd_unlink_window_entry};
use crate::command::cmd_list_buffers::cmd_list_buffers_entry;
use crate::command::cmd_list_clients::cmd_list_clients_entry;
use crate::command::cmd_list_commands::cmd_list_commands_entry;
use crate::command::cmd_list_keys::cmd_list_keys_entry;
use crate::command::cmd_list_panes::cmd_list_panes_entry;
use crate::command::cmd_list_sessions::cmd_list_sessions_entry;
use crate::command::cmd_list_windows::cmd_list_windows_entry;
use crate::command::cmd_load_buffer::cmd_load_buffer_entry;
use crate::command::cmd_lock_server::{cmd_lock_client_entry, cmd_lock_server_entry, cmd_lock_session_entry};
use crate::command::cmd_move_window::{cmd_link_window_entry, cmd_move_window_entry};
use crate::command::cmd_new_session::{cmd_has_session_entry, cmd_new_session_entry};
use crate::command::cmd_new_window::cmd_new_window_entry;
use crate::command::cmd_paste_buffer::cmd_paste_buffer_entry;
use crate::command::cmd_pipe_pane::cmd_pipe_pane_entry;
use crate::command::cmd_refresh_client::cmd_refresh_client_entry;
use crate::command::cmd_rename_session::cmd_rename_session_entry;
use crate::command::cmd_rename_window::cmd_rename_window_entry;
use crate::command::cmd_resize_pane::cmd_resize_pane_entry;
use crate::command::cmd_resize_window::cmd_resize_window_entry;
use crate::command::cmd_respawn_pane::cmd_respawn_pane_entry;
use crate::command::cmd_respawn_window::cmd_respawn_window_entry;
use crate::command::cmd_rotate_window::cmd_rotate_window_entry;
use crate::command::cmd_run_shell::cmd_run_shell_entry;
use crate::command::cmd_save_buffer::{cmd_save_buffer_entry, cmd_show_buffer_entry};
use crate::command::cmd_select_layout::{
    cmd_next_layout_entry, cmd_previous_layout_entry, cmd_select_layout_entry,
};
use crate::command::cmd_select_pane::{cmd_last_pane_entry, cmd_select_pane_entry};
use crate::command::cmd_select_window::{
    cmd_last_window_entry, cmd_next_window_entry, cmd_previous_window_entry, cmd_select_window_entry,
};
use crate::command::cmd_send_keys::{cmd_send_keys_entry, cmd_send_prefix_entry};
use crate::command::cmd_server_access::cmd_server_access_entry;
use crate::command::cmd_set_buffer::{cmd_delete_buffer_entry, cmd_set_buffer_entry};
use crate::command::cmd_set_environment::cmd_set_environment_entry;
use crate::command::cmd_set_option::{cmd_set_hook_entry, cmd_set_option_entry, cmd_set_window_option_entry};
use crate::command::cmd_show_environment::cmd_show_environment_entry;
use crate::command::cmd_show_messages::cmd_show_messages_entry;
use crate::command::cmd_show_options::{
    cmd_show_hooks_entry, cmd_show_options_entry, cmd_show_window_options_entry,
};
use crate::command::cmd_show_prompt_history::{cmd_clear_prompt_history_entry, cmd_show_prompt_history_entry};
use crate::command::cmd_source_file::cmd_source_file_entry;
use crate::command::cmd_split_window::{cmd_new_pane_entry, cmd_split_window_entry};
use crate::command::cmd_swap_pane::cmd_swap_pane_entry;
use crate::command::cmd_swap_window::cmd_swap_window_entry;
use crate::command::cmd_switch_client::cmd_switch_client_entry;
use crate::command::cmd_unbind_key::cmd_unbind_key_entry;
use crate::command::cmd_wait_for::cmd_wait_for_entry;
use crate::platform::bytes::c_string_bytes;

/// One parsed command: its table entry, its arguments and where it was read.
///
/// Queue items retain its [`CmdList`] and lend immutable commands to handlers;
/// a shared list is never changed (see [`CmdList`]).
pub struct Command {
    entry: &'static CommandEntry,
    args: Box<Args>,
    /// The group of the list the command was appended to.
    group: u32,
    file: Option<BString>,
    line: u32,
    parse_flags: i32,
}

impl Command {
    /// A command that is in no list yet.
    pub(crate) fn new(
        entry: &'static CommandEntry,
        args: Box<Args>,
        file: Option<BString>,
        line: u32,
        parse_flags: i32,
    ) -> Self {
        Command {
            entry,
            args,
            group: 0,
            file,
            line,
            parse_flags,
        }
    }

    /// A copy with `%1`, `%2`… in its arguments replaced by `words`. As in
    /// C, the copy keeps the source position but not the parse flags.
    fn copy_with_template(&self, core: &CoreState, words: &[BString]) -> Self {
        let args = Box::new(
            self.args
                .copy_with_template(core, words),
        );
        Command::new(
            self.entry,
            args,
            self.file
                .clone(),
            self.line,
            0,
        )
    }

    #[inline]
    #[must_use]
    pub fn entry(&self) -> &'static CommandEntry {
        self.entry
    }

    pub(crate) fn args(&self) -> &Args {
        &self.args
    }

    pub(crate) fn parse_flags(&self) -> i32 {
        self.parse_flags
    }

    pub(crate) fn group(&self) -> u32 {
        self.group
    }

    /// The file the command was read from, as raw bytes.
    #[inline]
    #[must_use]
    pub(crate) fn file(&self) -> Option<&BStr> {
        self.file
            .as_ref()
            .map(|file| BStr::new(file.as_slice()))
    }

    /// The line the command was read from.
    #[inline]
    #[must_use]
    pub(crate) fn line(&self) -> u32 {
        self.line
    }

    /// The command as it is typed: the name, then the arguments if any.
    pub(crate) fn print(&self) -> Vec<u8> {
        let mut printed = self
            .entry
            .name
            .to_bytes()
            .to_vec();
        let arguments = self
            .args
            .print();
        if !arguments.is_empty() {
            printed.push(b' ');
            printed.extend_from_slice(&arguments);
        }
        printed
    }
}

/// A parsed command list. Commands appended together share a group, which is
/// what stops the rest of a group when one of its commands fails.
///
/// Lists are shared through `Rc`: a key binding, a command option, a `{ }`
/// argument and every queue item made from the list each hold one. A list is
/// only changed while it is being built, before anything else holds it.
pub struct CmdList {
    group: u32,
    commands: Vec<Command>,
}

fn cmd_list_take_group(core: &CoreState) -> u32 {
    core.with_command_state(crate::command::cmd_queue::CommandState::take_list_group)
}

impl CmdList {
    /// An empty list with a group of its own.
    #[must_use]
    pub fn new(core: &CoreState) -> Self {
        CmdList {
            group: cmd_list_take_group(core),
            commands: Vec::new(),
        }
    }

    #[inline]
    #[must_use]
    pub fn commands(&self) -> &[Command] {
        &self.commands
    }

    /// Adds `command` to the end, in this list's group.
    pub fn append(&mut self, mut command: Command) {
        command.group = self.group;
        self.commands
            .push(command);
    }

    /// Moves every command of `from` to the end, into this list's group.
    pub fn append_all(&mut self, from: &mut CmdList) {
        for command in &mut from.commands {
            command.group = self.group;
        }
        self.commands
            .append(&mut from.commands);
    }

    /// Moves every command of `from` to the end, keeping their groups; this
    /// list then starts a new group for whatever is appended next.
    pub fn move_from(&mut self, core: &CoreState, from: &mut CmdList) {
        self.commands
            .append(&mut from.commands);
        self.group = cmd_list_take_group(core);
    }

    /// A copy with `%1`, `%2`… replaced by `words`. The copy's groups are new
    /// but split the commands where the original's did.
    pub(crate) fn copy_with_template(&self, core: &CoreState, words: &[BString]) -> CmdList {
        crate::log_debug!("cmd_list_copy: {}", LogBytes(&self.print(0)));
        let mut copy = CmdList::new(core);
        let mut group = self.group;
        for command in &self.commands {
            if command.group != group {
                copy.group = cmd_list_take_group(core);
                group = command.group;
            }
            copy.append(command.copy_with_template(core, words));
        }
        crate::log_debug!("cmd_list_copy: {}", LogBytes(&copy.print(0)));
        copy
    }

    /// The commands joined by ` ; `, or by ` ;; ` where the group changes
    /// unless [`CMD_LIST_PRINT_NO_GROUPS`] is given;
    /// [`CMD_LIST_PRINT_ESCAPED`] escapes the semicolons.
    pub fn print(&self, flags: i32) -> Vec<u8> {
        let escaped = flags & CMD_LIST_PRINT_ESCAPED != 0;
        let no_groups = flags & CMD_LIST_PRINT_NO_GROUPS != 0;
        let (single_separator, double_separator): (&[u8], &[u8]) = if escaped {
            (b" \\; ", b" \\;\\; ")
        } else {
            (b" ; ", b" ;; ")
        };
        let mut printed = Vec::new();
        let mut commands = self
            .commands
            .iter()
            .peekable();
        while let Some(command) = commands.next() {
            printed.extend_from_slice(&command.print());
            if let Some(next) = commands.peek() {
                printed.extend_from_slice(if !no_groups && command.group != next.group {
                    double_separator
                } else {
                    single_separator
                });
            }
        }
        printed
    }

    /// Whether every command's entry has all of `flag`; true for an empty list.
    #[must_use]
    pub fn all_have(&self, flag: CmdEntryFlags) -> bool {
        self.commands
            .iter()
            .all(|command| {
                command
                    .entry
                    .flags
                    .contains(flag)
            })
    }

    /// Whether any command's entry has any of `flag`.
    #[must_use]
    pub fn any_have(&self, flag: CmdEntryFlags) -> bool {
        self.commands
            .iter()
            .any(|command| {
                command
                    .entry
                    .flags
                    .intersects(flag)
            })
    }
}
/// One command in the registry: how it is spelled and parsed, how its source
/// and target are found, and its handler.
pub struct CommandEntry {
    pub name: &'static CStr,
    pub alias: Option<&'static CStr>,
    pub args: ArgumentParseSpec,
    pub usage: &'static CStr,
    pub source: CommandTargetSpec,
    pub target: CommandTargetSpec,
    pub flags: CmdEntryFlags,
    pub exec: CmdExec,
}

bitflags::bitflags! {
    /// What the queue and the client check about a command before running it
    /// (tmux `CMD_*` entry flags; the bit values are tmux's).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct CmdEntryFlags: u32 {
        /// The client starts a server to run it (`CMD_STARTSERVER`).
        const START_SERVER = 0x1;
        /// A read-only client may run it (`CMD_READONLY`).
        const READ_ONLY = 0x2;
        /// It fires the `after-<name>` hook (`CMD_AFTERHOOK`).
        const AFTER_HOOK = 0x4;
        /// `-c` names the target client (`CMD_CLIENT_CFLAG`).
        const CLIENT_C_FLAG = 0x8;
        /// `-t` names the target client (`CMD_CLIENT_TFLAG`).
        const CLIENT_T_FLAG = 0x10;
        /// A target client that cannot be found is not an error (`CMD_CLIENT_CANFAIL`).
        const CLIENT_CAN_FAIL = 0x20;
    }
}

/// A command handler as the registry holds it.
pub type CmdExec = fn(&Command, &mut CmdCtx<'_, '_>) -> CmdResult;

/// How a command or queue callback ended when it did not fail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CmdFlow {
    /// Done; the queue goes on with the next item.
    Normal,
    /// Not done: the item stays at the head of its queue until continued.
    Wait,
    /// Done, returned as the client leaves (detach, suspend); the queue
    /// treats it as [`CmdFlow::Normal`].
    Stop,
}

/// A command failed. The reason has already been reported through the
/// item's error sink, so there is nothing more to carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CmdError;

/// What a command handler gives back to the queue.
pub type CmdResult = Result<CmdFlow, CmdError>;

/// How a command finds its source or target state.
#[derive(Copy, Clone)]
pub struct CommandTargetSpec {
    /// The argument flag naming it; without one the state comes from the
    /// target client.
    pub flag: Option<u8>,
    pub r#type: TargetKind,
    pub flags: FindFlags,
}

impl CommandTargetSpec {
    /// No source or target flag.
    pub const NONE: Self = CommandTargetSpec {
        flag: None,
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    };
}
// Usages that several commands share (tmux `CMD_*_USAGE`).
pub const CMD_TARGET_PANE_USAGE: &CStr = c"[-t target-pane]";
pub const CMD_TARGET_WINDOW_USAGE: &CStr = c"[-t target-window]";
pub const CMD_TARGET_SESSION_USAGE: &CStr = c"[-t target-session]";
pub const CMD_TARGET_CLIENT_USAGE: &CStr = c"[-t target-client]";
pub const CMD_BUFFER_USAGE: &CStr = c"[-b buffer-name]";
pub const CMD_LIST_PRINT_ESCAPED: i32 = 0x1;
pub const CMD_LIST_PRINT_NO_GROUPS: i32 = 0x2;
/// Every command, in the order `list-commands` prints them and name lookup
/// walks them.
pub static CMD_TABLE: [&CommandEntry; 92] = [
    &cmd_attach_session_entry,
    &cmd_bind_key_entry,
    &cmd_break_pane_entry,
    &cmd_capture_pane_entry,
    &cmd_choose_buffer_entry,
    &cmd_choose_client_entry,
    &cmd_choose_tree_entry,
    &cmd_clear_history_entry,
    &cmd_clear_prompt_history_entry,
    &cmd_clock_mode_entry,
    &cmd_command_prompt_entry,
    &cmd_confirm_before_entry,
    &cmd_copy_mode_entry,
    &cmd_customize_mode_entry,
    &cmd_delete_buffer_entry,
    &cmd_detach_client_entry,
    &cmd_display_menu_entry,
    &cmd_display_message_entry,
    &cmd_display_popup_entry,
    &cmd_display_panes_entry,
    &cmd_find_window_entry,
    &cmd_has_session_entry,
    &cmd_if_shell_entry,
    &cmd_join_pane_entry,
    &cmd_kill_pane_entry,
    &cmd_kill_server_entry,
    &cmd_kill_session_entry,
    &cmd_kill_window_entry,
    &cmd_last_pane_entry,
    &cmd_last_window_entry,
    &cmd_link_window_entry,
    &cmd_list_buffers_entry,
    &cmd_list_clients_entry,
    &cmd_list_commands_entry,
    &cmd_list_keys_entry,
    &cmd_list_panes_entry,
    &cmd_list_sessions_entry,
    &cmd_list_windows_entry,
    &cmd_load_buffer_entry,
    &cmd_lock_client_entry,
    &cmd_lock_server_entry,
    &cmd_lock_session_entry,
    &cmd_move_pane_entry,
    &cmd_move_window_entry,
    &cmd_new_pane_entry,
    &cmd_new_session_entry,
    &cmd_new_window_entry,
    &cmd_next_layout_entry,
    &cmd_next_window_entry,
    &cmd_paste_buffer_entry,
    &cmd_pipe_pane_entry,
    &cmd_previous_layout_entry,
    &cmd_previous_window_entry,
    &cmd_refresh_client_entry,
    &cmd_rename_session_entry,
    &cmd_rename_window_entry,
    &cmd_resize_pane_entry,
    &cmd_resize_window_entry,
    &cmd_respawn_pane_entry,
    &cmd_respawn_window_entry,
    &cmd_rotate_window_entry,
    &cmd_run_shell_entry,
    &cmd_save_buffer_entry,
    &cmd_select_layout_entry,
    &cmd_select_pane_entry,
    &cmd_select_window_entry,
    &cmd_send_keys_entry,
    &cmd_send_prefix_entry,
    &cmd_server_access_entry,
    &cmd_set_buffer_entry,
    &cmd_set_environment_entry,
    &cmd_set_hook_entry,
    &cmd_set_option_entry,
    &cmd_set_window_option_entry,
    &cmd_show_buffer_entry,
    &cmd_show_environment_entry,
    &cmd_show_hooks_entry,
    &cmd_show_messages_entry,
    &cmd_show_options_entry,
    &cmd_show_prompt_history_entry,
    &cmd_show_window_options_entry,
    &cmd_source_file_entry,
    &cmd_split_window_entry,
    &cmd_start_server_entry,
    &cmd_suspend_client_entry,
    &cmd_swap_pane_entry,
    &cmd_swap_window_entry,
    &cmd_switch_client_entry,
    &cmd_switch_mode_entry,
    &cmd_unbind_key_entry,
    &cmd_unlink_window_entry,
    &cmd_wait_for_entry,
];
pub(crate) fn log_argv_bytes<'a>(words: impl IntoIterator<Item = &'a [u8]>, prefix: &CStr) {
    for (index, word) in words
        .into_iter()
        .enumerate()
    {
        crate::log_debug!("{}: argv[{}]={}", LogBytes(prefix.to_bytes()), index, LogBytes(word));
    }
}

/// Logs each word as `<prefix>: argv[<i>]=<word>`.
pub(crate) fn cmd_log_argv(words: &[&CStr], prefix: &CStr) {
    log_argv_bytes(
        words
            .iter()
            .map(|word| word.to_bytes()),
        prefix,
    );
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CommandArgvError;

impl std::fmt::Display for CommandArgvError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("invalid command argument vector")
    }
}

impl std::error::Error for CommandArgvError {}

/// Packs command words as adjacent NUL-terminated byte strings.
pub(crate) fn cmd_pack_argv(words: &[BString]) -> Vec<u8> {
    log_argv_bytes(
        words
            .iter()
            .map(|word| word.as_slice()),
        c"cmd_pack_argv",
    );
    let length = words
        .iter()
        .map(|word| word.len() + 1)
        .sum();
    let mut packed = Vec::with_capacity(length);
    for word in words {
        packed.extend_from_slice(word);
        packed.push(0);
    }
    packed
}

/// Unpacks `argc` NUL-separated command words without manufacturing a C argv.
/// A zero count ignores the buffer; other counts must be in 1..=1000 and have
/// at least that many words. Bytes after the requested words are ignored.
pub(crate) fn cmd_unpack_argv(buffer: &[u8], argc: i32) -> Result<Vec<BString>, CommandArgvError> {
    if argc == 0 {
        return Ok(Vec::new());
    }
    if !(0..=1000).contains(&argc) {
        return Err(CommandArgvError);
    }

    let mut rest: &[u8] = buffer;
    let mut words = Vec::with_capacity(argc as usize);
    for _ in 0..argc {
        if rest.is_empty() {
            return Err(CommandArgvError);
        }
        let terminator = rest
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(rest.len() - 1);
        words.push(BString::from(&rest[..terminator]));
        rest = &rest[terminator + 1..];
    }
    log_argv_bytes(
        words
            .iter()
            .map(|word| word.as_slice()),
        c"cmd_unpack_argv",
    );
    Ok(words)
}
/// Joins argv bytes into the command line the parser reads back.
pub(crate) fn cmd_stringify_words<'a>(words: impl IntoIterator<Item = &'a [u8]>) -> BString {
    let mut line = Vec::new();
    for (index, word) in words
        .into_iter()
        .enumerate()
    {
        let escaped = args_escape(word);
        crate::log_debug!("cmd_stringify_argv: {} {} = {}", index, LogBytes(word), LogBytes(&escaped));
        if index > 0 {
            line.push(b' ');
        }
        line.extend_from_slice(&escaped);
    }
    BString::from(line)
}

/// What `command-alias` maps `name` to: the text after `=` of the first
/// `name=...` item.
pub fn cmd_get_alias(core: &crate::app::core::CoreState, name: &[u8]) -> Option<BString> {
    let aliases = core
        .global_options()
        .borrow()
        .array_items(b"command-alias");
    for (_, text) in aliases {
        if let Some(equals) = text
            .iter()
            .position(|&byte| byte == b'=')
            && &text[..equals] == name
        {
            return Some(BString::from(&text[equals + 1..]));
        }
    }
    None
}
/// The registry entry `name` names: an alias, an exact name, or a prefix of
/// only one name. The error is the message tmux prints.
pub fn cmd_find(name: &[u8]) -> Result<&'static CommandEntry, Vec<u8>> {
    let is_prefix = |entry: &CommandEntry| {
        entry
            .name
            .to_bytes()
            .starts_with(name)
    };

    // Step 1: an alias wins outright; an exact name ends the search; any
    // other prefix match after the first makes the name ambiguous.
    let mut found = None;
    let mut ambiguous = false;
    for entry in CMD_TABLE {
        if entry
            .alias
            .is_some_and(|alias| alias.to_bytes() == name)
        {
            ambiguous = false;
            found = Some(entry);
            break;
        }
        if is_prefix(entry) {
            ambiguous |= found.is_some();
            found = Some(entry);
            if entry
                .name
                .to_bytes()
                == name
            {
                break;
            }
        }
    }

    // Step 2: the message. C listed the candidates in an 8192-byte buffer,
    // which every name in the table together does not come near filling.
    if ambiguous {
        let candidates: Vec<&[u8]> = CMD_TABLE
            .iter()
            .filter(|entry| is_prefix(entry))
            .map(|entry| {
                entry
                    .name
                    .to_bytes()
            })
            .collect();
        let candidates = candidates.join(&b", "[..]);
        return Err([b"ambiguous command: ", name, b", could be: ", &candidates].concat());
    }
    found.ok_or_else(|| [b"unknown command: ", name].concat())
}
impl Command {
    /// The command `values` spell; the error is the message tmux prints.
    /// Source filenames stop at the first NUL, as the legacy C input did.
    pub(crate) fn parse(
        values: &[ArgValue],
        file: Option<&[u8]>,
        line: u32,
        parse_flags: i32,
    ) -> Result<Command, Vec<u8>> {
        let Some(ArgValue::String(name)) = values.first() else {
            return Err(b"no command".to_vec());
        };
        let entry = cmd_find(name.as_slice())?;
        let name = entry
            .name
            .to_bytes();
        let args = args_parse(&entry.args, values).map_err(|error| match error {
            ArgsError::Usage => [
                b"usage: ",
                name,
                b" ",
                entry
                    .usage
                    .to_bytes(),
            ]
            .concat(),
            ArgsError::Cause(cause) => [b"command ", name, b": ", &cause].concat(),
        })?;
        let file = file.map(|file| BString::from(c_string_bytes(file)));
        Ok(Command::new(entry, args, file, line, parse_flags))
    }
}
impl Pane {
    /// Translates the current or previous mouse report into coordinates inside this pane.
    pub(crate) fn mouse_position(&self, mouse: &MouseEvent, last: bool) -> Option<(u32, u32)> {
        let (x, y) = if last {
            (mouse.last_x, mouse.last_y)
        } else {
            (mouse.x, mouse.y)
        };
        // Terminal reports can use any unsigned position, including one whose viewport offset wraps.
        let x = x.wrapping_add(mouse.offset_x);
        let mut y = y.wrapping_add(mouse.offset_y);
        crate::log_debug!("cmd_mouse_at: x={}, y={}{}", x, y, if last { " (last)" } else { "" });
        if mouse.status_at == 0 && y >= mouse.status_lines {
            y -= mouse.status_lines;
        }

        // C compared the positions as `int`; inside the pane they are at least
        // its offset, so the differences below are the positions in the pane.
        let (x, y) = (x as i32, y as i32);
        if x < self.xoff || x >= self.xoff + self.sx as i32 {
            return None;
        }
        if y < self.yoff || y >= self.yoff + self.sy as i32 {
            return None;
        }
        Some(((x - self.xoff) as u32, (y - self.yoff) as u32))
    }
}
/// The live winlink and session named by a mouse report.
pub(crate) fn cmd_mouse_window(core: &CoreState, mouse: &MouseEvent) -> Option<(WinLinkKey, SessionKey)> {
    let (session, winlink) = core.with_registry(|registry| TargetFinder::new(registry).mouse_window(mouse));
    Some((winlink?, session?))
}

/// The live mouse pane, session and winlink, respecting window membership and modal panes.
pub(crate) fn cmd_mouse_pane(core: &CoreState, mouse: &MouseEvent) -> Option<(PaneKey, SessionKey, WinLinkKey)> {
    let (session, target) = core.with_registry(|registry| TargetFinder::new(registry).mouse_pane(mouse));
    let (winlink, pane) = target?;
    Some((pane, session?, winlink))
}

/// How a `%` replacement is quoted, chosen by the `%` that follows it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TemplateQuote {
    /// `%1`…`%9`: the text as it is.
    Plain,
    /// `%%`: for inside single quotes, each `'` becomes `'\''`.
    Single,
    /// `%1%` or `%%%`: for inside double quotes, `"\$;~` are backslashed.
    Double,
}

/// Bytes a double-quoted replacement backslashes.
const DOUBLE_QUOTE_ESCAPED: &[u8] = b"\"\\$;~";

/// `template` with `%<index>` replaced by `replacement` wherever it appears,
/// and the first `%%` too; see [`TemplateQuote`] for the quoting forms. A `%`
/// that starts neither is kept.
pub(crate) fn template_replace(template: &[u8], replacement: &[u8], index: i32) -> Vec<u8> {
    if !template.contains(&b'%') {
        return template.to_vec();
    }

    let mut replaced = Vec::with_capacity(template.len());
    let mut double_percent_used = false;
    let mut rest = template;
    while let Some((&byte, after)) = rest.split_first() {
        rest = after;
        if byte != b'%' {
            replaced.push(byte);
            continue;
        }

        // Step 1: which form this `%` starts, if any.
        let names_index = rest
            .first()
            .is_some_and(|&digit| (b'1'..=b'9').contains(&digit) && i32::from(digit - b'0') == index);
        let quote = if names_index {
            rest = &rest[1..];
            TemplateQuote::Plain
        } else if rest.first() == Some(&b'%') && !double_percent_used {
            double_percent_used = true;
            rest = &rest[1..];
            TemplateQuote::Single
        } else {
            replaced.push(byte);
            continue;
        };
        let quote = match rest.strip_prefix(b"%") {
            Some(after) => {
                rest = after;
                TemplateQuote::Double
            }
            None => quote,
        };

        // Step 2: the replacement, quoted for where it lands.
        for &character in replacement {
            match quote {
                TemplateQuote::Single if character == b'\'' => {
                    replaced.extend_from_slice(b"'\\''");
                    continue;
                }
                TemplateQuote::Double if DOUBLE_QUOTE_ESCAPED.contains(&character) => {
                    replaced.push(b'\\');
                }
                _ => {}
            }
            replaced.push(character);
        }
    }
    crate::log_debug!("cmd_template_replace: {} -> {}", LogBytes(template), LogBytes(&replaced));
    replaced
}

#[cfg(test)]
mod tests {
    //! Captured `cmd_log_argv` lines: prefix, indices, and raw argv bytes.
    //!
    //! Logging writes a timestamped file rather than a return value, so the case
    //! re-runs this binary as a child in a private directory and reads that file.

    use std::ffi::{CStr, CString};
    use std::path::{Path, PathBuf};
    use std::process::Command as ProcessCommand;

    use crate::app::log::{log_add_level, log_open};
    use crate::platform::compat::vis::strvisx_into;
    use crate::platform::libc_bindings::{VIS_CSTYLE, VIS_NL, VIS_OCTAL, VIS_TAB};

    use bstr::{BStr, BString};

    use super::{CMD_TABLE, Command, cmd_log_argv};
    use crate::command::arguments::Args;

    const CHILD_ENV: &str = "SOMA_CMD_LOG_ARGV_CHILD";
    const CHILD_TEST: &str = "command::cmd::tests::capture_child";
    const LOG_PREFIX: &str = "tmux-cmd-log-argv-";

    mod registered_commands {
        use super::super::{CMD_TABLE, cmd_find};

        /// Given the registered command table, when names and aliases are looked up,
        /// then each resolves to its original entry rather than an ambiguous prefix.
        #[test]
        fn names_and_aliases_resolve_to_every_registered_entry() {
            // Given
            for entry in CMD_TABLE {
                for name in [Some(entry.name), entry.alias]
                    .into_iter()
                    .flatten()
                {
                    // When
                    let found = cmd_find(name.to_bytes()).expect("registered command resolves");
                    // Then
                    assert!(std::ptr::eq(found, entry), "wrong entry for {name:?}");
                }
            }
        }
    }

    #[test]
    fn mouse_positions_keep_status_viewport_offsets_previous_reports_and_pane_edges() {
        let mut pane = crate::mux::window::Pane::empty();
        pane.xoff = 10;
        pane.yoff = 5;
        pane.sx = 20;
        pane.sy = 10;
        let mut mouse = crate::terminal::tty_keys::MouseEvent {
            x: 10,
            y: 6,
            last_x: 12,
            last_y: 8,
            status_at: 0,
            status_lines: 1,
            ..Default::default()
        };
        assert_eq!(pane.mouse_position(&mouse, false), Some((0, 0)));
        assert_eq!(pane.mouse_position(&mouse, true), Some((2, 2)));
        mouse.offset_x = 1;
        mouse.offset_y = 2;
        assert_eq!(pane.mouse_position(&mouse, false), Some((1, 2)));
        mouse.x = 29;
        assert_eq!(pane.mouse_position(&mouse, false), None);
        mouse.x = 9;
        assert_eq!(pane.mouse_position(&mouse, false), Some((0, 2)));
        mouse.x = 8;
        assert_eq!(pane.mouse_position(&mouse, false), None);
    }

    #[test]
    fn source_accessors_borrow_empty_non_utf8_and_nul_cut_bytes() {
        let source = CStr::from_bytes_until_nul(b"file-\xff\0ignored").expect("fixture has a NUL");
        let command =
            Command::new(CMD_TABLE[0], Box::new(Args::default()), Some(BString::from(source.to_bytes())), 17, 0);
        assert_eq!(command.file(), Some(BStr::new(b"file-\xff")));
        assert_eq!(command.line(), 17);

        let empty = Command::new(CMD_TABLE[0], Box::new(Args::default()), Some(BString::default()), 0, 0);
        assert_eq!(empty.file(), Some(BStr::new(b"")));
        assert_eq!(empty.line(), 0);

        let unknown = Command::new(CMD_TABLE[0], Box::new(Args::default()), None, 9, 0);
        assert_eq!(unknown.file(), None);
        assert_eq!(unknown.line(), 9);
    }

    #[test]
    fn parsing_keeps_raw_source_bytes_and_the_legacy_nul_cut() {
        let values = [crate::command::arguments::ArgValue::String(BString::from(b"list-keys"))];
        let command = Command::parse(&values, Some(b"file-\xff\0ignored"), 17, 0)
            .unwrap_or_else(|cause| panic!("command was rejected: {}", cause.escape_ascii()));
        assert_eq!(command.file(), Some(BStr::new(b"file-\xff")));
        assert_eq!(command.line(), 17);
    }

    #[test]
    fn captured_log_prefix_indices_and_raw_bytes() {
        let run_root = new_run_root();
        let output = run_child(&run_root);
        let log = child_log_bytes(&run_root);

        assert_eq!(
            output
                .status
                .code(),
            Some(0),
            "capture child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
            String::from_utf8_lossy(&log),
        );
        assert_eq!(log_messages(&log), expected_messages());

        std::fs::remove_dir_all(&run_root).expect("failed to clean cmd_log_argv capture directory");
    }

    #[test]
    fn capture_child() {
        if std::env::var_os(CHILD_ENV).is_none() {
            return;
        }
        log_add_level();
        log_open(b"cmd-log-argv");
        log_fixture_argv();
    }

    fn log_fixture_argv() {
        let ascii = CString::new("foo").unwrap();
        let raw = CString::new(b"caf\xe9 \xff".as_slice()).unwrap();
        let words = [ascii.as_c_str(), raw.as_c_str()];
        cmd_log_argv(&words, c"cmd_pack_argv");
        cmd_log_argv(&words, c"job_run:");
        cmd_log_argv(&[], c"args_copy");
    }

    fn expected_messages() -> Vec<Vec<u8>> {
        let ascii = b"foo".as_slice();
        let raw = b"caf\xe9 \xff".as_slice();
        [
            vis_line(b"cmd_pack_argv", 0, ascii),
            vis_line(b"cmd_pack_argv", 1, raw),
            vis_line(b"job_run:", 0, ascii),
            vis_line(b"job_run:", 1, raw),
        ]
        .into()
    }

    fn vis_line(prefix: &[u8], index: i32, value: &[u8]) -> Vec<u8> {
        let mut formatted = prefix.to_vec();
        formatted.extend_from_slice(b": argv[");
        formatted.extend_from_slice(
            index
                .to_string()
                .as_bytes(),
        );
        formatted.extend_from_slice(b"]=");
        formatted.extend_from_slice(value);
        vis_bytes(&formatted)
    }

    fn vis_bytes(src: &[u8]) -> Vec<u8> {
        assert!(!src.contains(&0), "fixture bytes must not contain NUL");
        let mut encoded = Vec::with_capacity(src.len());
        strvisx_into(&mut encoded, src, VIS_OCTAL | VIS_CSTYLE | VIS_TAB | VIS_NL);
        encoded
    }

    fn log_messages(log: &[u8]) -> Vec<Vec<u8>> {
        log.split(|&byte| byte == b'\n')
            .filter(|line| !line.is_empty())
            .map(|line| {
                let space = line
                    .iter()
                    .position(|&byte| byte == b' ')
                    .expect("log line has no timestamp");
                line[space + 1..].to_vec()
            })
            .collect()
    }

    fn new_run_root() -> PathBuf {
        let run_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("_ref/tmp")
            .join(format!("cmd-log-argv-{}", std::process::id()));
        std::fs::create_dir_all(&run_root).expect("failed to create cmd_log_argv capture directory");
        run_root
    }

    fn run_child(run_root: &Path) -> std::process::Output {
        let executable = std::env::current_exe().expect("missing current unit-test executable");
        ProcessCommand::new("/usr/bin/timeout")
            .args(["--signal=TERM", "--kill-after=1s", "5s"])
            .arg(executable)
            .args(["--exact", CHILD_TEST, "--nocapture", "--test-threads=1"])
            .env(CHILD_ENV, "1")
            .env("LC_ALL", "C")
            .current_dir(run_root)
            .output()
            .expect("failed to launch cmd_log_argv capture child")
    }

    fn child_log_bytes(run_root: &Path) -> Vec<u8> {
        std::fs::read_dir(run_root)
            .expect("failed to inspect cmd_log_argv capture directory")
            .map(|entry| {
                entry
                    .expect("failed to inspect cmd_log_argv capture artifact")
                    .path()
            })
            .find(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with(LOG_PREFIX))
            })
            .map(|path| std::fs::read(path).expect("failed to read cmd_log_argv capture log"))
            .unwrap_or_default()
    }

    /// Template, lookup and argv cases kept from the differential run
    /// against the C-shaped `cmd_template_replace`, `cmd_find` and
    /// `cmd_pack_argv`/`cmd_unpack_argv`/`cmd_stringify_argv`.
    mod replaced_algorithms {
        use std::ffi::CStr;

        use super::super::*;

        #[test]
        fn template_forms() {
            let cases: &[(&[u8], &[u8], i32, &[u8])] = &[
                (b"plain", b"it's", 1, b"plain"),
                (b"%1", b"it's", 1, b"it's"),
                (b"%2", b"it's", 1, b"%2"),
                (b"'%%'", b"it's", 1, b"'it'\\''s'"),
                (b"\"%1%\"", b"a\"b $c;~", 1, b"\"a\\\"b \\$c\\;\\~\""),
                (b"%%%", b"a\"b", 1, b"a\\\"b"),
                // Only the first `%%` is replaced; later ones stay.
                (b"%% %%", b"X", 1, b"X %%"),
                (b"%1 %1", b"X", 1, b"X X"),
                (b"x%", b"X", 1, b"x%"),
                (b"\xe9%1\xff", b"\x80", 1, b"\xe9\x80\xff"),
            ];
            for &(template, replacement, index, expected) in cases {
                assert_eq!(
                    template_replace(template, replacement, index),
                    expected,
                    "{} with {}",
                    template.escape_ascii(),
                    replacement.escape_ascii()
                );
            }
        }

        #[test]
        fn command_lookup() {
            let name = |name: &[u8]| {
                cmd_find(name).map(|entry| {
                    entry
                        .name
                        .to_bytes()
                })
            };
            assert_eq!(name(b"list-k"), Ok(&b"list-keys"[..]));
            assert_eq!(name(b"splitw"), Ok(&b"split-window"[..]));
            assert_eq!(name(b"new-window"), Ok(&b"new-window"[..]));
            assert_eq!(name(b"nothing"), Err(b"unknown command: nothing".to_vec()));
            assert_eq!(
                name(b"list-c"),
                Err(b"ambiguous command: list-c, could be: list-clients, list-commands".to_vec())
            );
            let everything = name(b"").expect_err("an empty name matches every command");
            assert!(everything.starts_with(b"ambiguous command: , could be: attach-session, "));
            assert!(everything.ends_with(b", wait-for"));
        }
        fn round_trip(words: &[&CStr], asked: i32) -> Result<Vec<BString>, CommandArgvError> {
            let words: Vec<BString> = words
                .iter()
                .map(|word| BString::from(word.to_bytes()))
                .collect();
            let packed = cmd_pack_argv(&words);
            cmd_unpack_argv(&packed, asked)
        }

        #[test]
        fn argv_packing_round_trip() {
            let words = [c"a", c"", c"b c", c"\xe9\xff"];
            let expected: Vec<BString> = words
                .iter()
                .map(|word| BString::from(word.to_bytes()))
                .collect();
            assert_eq!(round_trip(&words, 4), Ok(expected));
            // More words asked for than the buffer holds, or a count out of range.
            assert_eq!(round_trip(&words, 5), Err(CommandArgvError));
            assert_eq!(round_trip(&words, -1), Err(CommandArgvError));
            assert_eq!(round_trip(&words, 1001), Err(CommandArgvError));
            assert_eq!(round_trip(&words, 0), Ok(Vec::new()));

            // Unpacking ends the buffer with NUL itself, so the last word stops
            // there.
            let unpacked = cmd_unpack_argv(b"ab\0cd", 2).unwrap();
            assert_eq!(unpacked, [BString::from(b"ab"), BString::from(b"c")]);
        }

        #[test]
        fn argv_stringifying() {
            let _guard = crate::terminal::utf8::tests::utf8_ctype();
            let words = [b"new-window".as_slice(), b"", b"echo hi", b"~", b"\xe9"];
            let line = |count: usize| {
                cmd_stringify_words(
                    words[..count]
                        .iter()
                        .copied(),
                )
            };
            assert_eq!(line(0), b"");
            assert_eq!(line(5), b"new-window '' \"echo hi\" \\~ \\351");
        }
    }

    /// Behaviour pinned across the change of the command and command-list
    /// representation.
    ///
    /// Command strings and argvs go through the real parser (aliases, `;`,
    /// newlines, nested `{ }` blocks, argv `\;`), and every result is written
    /// down: each print form, every command's name, group, source, parse flags
    /// and printed text, the flag queries, and a template copy. Direct
    /// `cmd_parse` errors and the append / append-all / move operations follow.
    /// Group numbers come from a process-wide counter, so they are recorded as
    /// the order in which each group was first seen. The transcript is long, so
    /// only its hash is kept; a mismatch prints it.
    mod snapshot {
        use std::collections::HashMap;
        use std::ffi::CStr;
        use std::fmt::Write as _;
        use std::rc::Rc;

        use super::super::*;
        use crate::app::server::tests::message::global_options_guard;
        use crate::command::cmd_parse::{
            CMD_PARSE_NOALIAS, CMD_PARSE_ONEGROUP, CommandParseInput, ParseError, cmd_parse_from_arguments,
        };
        use crate::config::options::{OPTIONS_TABLE, OptionStore};

        /// Recorded from the TAILQ-based `Command`/`CmdList` implementation.
        const SNAPSHOT_HASH: u64 = 7_502_695_116_266_572_114;

        const SOURCES: &[&CStr] = &[
            c"",
            c"display-message hi",
            c"display-message a ; display-message b",
            c"display-message a\ndisplay-message b ; list-keys\n\nkill-server",
            c"bind-key -n x { display-message hi ; list-keys }",
            c"bind x { if-shell -F 1 { display-message a ; display-message b } { run-shell -C { list-keys } } }",
            c"if-shell -F 1 { display-message yes } { display-message no } ; list-keys",
            c"new-window -n name 'echo hi' ; select-window -t0",
            c"splitp -h",
            c"info",
            c"choose-window -Z ; server-info",
            c"multi ; kill-server",
            c"multi\nmulti",
            c"lsk -T root",
            c"list-k",
            c"s",
            c"unknown-command",
            c"display-message -Q",
            c"kill-server extra",
            c"confirm-before -p 'ok?' 'kill-server'",
            c"set-option -g @x \"a b\" ; set-option -g @y 'it''s'",
            c"display-message '%1' %2 \"%%\" '%%%'",
            c"display-message {",
            c"start-server ; lock-server ; list-keys",
            c"attach-session ; detach-client",
        ];

        /// Parse input variants: file and line, one group, and no aliases.
        const INPUTS: &[(i32, Option<&CStr>, u32)] =
            &[(0, Some(c"test.conf"), 7), (CMD_PARSE_ONEGROUP, None, 0), (CMD_PARSE_NOALIAS, None, 3)];

        enum Word {
            Text(&'static [u8]),
            Commands(&'static CStr),
        }
        use Word::{Commands, Text};

        const ARGVS: &[&[Word]] = &[
            &[Text(b"display-message"), Text(b"a;"), Text(b"list-keys")],
            &[Text(b"display-message"), Text(b"a\\;"), Text(b"b")],
            &[Text(b"display-message"), Text(b"a"), Text(b";"), Text(b"kill-server")],
            &[Text(b"new-window"), Text(b";"), Text(b";")],
            &[Text(b"splitp"), Text(b";"), Text(b"multi")],
            &[Text(b"if-shell"), Text(b"-F"), Text(b"1"), Commands(c"display-message x ; list-keys")],
            &[Text(b"bind-key"), Text(b"x"), Commands(c"display-message '%1'"), Text(b";"), Text(b"list-keys")],
        ];

        /// Every command-entry flag the queue and client ask lists about.
        const FLAGS: &[CmdEntryFlags] = &[
            CmdEntryFlags::START_SERVER,
            CmdEntryFlags::READ_ONLY,
            CmdEntryFlags::AFTER_HOOK,
            CmdEntryFlags::CLIENT_C_FLAG,
            CmdEntryFlags::CLIENT_T_FLAG,
            CmdEntryFlags::CLIENT_CAN_FAIL,
        ];

        /// FNV-1a: a fixed, dependency-free digest of the transcript.
        fn digest(bytes: &[u8]) -> u64 {
            bytes
                .iter()
                .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
                    // Wraps like C: FNV-1a multiplies modulo 2^64.
                    (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
                })
        }

        fn shown(text: &[u8]) -> String {
            text.escape_ascii()
                .to_string()
        }

        /// Group numbers in the order they were first seen.
        #[derive(Default)]
        struct Groups(HashMap<u32, usize>);

        impl Groups {
            fn name(&mut self, group: u32) -> usize {
                let next = self
                    .0
                    .len();
                *self
                    .0
                    .entry(group)
                    .or_insert(next)
            }
        }

        /// Server options holding the default `command-alias` plus one alias
        /// that expands to two commands.
        fn alias_options(core: &CoreState, options: &mut OptionStore) {
            let table = OPTIONS_TABLE
                .iter()
                .find(|entry| entry.name == "command-alias")
                .expect("command-alias is in the options table");
            options
                .set_default(core, table)
                .array_set(core, b"100", b"multi=display-message m1 ; display-message m2", false)
                .expect("the test alias is accepted");
        }

        // --- the representation-specific half of the harness ---

        /// A single parsed command, or the parse error.
        fn parse_one(words: &[&CStr]) -> Result<Command, String> {
            let values: Vec<ArgValue> = words
                .iter()
                .map(|word| ArgValue::from(*word))
                .collect();
            Command::parse(&values, Some(b"one.conf"), 11, 0).map_err(|cause| {
                cause
                    .escape_ascii()
                    .to_string()
            })
        }

        // --- end of the representation-specific half ---

        fn describe(out: &mut String, list: &CmdList, groups: &mut Groups) {
            for flags in [
                0,
                CMD_LIST_PRINT_ESCAPED,
                CMD_LIST_PRINT_NO_GROUPS,
                CMD_LIST_PRINT_ESCAPED | CMD_LIST_PRINT_NO_GROUPS,
            ] {
                writeln!(out, "  print {flags}: {}", shown(&list.print(flags))).unwrap();
            }
            for command in list.commands() {
                let file = command
                    .file()
                    .map_or_else(|| "(null)".to_owned(), |file| shown(file));
                writeln!(
                    out,
                    "  command {} group {} source {}:{} flags {}: {}",
                    shown(
                        command
                            .entry()
                            .name
                            .to_bytes()
                    ),
                    groups.name(command.group()),
                    file,
                    command.line(),
                    command.parse_flags(),
                    shown(&command.print()),
                )
                .unwrap();
            }
            let all: Vec<_> = FLAGS
                .iter()
                .map(|&flag| i32::from(list.all_have(flag)))
                .collect();
            let any: Vec<_> = FLAGS
                .iter()
                .map(|&flag| i32::from(list.any_have(flag)))
                .collect();
            writeln!(out, "  all {all:?} any {any:?}").unwrap();
        }

        /// The list, then its template copy, then the list again to show the
        /// copy left it alone.
        fn describe_with_copy(core: &CoreState, out: &mut String, list: &CmdList) {
            let mut groups = Groups::default();
            describe(out, list, &mut groups);
            let template = [BString::from(b"X"), BString::from(b"Y'")];
            let copy = list.copy_with_template(core, &template);
            writeln!(out, " copy:").unwrap();
            describe(out, &copy, &mut groups);
            writeln!(out, " after copy:").unwrap();
            describe(out, list, &mut groups);
        }

        fn record_result(core: &CoreState, out: &mut String, result: Result<Rc<CmdList>, ParseError>) {
            match result {
                Ok(list) => describe_with_copy(core, out, &list),
                Err(error) => writeln!(
                    out,
                    " error: {}",
                    error
                        .message()
                        .to_bytes()
                        .escape_ascii()
                )
                .unwrap(),
            }
        }

        fn record_sources(core: &CoreState, out: &mut String) {
            for &(flags, file, line) in INPUTS {
                for source in SOURCES {
                    let mut input = CommandParseInput {
                        flags,
                        file: file.map(|file| BString::from(file.to_bytes())),
                        line,
                        ..Default::default()
                    };
                    let result = CmdList::parse(core, source.to_bytes(), Some(&mut input));
                    writeln!(out, "source {flags} {:?}:", source).unwrap();
                    record_result(core, out, result);
                }
            }
        }

        fn record_argvs(core: &CoreState, out: &mut String) {
            for argv in ARGVS {
                let mut shown = Vec::new();
                let mut values = Vec::new();
                for word in *argv {
                    match word {
                        Text(bytes) => {
                            shown.push(
                                bytes
                                    .escape_ascii()
                                    .to_string(),
                            );
                            values.push(ArgValue::String(BString::from(*bytes)));
                        }
                        Commands(source) => {
                            shown.push(format!(
                                "{{ {} }}",
                                source
                                    .to_str()
                                    .unwrap()
                            ));
                            values.push(ArgValue::from(parsed(core, source)));
                        }
                    }
                }
                writeln!(out, "argv {shown:?}:").unwrap();
                let result = cmd_parse_from_arguments(core, &values, None);
                drop(values);
                record_result(core, out, result);
            }
        }

        fn record_single_commands(core: &CoreState, out: &mut String) {
            let cases: &[&[&CStr]] = &[
                &[],
                &[c"s"],
                &[c"nothing-like-this"],
                &[c"display-message", c"-Q"],
                &[c"kill-server", c"extra"],
                &[c"bind-key", c"-T"],
                &[c"list-keys", c"-T", c"root"],
                &[c"splitp", c"-h"],
            ];
            for words in cases {
                match parse_one(words) {
                    Err(cause) => writeln!(out, "one {words:?}: error {cause}").unwrap(),
                    Ok(command) => {
                        let mut list = CmdList::new(core);
                        list.append(command);
                        writeln!(out, "one {words:?}:").unwrap();
                        describe_with_copy(core, out, &list);
                    }
                }
            }
        }

        fn parsed(core: &CoreState, source: &CStr) -> Rc<CmdList> {
            let Ok(list) = CmdList::parse(core, source.to_bytes(), None) else {
                panic!("the test source parses");
            };
            list
        }

        fn parsed_owned(core: &CoreState, source: &CStr) -> CmdList {
            match Rc::try_unwrap(parsed(core, source)) {
                Ok(list) => list,
                Err(_) => panic!("the parsed list has no other owner"),
            }
        }

        fn record_list_operations(core: &CoreState, out: &mut String) {
            let mut groups = Groups::default();

            // append-all takes the commands into the target's group.
            let mut target = parsed_owned(core, c"display-message t1\ndisplay-message t2");
            let mut from = parsed_owned(core, c"list-keys\nkill-server ; lock-server");
            target.append_all(&mut from);
            writeln!(out, "append-all target:").unwrap();
            describe(out, &target, &mut groups);
            writeln!(out, "append-all source:").unwrap();
            describe(out, &from, &mut groups);

            // move keeps the moved groups, then gives the target a new one.
            let mut moved = parsed_owned(core, c"display-message m1\ndisplay-message m2");
            target.move_from(core, &mut moved);
            target.append(parse_one(&[c"list-buffers"]).unwrap());
            writeln!(out, "move target:").unwrap();
            describe(out, &target, &mut groups);
            writeln!(out, "move source:").unwrap();
            describe(out, &moved, &mut groups);

            // Appending to an emptied source uses the source's own group.
            let mut emptied = parsed_owned(core, c"display-message e");
            target.move_from(core, &mut emptied);
            emptied.append(parse_one(&[c"list-sessions"]).unwrap());
            emptied.append(parse_one(&[c"list-windows"]).unwrap());
            writeln!(out, "emptied source:").unwrap();
            describe(out, &emptied, &mut groups);

            writeln!(out, "final target:").unwrap();
            describe_with_copy(core, out, &target);
        }

        fn transcript() -> String {
            let _guard = global_options_guard();
            let core = crate::app::core::test_core();
            let mut out = String::new();
            {
                let mut options = core
                    .global_options()
                    .borrow_mut();
                alias_options(&core, &mut options);
            }
            record_sources(&core, &mut out);
            record_argvs(&core, &mut out);
            record_single_commands(&core, &mut out);
            record_list_operations(&core, &mut out);
            out
        }

        #[test]
        fn parse_print_copy_and_list_operations_match_the_recorded_transcript() {
            let transcript = transcript();
            assert_eq!(
                digest(transcript.as_bytes()),
                SNAPSHOT_HASH,
                "command transcript changed:\n{transcript}"
            );
        }
    }

    /// Every registry entry, in table order, pinned across the change of the
    /// entry and table representation: name, alias, argument spec, usage,
    /// source and target specs, flags, and whether it has a handler.
    mod registry {
        use std::ffi::CStr;
        use std::fmt::Write as _;

        use super::super::*;

        /// Recorded from the `static mut` pointer table with C string fields.
        const REGISTRY_HASH: u64 = 10_725_728_839_317_928_713;

        fn digest(bytes: &[u8]) -> u64 {
            bytes
                .iter()
                .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
                    // Wraps like C: FNV-1a multiplies modulo 2^64.
                    (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
                })
        }

        fn text(value: Option<&CStr>) -> String {
            value.map_or_else(
                || "(null)".to_owned(),
                |value| {
                    value
                        .to_bytes()
                        .escape_ascii()
                        .to_string()
                },
            )
        }

        fn describe_flag(out: &mut String, label: &str, flag: &CommandTargetSpec) {
            write!(
                out,
                " {label}={}/{}/{:#x}",
                flag.flag
                    .unwrap_or(0),
                flag.r#type as u32,
                flag.flags
                    .bits()
            )
            .unwrap();
        }

        /// Every entry has a handler now that `exec` is not optional.
        fn describe(out: &mut String, entry: &CommandEntry) {
            write!(
                out,
                "{} alias={} template={} lower={} upper={} cb={} usage={}",
                text(Some(entry.name)),
                text(entry.alias),
                text(Some(
                    entry
                        .args
                        .template
                )),
                entry
                    .args
                    .lower,
                entry
                    .args
                    .upper,
                entry
                    .args
                    .cb
                    .is_some(),
                text(Some(entry.usage)),
            )
            .unwrap();
            describe_flag(out, "source", &entry.source);
            describe_flag(out, "target", &entry.target);
            writeln!(
                out,
                " flags={:#x} exec=true",
                entry
                    .flags
                    .bits()
            )
            .unwrap();
        }

        fn transcript() -> String {
            let mut out = String::new();
            for entry in CMD_TABLE {
                describe(&mut out, entry);
            }
            out
        }

        #[test]
        fn every_entry_matches_the_recorded_registry() {
            let transcript = transcript();
            let hash = digest(transcript.as_bytes());
            assert_eq!(hash, REGISTRY_HASH, "registry changed ({hash}):\n{transcript}");
        }
    }
}
