use std::cell::OnceCell;
use std::collections::HashMap;
use std::ffi::CStr;
use std::hash::{BuildHasherDefault, Hasher};
use std::mem;
use std::rc::Rc;
use std::slice;
use std::sync::LazyLock;

use bstr::{BStr, BString};
use smallvec::SmallVec;

use crate::app::core::CoreState;
pub use crate::command::arguments::{ArgValue, ArgumentParseSpec};
use crate::command::arguments::{Args, ArgsCopyFrame, CommandPrinter, FlagRules};
pub use crate::command::cmd_find::{FindFlags, TargetKind};
use crate::command::cmd_queue::CmdCtx;
use crate::command::parser::CmdParseFlags;
use crate::error::IpcError;
pub use crate::mux::window::Pane;
use crate::terminal::tty_keys::MouseEvent;
use crate::terminal::utf8::Utf8State;

use crate::app::log::LogBytes;
use crate::command::arguments::args_escape;
use crate::command::cmd_attach_session::CMD_ATTACH_SESSION_ENTRY;
use crate::command::cmd_bind_key::CMD_BIND_KEY_ENTRY;
use crate::command::cmd_break_pane::CMD_BREAK_PANE_ENTRY;
use crate::command::cmd_capture_pane::{CMD_CAPTURE_PANE_ENTRY, CMD_CLEAR_HISTORY_ENTRY};
use crate::command::cmd_choose_tree::{
    CMD_CHOOSE_BUFFER_ENTRY, CMD_CHOOSE_CLIENT_ENTRY, CMD_CHOOSE_TREE_ENTRY, CMD_CUSTOMIZE_MODE_ENTRY,
    CMD_DISPLAY_PANES_ENTRY, CMD_SWITCH_MODE_ENTRY,
};
use crate::command::cmd_command_prompt::CMD_COMMAND_PROMPT_ENTRY;
use crate::command::cmd_confirm_before::CMD_CONFIRM_BEFORE_ENTRY;
use crate::command::cmd_copy_mode::{CMD_CLOCK_MODE_ENTRY, CMD_COPY_MODE_ENTRY};
use crate::command::cmd_detach_client::{CMD_DETACH_CLIENT_ENTRY, CMD_SUSPEND_CLIENT_ENTRY};
use crate::command::cmd_display_menu::{CMD_DISPLAY_MENU_ENTRY, CMD_DISPLAY_POPUP_ENTRY};
use crate::command::cmd_display_message::CMD_DISPLAY_MESSAGE_ENTRY;
use crate::command::cmd_find_window::CMD_FIND_WINDOW_ENTRY;
use crate::command::cmd_if_shell::CMD_IF_SHELL_ENTRY;
use crate::command::cmd_join_pane::{CMD_JOIN_PANE_ENTRY, CMD_MOVE_PANE_ENTRY};
use crate::command::cmd_kill_pane::CMD_KILL_PANE_ENTRY;
use crate::command::cmd_kill_server::{CMD_KILL_SERVER_ENTRY, CMD_START_SERVER_ENTRY};
use crate::command::cmd_kill_session::CMD_KILL_SESSION_ENTRY;
use crate::command::cmd_kill_window::{CMD_KILL_WINDOW_ENTRY, CMD_UNLINK_WINDOW_ENTRY};
use crate::command::cmd_list_buffers::CMD_LIST_BUFFERS_ENTRY;
use crate::command::cmd_list_clients::CMD_LIST_CLIENTS_ENTRY;
use crate::command::cmd_list_commands::CMD_LIST_COMMANDS_ENTRY;
use crate::command::cmd_list_keys::CMD_LIST_KEYS_ENTRY;
use crate::command::cmd_list_panes::CMD_LIST_PANES_ENTRY;
use crate::command::cmd_list_sessions::CMD_LIST_SESSIONS_ENTRY;
use crate::command::cmd_list_windows::CMD_LIST_WINDOWS_ENTRY;
use crate::command::cmd_load_buffer::CMD_LOAD_BUFFER_ENTRY;
use crate::command::cmd_lock_server::{CMD_LOCK_CLIENT_ENTRY, CMD_LOCK_SERVER_ENTRY, CMD_LOCK_SESSION_ENTRY};
use crate::command::cmd_move_window::{CMD_LINK_WINDOW_ENTRY, CMD_MOVE_WINDOW_ENTRY};
use crate::command::cmd_new_session::{CMD_HAS_SESSION_ENTRY, CMD_NEW_SESSION_ENTRY};
use crate::command::cmd_new_window::CMD_NEW_WINDOW_ENTRY;
use crate::command::cmd_paste_buffer::CMD_PASTE_BUFFER_ENTRY;
use crate::command::cmd_pipe_pane::CMD_PIPE_PANE_ENTRY;
use crate::command::cmd_refresh_client::CMD_REFRESH_CLIENT_ENTRY;
use crate::command::cmd_rename_session::CMD_RENAME_SESSION_ENTRY;
use crate::command::cmd_rename_window::CMD_RENAME_WINDOW_ENTRY;
use crate::command::cmd_resize_pane::CMD_RESIZE_PANE_ENTRY;
use crate::command::cmd_resize_window::CMD_RESIZE_WINDOW_ENTRY;
use crate::command::cmd_respawn_pane::CMD_RESPAWN_PANE_ENTRY;
use crate::command::cmd_respawn_window::CMD_RESPAWN_WINDOW_ENTRY;
use crate::command::cmd_rotate_window::CMD_ROTATE_WINDOW_ENTRY;
use crate::command::cmd_run_shell::CMD_RUN_SHELL_ENTRY;
use crate::command::cmd_save_buffer::{CMD_SAVE_BUFFER_ENTRY, CMD_SHOW_BUFFER_ENTRY};
use crate::command::cmd_select_layout::{
    CMD_NEXT_LAYOUT_ENTRY, CMD_PREVIOUS_LAYOUT_ENTRY, CMD_SELECT_LAYOUT_ENTRY,
};
use crate::command::cmd_select_pane::{CMD_LAST_PANE_ENTRY, CMD_SELECT_PANE_ENTRY};
use crate::command::cmd_select_window::{
    CMD_LAST_WINDOW_ENTRY, CMD_NEXT_WINDOW_ENTRY, CMD_PREVIOUS_WINDOW_ENTRY, CMD_SELECT_WINDOW_ENTRY,
};
use crate::command::cmd_send_keys::{CMD_SEND_KEYS_ENTRY, CMD_SEND_PREFIX_ENTRY};
use crate::command::cmd_server_access::CMD_SERVER_ACCESS_ENTRY;
use crate::command::cmd_set_buffer::{CMD_DELETE_BUFFER_ENTRY, CMD_SET_BUFFER_ENTRY};
use crate::command::cmd_set_environment::CMD_SET_ENVIRONMENT_ENTRY;
use crate::command::cmd_set_option::{CMD_SET_HOOK_ENTRY, CMD_SET_OPTION_ENTRY, CMD_SET_WINDOW_OPTION_ENTRY};
use crate::command::cmd_show_environment::CMD_SHOW_ENVIRONMENT_ENTRY;
use crate::command::cmd_show_messages::CMD_SHOW_MESSAGES_ENTRY;
use crate::command::cmd_show_options::{
    CMD_SHOW_HOOKS_ENTRY, CMD_SHOW_OPTIONS_ENTRY, CMD_SHOW_WINDOW_OPTIONS_ENTRY,
};
use crate::command::cmd_show_prompt_history::{CMD_CLEAR_PROMPT_HISTORY_ENTRY, CMD_SHOW_PROMPT_HISTORY_ENTRY};
use crate::command::cmd_source_file::CMD_SOURCE_FILE_ENTRY;
use crate::command::cmd_split_window::{CMD_NEW_PANE_ENTRY, CMD_SPLIT_WINDOW_ENTRY};
use crate::command::cmd_swap_pane::CMD_SWAP_PANE_ENTRY;
use crate::command::cmd_swap_window::CMD_SWAP_WINDOW_ENTRY;
use crate::command::cmd_switch_client::CMD_SWITCH_CLIENT_ENTRY;
use crate::command::cmd_unbind_key::CMD_UNBIND_KEY_ENTRY;
use crate::command::cmd_wait_for::CMD_WAIT_FOR_ENTRY;
use crate::error::{Code, CommandError, Error};

/// One parsed command: its table entry, its arguments and where it was read.
///
/// Queue items retain its [`CmdList`] and lend immutable commands to handlers;
/// a shared list is never changed (see [`CmdList`]).
pub struct Command {
    entry: &'static CommandEntry,
    args: Args,
    /// The group of the list the command was appended to.
    group: u32,
    /// Shared by the commands read from one source and by their copies.
    file: Option<Rc<[u8]>>,
    line: u32,
    parse_flags: CmdParseFlags,
}

impl Command {
    /// A command that is in no list yet.
    pub(crate) fn new(
        entry: &'static CommandEntry,
        args: Args,
        file: Option<Rc<[u8]>>,
        line: u32,
        parse_flags: CmdParseFlags,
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

    #[inline]
    #[must_use]
    pub fn entry(&self) -> &'static CommandEntry {
        self.entry
    }

    pub(crate) fn args(&self) -> &Args {
        &self.args
    }

    pub(crate) fn parse_flags(&self) -> CmdParseFlags {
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
            .as_deref()
            .map(BStr::new)
    }

    /// The line the command was read from.
    #[inline]
    #[must_use]
    pub(crate) fn line(&self) -> u32 {
        self.line
    }

    /// The command as it is typed: the name, then the arguments if any.
    pub(crate) fn print(&self, utf8: &Utf8State) -> Vec<u8> {
        CommandPrinter::command(self, utf8)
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
    commands: SmallVec<[Command; 1]>,
    utf8: Rc<Utf8State>,
    /// Unflagged text shared by argument readers; exclusive mutators clear it whenever commands change.
    printed: OnceCell<BString>,
}

impl CmdList {
    /// An empty list with a group of its own.
    #[must_use]
    pub(crate) fn new(core: &CoreState) -> Self {
        CmdList {
            group: core
                .command_state()
                .take_list_group(),
            commands: SmallVec::new(),
            utf8: Rc::clone(core.utf8()),
            printed: OnceCell::new(),
        }
    }

    #[inline]
    #[must_use]
    pub fn commands(&self) -> &[Command] {
        &self.commands
    }

    pub(super) fn utf8(&self) -> &Utf8State {
        &self.utf8
    }

    /// Starts a fresh group for future appends without changing any existing command's group.
    pub(crate) fn start_group(&mut self, core: &CoreState) {
        self.group = core
            .command_state()
            .take_list_group();
    }

    /// Adds `command` to the end, in this list's group.
    pub fn append(&mut self, mut command: Command) {
        self.printed = OnceCell::new();
        command.group = self.group;
        self.commands
            .push(command);
    }

    /// Parses into the final command slot, publishing it and clearing cached text only on success.
    /// A refusal removes the unfinished slot without changing existing commands or their group;
    /// refusals keep the command and argument error kinds.
    ///
    /// `file` is shared by all the commands read from one source and is already
    /// cut at its first NUL, as the parse input defines it.
    /// Argument parsing moves accepted values out of `values`; the name and flag words stay borrowed.
    // Keep the command transaction out of the tree walk's hot loop.
    #[inline(never)]
    pub(crate) fn parse_append(
        &mut self,
        values: &mut [ArgValue],
        file: Option<Rc<[u8]>>,
        line: u32,
        parse_flags: CmdParseFlags,
    ) -> crate::error::Result<()> {
        let (entry, rules) = Command::parse_entry(values)?;
        let index = self
            .commands
            .len();
        self.commands
            .push(Command::new(entry, Args::default(), file, line, parse_flags));
        let command = &mut self.commands[index];
        command.group = self.group;
        if let Err(cause) = command.parse_arguments(values, rules) {
            self.commands
                .truncate(index);
            return Err(cause);
        }
        self.printed = OnceCell::new();
        Ok(())
    }

    /// Moves every command of `from` to the end, into this list's group.
    pub fn append_all(&mut self, from: &mut CmdList) {
        for command in &mut from.commands {
            command.group = self.group;
        }
        self.take_commands(from);
    }

    /// Moves `from`'s commands to the end. A list that is still empty takes
    /// over `from`'s buffer instead of copying into its own.
    fn take_commands(&mut self, from: &mut CmdList) {
        self.printed = OnceCell::new();
        from.printed = OnceCell::new();
        if self
            .commands
            .is_empty()
        {
            mem::swap(&mut self.commands, &mut from.commands);
        } else {
            self.commands
                .append(&mut from.commands);
        }
    }

    /// A copy with `%1`, `%2`… replaced by `words`. The copy's groups are new
    /// but split the commands where the original's did.
    pub(crate) fn copy_with_template(&self, core: &CoreState, words: &[BString]) -> CmdList {
        TemplateCopier::new(core, words).copy(self)
    }

    /// The commands joined by ` ; `, or by ` ;; ` where the group changes
    /// unless [`CmdListPrint::NO_GROUPS`] is given;
    /// [`CmdListPrint::ESCAPED`] escapes the semicolons.
    pub fn print(&self, flags: CmdListPrint) -> Vec<u8> {
        CommandPrinter::list(self, flags)
    }

    /// The unflagged printed bytes, retained so argument values can borrow the same text.
    pub(crate) fn printed_text(&self) -> &BStr {
        BStr::new(
            self.printed
                .get_or_init(|| BString::from(self.print(CmdListPrint::empty())))
                .as_slice(),
        )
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

    fn drain_commands(&mut self, pending: &mut Vec<Rc<CmdList>>) {
        self.printed = OnceCell::new();
        // Step 1: detach child lists without moving the commands themselves.
        for command in self
            .commands
            .iter_mut()
        {
            command
                .args
                .drain_command_lists(pending);
        }
        // Step 2: all list edges are pending now, so clearing commands cannot recurse.
        self.commands
            .clear();
    }
}

impl Drop for CmdList {
    fn drop(&mut self) {
        let mut pending = Vec::new();
        self.drain_commands(&mut pending);
        while let Some(mut list) = pending.pop() {
            if let Some(list) = Rc::get_mut(&mut list) {
                list.drain_commands(&mut pending);
            } else if Rc::strong_count(&list) == 1 {
                // Weak observers forbid in-place access but do not prevent extraction.
                let mut list = Rc::try_unwrap(list)
                    .ok()
                    .expect("the pending list has one strong owner");
                list.drain_commands(&mut pending);
            }
            // Empty shells cannot descend; shared edges only lose this strong reference.
        }
    }
}

/// A list being copied: how far its source has been read, and the copy so far.
struct ListCopy<'a> {
    commands: slice::Iter<'a, Command>,
    previous_group: u32,
    copy: Rc<CmdList>,
}

impl<'a> ListCopy<'a> {
    fn new(core: &CoreState, source: &'a CmdList) -> Self {
        crate::log_debug!("cmd_list_copy: {}", LogBytes(&source.print(CmdListPrint::empty())));
        let mut copy = Rc::new(CmdList::new(core));
        let destination = Rc::get_mut(&mut copy).expect("a new list copy has one owner");
        destination
            .commands
            .reserve(
                source
                    .commands
                    .len(),
            );
        Self {
            commands: source
                .commands
                .iter(),
            previous_group: source.group,
            copy,
        }
    }

    /// The active command was appended before copying its arguments or descending into a child.
    fn args_mut(&mut self) -> &mut Args {
        let copy = Rc::get_mut(&mut self.copy).expect("a list copy is unique until handed to its parent");
        let command = copy
            .commands
            .last_mut()
            .expect("the active command is the list copy's last command");
        &mut command.args
    }
}

/// A command whose arguments are being copied, suspended at each `{ }` block.
struct CommandCopy<'a> {
    args: ArgsCopyFrame<'a>,
}

/// DFS preorder allocates groups; a suspended Args copy receives each finished child.
///
/// Every list but the innermost waits on exactly one command, so `commands` is as long as
/// `lists` while the innermost list has a command in progress and one shorter otherwise.
/// Command frame `i` belongs to list frame `i` and writes to its last command's arguments.
/// Each list copy has one owner until it is finished and handed to its parent command.
/// Two small stacks keep each level's push and pop to the state it needs.
struct TemplateCopier<'a> {
    core: &'a CoreState,
    words: &'a [BString],
    lists: Vec<ListCopy<'a>>,
    commands: Vec<CommandCopy<'a>>,
}

impl<'a> TemplateCopier<'a> {
    fn new(core: &'a CoreState, words: &'a [BString]) -> Self {
        Self {
            core,
            words,
            lists: Vec::new(),
            commands: Vec::new(),
        }
    }

    fn copy(mut self, source: &'a CmdList) -> CmdList {
        self.lists
            .push(ListCopy::new(self.core, source));
        loop {
            // Step 1: the innermost command goes on to its next block, or is complete.
            if self
                .commands
                .len()
                == self
                    .lists
                    .len()
            {
                let command = self
                    .commands
                    .last_mut()
                    .expect("the innermost list has a command in progress");
                let list = self
                    .lists
                    .last_mut()
                    .expect("the command's list is active");
                if let Some(child) = command
                    .args
                    .next_child(list.args_mut(), self.words)
                {
                    self.lists
                        .push(ListCopy::new(self.core, child));
                    continue;
                }
                self.commands
                    .pop()
                    .expect("active command just finished");
                continue;
            }

            // Step 2: the innermost list starts its next command, in a new group where the source's changes.
            let list = self
                .lists
                .last_mut()
                .expect("copy has an active list");
            if let Some(command) = list
                .commands
                .next()
            {
                let copy =
                    Rc::get_mut(&mut list.copy).expect("a list copy is unique until handed to its parent");
                if command.group != list.previous_group {
                    copy.group = self
                        .core
                        .command_state()
                        .take_list_group();
                    list.previous_group = command.group;
                }
                // As in C, the copy keeps the source position but not the parse flags.
                copy.append(Command::new(
                    command.entry,
                    Args::default(),
                    command
                        .file
                        .clone(),
                    command.line,
                    CmdParseFlags::empty(),
                ));
                self.commands
                    .push(CommandCopy {
                        args: ArgsCopyFrame::new(&command.args, list.args_mut(), self.words),
                    });
                continue;
            }

            // Step 3: the finished list returns to the command waiting on it, if any.
            let finished = self
                .lists
                .pop()
                .expect("active list just finished")
                .copy;
            crate::log_debug!("cmd_list_copy: {}", LogBytes(&finished.print(CmdListPrint::empty())));
            let Some(parent) = self
                .commands
                .last_mut()
            else {
                return Rc::try_unwrap(finished)
                    .ok()
                    .expect("the root list copy was never shared");
            };
            let list = self
                .lists
                .last_mut()
                .expect("the parent command's list is active");
            parent
                .args
                .accept(list.args_mut(), ArgValue::from(finished));
        }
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

/// What a command handler gives back to the queue. Reporting a failure (tmux `cmdq_error`) is the handler's own
/// step; `Err` only fails the command (tmux `CMD_RETURN_ERROR`).
pub(crate) type CmdResult = Result<CmdFlow, crate::error::Error>;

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

bitflags::bitflags! {
    /// How [`CmdList::print`] joins the commands.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct CmdListPrint: u8 {
        /// Escape the separating semicolons (`\;`), as `list-keys` prints them.
        const ESCAPED = 0x1;
        /// Join every command with ` ; `, ignoring group boundaries.
        const NO_GROUPS = 0x2;
    }
}
/// Every command, in the order `list-commands` prints them and name lookup
/// walks them.
pub static CMD_TABLE: [&CommandEntry; 92] = [
    &CMD_ATTACH_SESSION_ENTRY,
    &CMD_BIND_KEY_ENTRY,
    &CMD_BREAK_PANE_ENTRY,
    &CMD_CAPTURE_PANE_ENTRY,
    &CMD_CHOOSE_BUFFER_ENTRY,
    &CMD_CHOOSE_CLIENT_ENTRY,
    &CMD_CHOOSE_TREE_ENTRY,
    &CMD_CLEAR_HISTORY_ENTRY,
    &CMD_CLEAR_PROMPT_HISTORY_ENTRY,
    &CMD_CLOCK_MODE_ENTRY,
    &CMD_COMMAND_PROMPT_ENTRY,
    &CMD_CONFIRM_BEFORE_ENTRY,
    &CMD_COPY_MODE_ENTRY,
    &CMD_CUSTOMIZE_MODE_ENTRY,
    &CMD_DELETE_BUFFER_ENTRY,
    &CMD_DETACH_CLIENT_ENTRY,
    &CMD_DISPLAY_MENU_ENTRY,
    &CMD_DISPLAY_MESSAGE_ENTRY,
    &CMD_DISPLAY_POPUP_ENTRY,
    &CMD_DISPLAY_PANES_ENTRY,
    &CMD_FIND_WINDOW_ENTRY,
    &CMD_HAS_SESSION_ENTRY,
    &CMD_IF_SHELL_ENTRY,
    &CMD_JOIN_PANE_ENTRY,
    &CMD_KILL_PANE_ENTRY,
    &CMD_KILL_SERVER_ENTRY,
    &CMD_KILL_SESSION_ENTRY,
    &CMD_KILL_WINDOW_ENTRY,
    &CMD_LAST_PANE_ENTRY,
    &CMD_LAST_WINDOW_ENTRY,
    &CMD_LINK_WINDOW_ENTRY,
    &CMD_LIST_BUFFERS_ENTRY,
    &CMD_LIST_CLIENTS_ENTRY,
    &CMD_LIST_COMMANDS_ENTRY,
    &CMD_LIST_KEYS_ENTRY,
    &CMD_LIST_PANES_ENTRY,
    &CMD_LIST_SESSIONS_ENTRY,
    &CMD_LIST_WINDOWS_ENTRY,
    &CMD_LOAD_BUFFER_ENTRY,
    &CMD_LOCK_CLIENT_ENTRY,
    &CMD_LOCK_SERVER_ENTRY,
    &CMD_LOCK_SESSION_ENTRY,
    &CMD_MOVE_PANE_ENTRY,
    &CMD_MOVE_WINDOW_ENTRY,
    &CMD_NEW_PANE_ENTRY,
    &CMD_NEW_SESSION_ENTRY,
    &CMD_NEW_WINDOW_ENTRY,
    &CMD_NEXT_LAYOUT_ENTRY,
    &CMD_NEXT_WINDOW_ENTRY,
    &CMD_PASTE_BUFFER_ENTRY,
    &CMD_PIPE_PANE_ENTRY,
    &CMD_PREVIOUS_LAYOUT_ENTRY,
    &CMD_PREVIOUS_WINDOW_ENTRY,
    &CMD_REFRESH_CLIENT_ENTRY,
    &CMD_RENAME_SESSION_ENTRY,
    &CMD_RENAME_WINDOW_ENTRY,
    &CMD_RESIZE_PANE_ENTRY,
    &CMD_RESIZE_WINDOW_ENTRY,
    &CMD_RESPAWN_PANE_ENTRY,
    &CMD_RESPAWN_WINDOW_ENTRY,
    &CMD_ROTATE_WINDOW_ENTRY,
    &CMD_RUN_SHELL_ENTRY,
    &CMD_SAVE_BUFFER_ENTRY,
    &CMD_SELECT_LAYOUT_ENTRY,
    &CMD_SELECT_PANE_ENTRY,
    &CMD_SELECT_WINDOW_ENTRY,
    &CMD_SEND_KEYS_ENTRY,
    &CMD_SEND_PREFIX_ENTRY,
    &CMD_SERVER_ACCESS_ENTRY,
    &CMD_SET_BUFFER_ENTRY,
    &CMD_SET_ENVIRONMENT_ENTRY,
    &CMD_SET_HOOK_ENTRY,
    &CMD_SET_OPTION_ENTRY,
    &CMD_SET_WINDOW_OPTION_ENTRY,
    &CMD_SHOW_BUFFER_ENTRY,
    &CMD_SHOW_ENVIRONMENT_ENTRY,
    &CMD_SHOW_HOOKS_ENTRY,
    &CMD_SHOW_MESSAGES_ENTRY,
    &CMD_SHOW_OPTIONS_ENTRY,
    &CMD_SHOW_PROMPT_HISTORY_ENTRY,
    &CMD_SHOW_WINDOW_OPTIONS_ENTRY,
    &CMD_SOURCE_FILE_ENTRY,
    &CMD_SPLIT_WINDOW_ENTRY,
    &CMD_START_SERVER_ENTRY,
    &CMD_SUSPEND_CLIENT_ENTRY,
    &CMD_SWAP_PANE_ENTRY,
    &CMD_SWAP_WINDOW_ENTRY,
    &CMD_SWITCH_CLIENT_ENTRY,
    &CMD_SWITCH_MODE_ENTRY,
    &CMD_UNBIND_KEY_ENTRY,
    &CMD_UNLINK_WINDOW_ENTRY,
    &CMD_WAIT_FOR_ENTRY,
];

/// The registry's derived parse rules stay beside the entry, not in each parsed command.
#[derive(Clone, Copy)]
struct RegisteredCommand {
    entry: &'static CommandEntry,
    flag_rules: FlagRules,
}

impl RegisteredCommand {
    const fn new(entry: &'static CommandEntry) -> Self {
        Self {
            entry,
            flag_rules: FlagRules::new(
                entry
                    .args
                    .template,
            ),
        }
    }
}

// Const construction keeps every command literal and its template as the only source of rules.
static REGISTERED_COMMANDS: [RegisteredCommand; CMD_TABLE.len()] = {
    let mut commands = [RegisteredCommand::new(CMD_TABLE[0]); CMD_TABLE.len()];
    let mut index = 1;
    while index < commands.len() {
        commands[index] = RegisteredCommand::new(CMD_TABLE[index]);
        index += 1;
    }
    commands
};

/// Every full name and alias that resolves, with the entry [`scan_table`] finds for it.
///
/// Configurations spell commands out or use an alias, so nearly every lookup is one probe here;
/// only abbreviations and refusals walk the table.
static SPELLINGS: LazyLock<
    HashMap<&'static [u8], &'static RegisteredCommand, BuildHasherDefault<SpellingHasher>>,
> = LazyLock::new(|| {
    let mut spellings = HashMap::default();
    for entry in CMD_TABLE {
        for spelling in [Some(entry.name), entry.alias]
            .into_iter()
            .flatten()
        {
            let spelling = spelling.to_bytes();
            if let Ok(found) = scan_table(spelling) {
                spellings.insert(spelling, found);
            }
        }
    }
    spellings
});

/// FxHash-style word-at-a-time hashing for [`SPELLINGS`]. Its keys are fixed, so an
/// untrusted name can only probe them, and SipHash's flooding resistance would only cost time.
#[derive(Default)]
struct SpellingHasher(u64);

impl SpellingHasher {
    fn mix_word(&mut self, word: u64) {
        self.0 = (self
            .0
            .rotate_left(5)
            ^ word)
            .wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

impl Hasher for SpellingHasher {
    fn write(&mut self, bytes: &[u8]) {
        let (words, tail) = bytes.as_chunks::<8>();
        for &word in words {
            self.mix_word(u64::from_le_bytes(word));
        }
        if !tail.is_empty() {
            let mut word = 0;
            for (index, byte) in tail
                .iter()
                .enumerate()
            {
                word |= u64::from(*byte) << (index * 8);
            }
            self.mix_word(word);
        }
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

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
pub(crate) fn cmd_unpack_argv(buffer: &[u8], argc: i32) -> crate::error::Result<Vec<BString>> {
    if argc == 0 {
        return Ok(Vec::new());
    }
    if !(0..=1000).contains(&argc) {
        return Err(IpcError::CommandArgvInvalid.into());
    }

    let mut rest: &[u8] = buffer;
    let mut words = Vec::with_capacity(argc as usize);
    for _ in 0..argc {
        if rest.is_empty() {
            return Err(IpcError::CommandArgvInvalid.into());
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
pub(crate) fn cmd_stringify_words<'a>(utf8: &Utf8State, words: impl IntoIterator<Item = &'a [u8]>) -> BString {
    let mut line = Vec::new();
    for (index, word) in words
        .into_iter()
        .enumerate()
    {
        let escaped = args_escape(utf8, word);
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
/// only one name. Refusals retain the raw name and ordered candidates.
pub(crate) fn cmd_find(name: &[u8]) -> crate::error::Result<&'static CommandEntry> {
    registered_command(name).map(|registered| registered.entry)
}

fn registered_command(name: &[u8]) -> crate::error::Result<&'static RegisteredCommand> {
    match SPELLINGS.get(name) {
        Some(&found) => Ok(found),
        None => scan_table(name),
    }
}

/// [`cmd_find`] as C wrote it: one walk of the table in listing order.
fn scan_table(name: &[u8]) -> crate::error::Result<&'static RegisteredCommand> {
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
    for registered in &REGISTERED_COMMANDS {
        let entry = registered.entry;
        if entry
            .alias
            .is_some_and(|alias| alias.to_bytes() == name)
        {
            ambiguous = false;
            found = Some(registered);
            break;
        }
        if is_prefix(entry) {
            ambiguous |= found.is_some();
            found = Some(registered);
            if entry
                .name
                .to_bytes()
                == name
            {
                break;
            }
        }
    }

    // Step 2: the refusal. C listed the candidates in an 8192-byte buffer,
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
        let candidates = BString::from(candidates.join(&[0][..]));
        return Err(CommandError::SyntaxCommandAmbiguous {
            name: BString::from(name),
            candidates,
        }
        .into());
    }
    found.ok_or_else(|| {
        CommandError::SyntaxCommandUnknown {
            name: BString::from(name),
        }
        .into()
    })
}
impl Command {
    fn parse_entry(values: &[ArgValue]) -> crate::error::Result<(&'static CommandEntry, &'static FlagRules)> {
        let Some(ArgValue::String(name)) = values.first() else {
            return Err(CommandError::SyntaxCommandMissing.into());
        };
        registered_command(name.as_slice()).map(|registered| (registered.entry, &registered.flag_rules))
    }

    fn parse_arguments(&mut self, values: &mut [ArgValue], rules: &FlagRules) -> crate::error::Result<()> {
        let entry = self.entry;
        let name = entry
            .name
            .to_bytes();
        entry
            .args
            .parse_into(
                rules,
                &mut self.args,
                values,
                name,
                entry
                    .usage
                    .to_bytes(),
            )
            .map_err(|cause| {
                if matches!(cause.code(), Code::Command(CommandError::ArgumentsUsage { .. })) {
                    cause
                } else {
                    Error::from(CommandError::ArgumentsCommand {
                        name: BString::from(name),
                        cause: Box::new(cause),
                    })
                }
            })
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
        if mouse.status_at == Some(0) && y >= mouse.status_lines {
            y -= mouse.status_lines;
        }

        // C compared the positions as `int`; inside the pane they are at least
        // its offset, so the differences below are the positions in the pane.
        let (x, y) = (x as i32, y as i32);
        let position = self.position();
        let size = self.size();
        if x < position.x || x >= position.x + size.width as i32 {
            return None;
        }
        if y < position.y || y >= position.y + size.height as i32 {
            return None;
        }
        Some(((x - position.x) as u32, (y - position.y) as u32))
    }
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
pub(crate) mod test_support {
    use super::*;

    /// A command parsed outside any list, with [`CmdList::parse_append`]'s rules, for tests and
    /// benchmarks that assemble lists bottom-up.
    pub(crate) fn parse_command(
        values: &mut [ArgValue],
        file: Option<Rc<[u8]>>,
        line: u32,
        parse_flags: CmdParseFlags,
    ) -> crate::error::Result<Command> {
        let (entry, rules) = Command::parse_entry(values)?;
        let mut command = Command::new(entry, Args::default(), file, line, parse_flags);
        command.parse_arguments(values, rules)?;
        Ok(command)
    }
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
    use crate::command::parser::CmdParseFlags;
    use crate::error::Message;
    use crate::platform::compat::vis::{VisFlags, strvisx_into};

    use bstr::{BStr, BString};

    use super::test_support::parse_command;
    use super::{CMD_TABLE, Command, cmd_log_argv};

    const CHILD_ENV: &str = "SOMA_CMD_LOG_ARGV_CHILD";
    const CHILD_TEST: &str = "command::cmd::tests::capture_child";
    const LOG_PREFIX: &str = "tmux-cmd-log-argv-";

    /// Given cached target lists, when parsing fails at any stage, then commands, groups and cache stay intact.
    #[test]
    fn parse_errors() {
        use super::{ArgValue, CmdList, Code, CommandError, Rc};

        let core = crate::app::core::test_support::test_core();
        let block = Rc::new(CmdList::new(&core));
        let cases: Vec<(Vec<ArgValue>, Vec<u8>)> = vec![
            (vec![], b"no command".to_vec()),
            (
                vec![ArgValue::from(c"missing-command"), ArgValue::from(c"-!")],
                b"unknown command: missing-command".to_vec(),
            ),
            (
                vec![ArgValue::from(c"kill-server"), ArgValue::from(c"-!")],
                b"command kill-server: invalid flag -!".to_vec(),
            ),
            (
                vec![ArgValue::from(c"kill-server"), ArgValue::from(c"-z")],
                b"command kill-server: unknown flag -z".to_vec(),
            ),
            (
                vec![ArgValue::from(c"list-keys"), ArgValue::from(c"-T")],
                b"command list-keys: -T expects an argument".to_vec(),
            ),
            (
                vec![ArgValue::from(c"list-keys"), ArgValue::from(c"-T"), ArgValue::from(Rc::clone(&block))],
                b"command list-keys: -T argument must be a string".to_vec(),
            ),
            (
                vec![ArgValue::from(c"if-shell"), ArgValue::from(Rc::clone(&block))],
                b"command if-shell: argument 1 must be \"string\"".to_vec(),
            ),
            (
                vec![ArgValue::from(c"if-shell")],
                b"command if-shell: too few arguments (need at least 2)".to_vec(),
            ),
            (
                vec![ArgValue::from(c"kill-server"), ArgValue::from(c"extra")],
                b"command kill-server: too many arguments (need at most 0)".to_vec(),
            ),
            (
                vec![ArgValue::from(c"kill-server"), ArgValue::from(Rc::clone(&block))],
                b"command kill-server: argument 1 must be \"string\"".to_vec(),
            ),
            (
                vec![ArgValue::from(c"if"), ArgValue::from(c"-?")],
                b"usage: if-shell [-bF] [-t target-pane] shell-command command [command]".to_vec(),
            ),
        ];
        for count in [0, 1, 2] {
            let mut list = CmdList::new(&core);
            for _ in 0..count {
                list.append(
                    parse_command(&mut [ArgValue::from(c"kill-server")], None, 7, Default::default()).unwrap(),
                );
            }
            let printed = list
                .printed_text()
                .to_vec();
            let cache = list
                .printed
                .get()
                .unwrap()
                .as_ptr();
            let group = list.group;
            for (values, expected) in &cases {
                let mut values = values.clone();
                let result = list.parse_append(&mut values, None, 11, Default::default());
                let error = result.unwrap_err();
                assert_eq!(error.message(), *expected);
                if expected.starts_with(b"usage:") {
                    assert!(matches!(error.code(), Code::Command(CommandError::ArgumentsUsage { .. })));
                } else if expected.starts_with(b"command ") {
                    assert!(matches!(error.code(), Code::Command(CommandError::ArgumentsCommand { .. })));
                }
                assert_eq!(
                    list.commands()
                        .len(),
                    count
                );
                assert_eq!(list.group, group);
                assert!(
                    list.commands()
                        .iter()
                        .all(|command| command.group() == group && command.line() == 7)
                );
                assert_eq!(
                    list.printed
                        .get()
                        .unwrap()
                        .as_ptr(),
                    cache
                );
                assert_eq!(list.printed_text(), printed);
            }
            list.start_group(&core);
            assert_eq!(
                list.printed
                    .get()
                    .unwrap()
                    .as_ptr(),
                cache
            );
            list.parse_append(
                &mut [ArgValue::from(c"send-keys"), ArgValue::from(c"tail")],
                Some(Rc::from(b"origin.conf".as_slice())),
                13,
                CmdParseFlags::NO_ALIAS,
            )
            .unwrap();
            assert!(
                list.printed
                    .get()
                    .is_none()
            );
            let command = &list.commands()[count];
            assert_eq!(command.group(), list.group);
            assert_ne!(command.group(), group);
            assert_eq!(command.file(), Some(BStr::new(b"origin.conf")));
            assert_eq!(command.line(), 13);
            assert_eq!(command.parse_flags(), CmdParseFlags::NO_ALIAS);
            let expected = if count == 0 {
                b"send-keys tail".to_vec()
            } else {
                [printed.as_slice(), b" ;; send-keys tail"].concat()
            };
            assert_eq!(list.printed_text(), expected);
        }
    }

    /// Given raw keys across word boundaries and prior state, when hashed, then the zero-padded values match.
    #[test]
    fn spelling_hash() {
        use std::hash::Hasher;

        use super::SpellingHasher;

        let bytes = b"\0\xff\x80abcdefghijklmnopqrstuv";
        for length in 0..=bytes.len() {
            for seed in [0, u64::MAX] {
                let key = &bytes[..length];
                let mut expected = seed;
                for chunk in key.chunks(8) {
                    let mut word = [0; 8];
                    word[..chunk.len()].copy_from_slice(chunk);
                    expected =
                        (expected.rotate_left(5) ^ u64::from_le_bytes(word)).wrapping_mul(0x517c_c1b7_2722_0a95);
                }
                let mut hasher = SpellingHasher(seed);
                hasher.write(key);
                assert_eq!(hasher.finish(), expected, "length {length}, seed {seed}");
            }
        }
    }

    /// Given cached lists, when appending or moving all commands, then both caches refresh on either Vec path.
    #[test]
    fn cache_transfers() {
        use super::{ArgValue, CmdList};
        let core = crate::app::core::test_support::test_core();
        for new_group in [false, true] {
            for empty in [false, true] {
                let mut target = CmdList::new(&core);
                if !empty {
                    target.append(
                        parse_command(&mut [ArgValue::from(c"kill-server")], None, 0, Default::default())
                            .unwrap(),
                    );
                }
                let mut source = CmdList::new(&core);
                source.append(
                    parse_command(&mut [ArgValue::from(c"list-sessions")], None, 0, Default::default()).unwrap(),
                );
                assert_eq!(target.printed_text(), if empty { b"".as_slice() } else { b"kill-server" });
                assert_eq!(source.printed_text(), b"list-sessions");
                if new_group {
                    target.start_group(&core);
                }
                target.append_all(&mut source);
                let expected: &[u8] = match (empty, new_group) {
                    (true, _) => b"list-sessions",
                    (false, false) => b"kill-server ; list-sessions",
                    (false, true) => b"kill-server ;; list-sessions",
                };
                assert_eq!(target.printed_text(), expected);
                assert_eq!(source.printed_text(), b"");
            }
        }
    }

    /// Given empty, singleton and larger lists, when appended with or without a new group, then command order
    /// and groups survive.
    #[test]
    fn list_sizes() {
        use super::{CMD_SEND_KEYS_ENTRY, CmdList};
        let core = crate::app::core::test_support::test_core();
        let command =
            |line| Command::new(&CMD_SEND_KEYS_ENTRY, Default::default(), None, line, Default::default());
        for target_count in [0, 1, 2, 32] {
            for source_count in [0, 1, 2, 32] {
                for new_group in [false, true] {
                    let mut target = CmdList::new(&core);
                    let mut source = CmdList::new(&core);
                    let target_group = target.group;
                    let source_group = source.group;
                    for line in 0..target_count {
                        target.append(command(line));
                    }
                    for line in 100..100 + source_count {
                        source.append(command(line));
                    }

                    if new_group {
                        target.start_group(&core);
                        assert_ne!(target.group, target_group);
                        assert_ne!(target.group, source_group);
                    }
                    let appended_group = target.group;
                    target.append_all(&mut source);
                    assert!(
                        source
                            .commands()
                            .is_empty()
                    );
                    for moved in target.commands() {
                        let expected = if moved.line() < 100 {
                            target_group
                        } else {
                            appended_group
                        };
                        assert_eq!(moved.group(), expected);
                    }
                    let next_group = target.group;
                    target.append(command(999));
                    let commands = target.commands();
                    let lines: Vec<_> = commands
                        .iter()
                        .map(Command::line)
                        .collect();
                    let expected: Vec<_> = (0..target_count)
                        .chain(100..100 + source_count)
                        .chain([999])
                        .collect();
                    assert_eq!(lines, expected);
                    let tail = commands
                        .last()
                        .unwrap();
                    assert_eq!(tail.group(), next_group);
                    source.append(command(1000));
                    assert_eq!(source.commands()[0].group(), source_group);
                }
            }
        }
    }

    mod deep_stack {
        use super::super::test_support::parse_command;
        use super::super::*;
        use crate::command::arguments::ArgString;
        use crate::error::Message;

        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/command/deep_process_tests.rs"));

        const DEPTH: usize = 10_000;
        const PREFIX: &[u8] = b"bind-key x { ";
        const SUFFIX: &[u8] = b" }";
        const SOURCE: &[u8] = b"deep-\xfe.conf";
        const FLAGS: CmdParseFlags = CmdParseFlags::PARSE_ONLY.union(CmdParseFlags::NO_ALIAS);

        fn singleton(core: &CoreState, values: &mut [ArgValue], line: u32) -> CmdList {
            let command = parse_command(values, Some(Rc::from(SOURCE)), line, FLAGS)
                .unwrap_or_else(|error| panic!("{:?}", error.message()));
            let mut list = CmdList::new(core);
            list.append(command);
            list
        }

        fn wrap(core: &CoreState, child: Rc<CmdList>) -> Rc<CmdList> {
            Rc::new(singleton(
                core,
                &mut [ArgValue::from(c"bind-key"), ArgValue::from(c"x"), ArgValue::from(child)],
                17,
            ))
        }

        // Bottom-up construction keeps parser building out of print/copy/drop failures.
        fn chain(core: &CoreState, depth: usize, leaf: &[u8]) -> Rc<CmdList> {
            let mut list = Rc::new(singleton(
                core,
                &mut [ArgValue::from(c"send-keys"), ArgValue::String(ArgString::from(leaf))],
                23,
            ));
            for _ in 0..depth {
                list = wrap(core, list);
            }
            list
        }

        fn owned(list: Rc<CmdList>) -> CmdList {
            match Rc::try_unwrap(list) {
                Ok(list) => list,
                Err(_) => panic!("fixture list has one owner"),
            }
        }

        fn child(list: &CmdList) -> &CmdList {
            let Some(ArgValue::Commands(list)) = list.commands()[0]
                .args()
                .value(1)
            else {
                panic!("nested command argument retained");
            };
            list
        }

        /// Given moderately nested commands and groups, when printing all flags, then byte shape is unchanged.
        #[test]
        fn nested_print_shape() {
            run(concat!(module_path!(), "::nested_print_shape"), || {
                let core = crate::app::core::test_support::test_core();
                let mut list = owned(chain(&core, 64, b"leaf"));
                let mut same =
                    singleton(&core, &mut [ArgValue::from(c"send-keys"), ArgValue::from(c"same")], 24);
                list.append_all(&mut same);
                let mut other =
                    singleton(&core, &mut [ArgValue::from(c"send-keys"), ArgValue::from(c"other")], 25);
                list.start_group(&core);
                list.append_all(&mut other);
                let nested = [PREFIX.repeat(64), b"send-keys leaf".to_vec(), SUFFIX.repeat(64)].concat();
                for (flags, single, boundary) in [
                    (CmdListPrint::empty(), b" ; ".as_slice(), b" ;; ".as_slice()),
                    (CmdListPrint::ESCAPED, b" \\; ", b" \\;\\; "),
                    (CmdListPrint::NO_GROUPS, b" ; ", b" ; "),
                    (CmdListPrint::ESCAPED | CmdListPrint::NO_GROUPS, b" \\; ", b" \\; "),
                ] {
                    eprintln!("TRACE moderate print before flags={flags:?}");
                    let printed = list.print(flags);
                    eprintln!("TRACE moderate print after bytes={}", printed.len());
                    let expected =
                        [nested.as_slice(), single, b"send-keys same", boundary, b"send-keys other"].concat();
                    assert!(printed == expected, "moderate byte shape flags={flags:?}");
                }
            });
        }

        fn print_deep(flags: CmdListPrint) {
            let core = crate::app::core::test_support::test_core();
            eprintln!("TRACE list construct before depth={DEPTH}");
            let list = chain(&core, DEPTH, b"leaf");
            eprintln!("TRACE list construct after");
            eprintln!("TRACE deep print before flags={flags:?}");
            let printed = list.print(flags);
            eprintln!("TRACE deep print after bytes={}", printed.len());
            let leaf = b"send-keys leaf";
            assert_eq!(printed.len(), DEPTH * (PREFIX.len() + SUFFIX.len()) + leaf.len());
            assert!(printed.starts_with(&PREFIX.repeat(3)), "deep output prefix");
            assert!(printed.ends_with(&SUFFIX.repeat(3)), "deep output suffix");
            assert!(
                &printed[DEPTH * PREFIX.len()..DEPTH * PREFIX.len() + leaf.len()] == leaf,
                "deep output leaf"
            );
            eprintln!("TRACE printed list drop before");
            drop(list);
            eprintln!("TRACE printed list drop after");
        }

        /// Given a bottom-up deep list, when printing plainly, then output and cleanup fit the worker stack.
        #[test]
        fn deep_print_plain() {
            run(concat!(module_path!(), "::deep_print_plain"), || print_deep(CmdListPrint::empty()));
        }

        /// Given a bottom-up deep list, when printing escaped, then nested braces retain their byte shape.
        #[test]
        fn deep_print_escaped() {
            run(concat!(module_path!(), "::deep_print_escaped"), || print_deep(CmdListPrint::ESCAPED));
        }

        /// Given a bottom-up deep list, when ignoring groups, then the entire tree prints without recursion failure.
        #[test]
        fn deep_print_no_groups() {
            run(concat!(module_path!(), "::deep_print_no_groups"), || print_deep(CmdListPrint::NO_GROUPS));
        }

        /// Given a deep template tree, when copying, then substitutions, source metadata and group splits survive.
        #[test]
        fn deep_template_copy() {
            run(concat!(module_path!(), "::deep_template_copy"), || {
                let core = crate::app::core::test_support::test_core();
                eprintln!("TRACE copy construct before depth={DEPTH}");
                let mut original = owned(chain(&core, DEPTH, b"%1"));
                let mut same = singleton(&core, &mut [ArgValue::from(c"send-keys"), ArgValue::from(c"%1")], 24);
                original.append_all(&mut same);
                let mut other =
                    singleton(&core, &mut [ArgValue::from(c"send-keys"), ArgValue::from(c"tail")], 25);
                original.start_group(&core);
                original.append_all(&mut other);
                eprintln!("TRACE copy construct after");
                eprintln!("TRACE template copy before");
                let copy = original.copy_with_template(&core, &[BString::from(b"changed")]);
                eprintln!("TRACE template copy after");
                assert_eq!(
                    copy.commands()
                        .len(),
                    3
                );
                assert_eq!(copy.commands()[0].group(), copy.commands()[1].group());
                assert_ne!(copy.commands()[1].group(), copy.commands()[2].group());
                for (before, after) in original
                    .commands()
                    .iter()
                    .zip(copy.commands())
                {
                    assert_ne!(before.group(), after.group());
                    assert_eq!(before.file(), after.file());
                    assert_eq!(before.line(), after.line());
                    assert_eq!(after.parse_flags(), CmdParseFlags::empty());
                }
                let (mut before, mut after) = (&original, &copy);
                for _ in 0..DEPTH {
                    let (source, copied) = (&before.commands()[0], &after.commands()[0]);
                    assert_eq!(source.parse_flags(), FLAGS);
                    assert_eq!(copied.parse_flags(), CmdParseFlags::empty());
                    assert_eq!(copied.file(), Some(BStr::new(SOURCE)));
                    assert_eq!(copied.line(), 17);
                    assert_ne!(source.group(), copied.group());
                    assert_eq!(
                        source
                            .entry()
                            .name,
                        copied
                            .entry()
                            .name
                    );
                    (before, after) = (child(before), child(after));
                }
                assert_eq!(
                    before.commands()[0]
                        .args()
                        .string(0),
                    Some(BStr::new(b"%1"))
                );
                assert_eq!(
                    after.commands()[0]
                        .args()
                        .string(0),
                    Some(BStr::new(b"changed"))
                );
                assert_eq!(after.commands()[0].file(), Some(BStr::new(SOURCE)));
                assert_eq!(after.commands()[0].line(), 23);
                assert_eq!(after.commands()[0].parse_flags(), CmdParseFlags::empty());
                assert_eq!(
                    copy.commands()[1]
                        .args()
                        .string(0),
                    Some(BStr::new(b"changed"))
                );
                eprintln!("TRACE copied list drop before");
                drop(copy);
                drop(original);
                eprintln!("TRACE copied list drop after");
            });
        }

        /// Given an owned deep list, when dropping outside Rc, then nested argument destruction is stack safe.
        #[test]
        fn deep_owned_drop() {
            run(concat!(module_path!(), "::deep_owned_drop"), || {
                let core = crate::app::core::test_support::test_core();
                let list = owned(chain(&core, DEPTH, b"leaf"));
                eprintln!("TRACE owned drop before depth={DEPTH}");
                drop(list);
                eprintln!("TRACE owned drop after");
            });
        }

        /// Given a shared deep root and a Weak observer, when the final Rc drops, then the Weak is invalidated.
        #[test]
        fn deep_final_rc_drop() {
            run(concat!(module_path!(), "::deep_final_rc_drop"), || {
                let core = crate::app::core::test_support::test_core();
                let list = chain(&core, DEPTH, b"leaf");
                let weak = Rc::downgrade(&list);
                let other = Rc::clone(&list);
                eprintln!("TRACE nonfinal rc drop before depth={DEPTH}");
                drop(other);
                eprintln!("TRACE nonfinal rc drop after");
                assert!(
                    weak.upgrade()
                        .is_some()
                );
                assert_eq!(Rc::strong_count(&list), 1);
                eprintln!("TRACE final rc drop before");
                drop(list);
                eprintln!("TRACE final rc drop after");
                assert!(
                    weak.upgrade()
                        .is_none()
                );
            });
        }

        /// Given diamond branches sharing an externally retained subtree, when roots drop, then only the last owner frees it.
        #[test]
        fn deep_shared_drop() {
            run(concat!(module_path!(), "::deep_shared_drop"), || {
                let core = crate::app::core::test_support::test_core();
                let retained = chain(&core, DEPTH, b"leaf");
                let weak = Rc::downgrade(&retained);
                let left = wrap(&core, Rc::clone(&retained));
                let right = wrap(&core, Rc::clone(&retained));
                let left_weak = Rc::downgrade(&left);
                let right_weak = Rc::downgrade(&right);
                let diamond = Rc::new(singleton(
                    &core,
                    &mut [
                        ArgValue::from(c"if-shell"),
                        ArgValue::from(c"-F"),
                        ArgValue::from(c"1"),
                        ArgValue::from(left),
                        ArgValue::from(right),
                    ],
                    29,
                ));
                eprintln!("TRACE diamond root drop before depth={DEPTH}");
                drop(diamond);
                eprintln!("TRACE diamond root drop after");
                assert!(
                    left_weak
                        .upgrade()
                        .is_none()
                );
                assert!(
                    right_weak
                        .upgrade()
                        .is_none()
                );
                assert!(
                    weak.upgrade()
                        .is_some()
                );
                assert_eq!(Rc::strong_count(&retained), 1);
                let mut node = retained.as_ref();
                for _ in 0..DEPTH {
                    assert_eq!(
                        node.commands()[0]
                            .entry()
                            .name,
                        c"bind-key"
                    );
                    node = child(node);
                }
                assert_eq!(node.print(CmdListPrint::empty()), b"send-keys leaf");
                eprintln!("TRACE retained subtree usable");
                eprintln!("TRACE retained final drop before");
                drop(retained);
                eprintln!("TRACE retained final drop after");
                assert!(
                    weak.upgrade()
                        .is_none()
                );
            });
        }
    }

    mod registered_commands {
        use super::super::{CMD_TABLE, cmd_find};

        /// Given the command registry, when listing its names, then the fixed tmux order is unchanged.
        #[test]
        fn listing_keeps_the_registered_command_order() {
            // Given
            let expected = concat!(
                "attach-session bind-key break-pane capture-pane choose-buffer choose-client choose-tree ",
                "clear-history clear-prompt-history clock-mode command-prompt confirm-before copy-mode ",
                "customize-mode delete-buffer detach-client display-menu display-message display-popup ",
                "display-panes find-window has-session if-shell join-pane kill-pane kill-server kill-session ",
                "kill-window last-pane last-window link-window list-buffers list-clients list-commands ",
                "list-keys list-panes list-sessions list-windows load-buffer lock-client lock-server ",
                "lock-session move-pane move-window new-pane new-session new-window next-layout next-window ",
                "paste-buffer pipe-pane previous-layout previous-window refresh-client rename-session ",
                "rename-window resize-pane resize-window respawn-pane respawn-window rotate-window run-shell ",
                "save-buffer select-layout select-pane select-window send-keys send-prefix server-access ",
                "set-buffer set-environment set-hook set-option set-window-option show-buffer show-environment ",
                "show-hooks show-messages show-options show-prompt-history show-window-options source-file ",
                "split-window start-server suspend-client swap-pane swap-window switch-client switch-mode ",
                "unbind-key unlink-window wait-for",
            );

            // When
            let names: Vec<_> = CMD_TABLE
                .iter()
                .map(|entry| {
                    entry
                        .name
                        .to_bytes()
                })
                .collect();

            // Then
            let expected: Vec<_> = expected
                .as_bytes()
                .split(|byte| *byte == b' ')
                .collect();
            assert_eq!(names, expected, "command registry order changed");
        }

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

    mod mouse_positions {
        use crate::terminal::input::test_support::PaneFixture;

        /// A pane offset from the viewport origin, with distinct right and bottom edges.
        fn pane() -> PaneFixture {
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            crate::mux::window::window_pane_resize(
                core,
                fixture.pane(),
                crate::geometry::Size {
                    width: 20,
                    height: 10,
                },
            );
            core.with_registry_mut(|registry| {
                registry
                    .pane_mut(fixture.pane())
                    .unwrap()
                    .set_position(crate::geometry::Point {
                        x: 10,
                        y: 5,
                    });
            });
            fixture
        }

        /// Given viewport and status offsets, when translating either report, then pane coordinates keep both.
        #[test]
        fn status_viewport_offsets_previous_reports_and_pane_edges_are_preserved() {
            // Given
            let fixture = pane();
            let mut mouse = crate::terminal::tty_keys::MouseEvent {
                x: 10,
                y: 6,
                last_x: 12,
                last_y: 8,
                status_at: Some(0),
                status_lines: 1,
                ..Default::default()
            };
            // When / Then
            fixture
                .core()
                .with_registry(|registry| {
                    let pane = registry
                        .pane(fixture.pane())
                        .unwrap();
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
                });
        }

        /// Given each pane edge and an unsigned wrapped report, when translated, then only interior cells match.
        #[test]
        fn right_bottom_and_wrapped_coordinates_stay_outside() {
            // Given
            let fixture = pane();
            for (x, y, expected) in [
                (10, 5, Some((0, 0))),
                (29, 14, Some((19, 9))),
                (30, 5, None),
                (10, 15, None),
                (9, 5, None),
                (10, 4, None),
                (u32::MAX, 5, None),
            ] {
                let mouse = crate::terminal::tty_keys::MouseEvent {
                    x,
                    y,
                    ..Default::default()
                };
                // When / Then
                fixture
                    .core()
                    .with_registry(|registry| {
                        let pane = registry
                            .pane(fixture.pane())
                            .unwrap();
                        assert_eq!(pane.mouse_position(&mouse, false), expected, "report ({x}, {y})");
                    });
            }
        }
    }

    #[test]
    fn source_accessors_borrow_empty_non_utf8_and_nul_cut_bytes() {
        let source = CStr::from_bytes_until_nul(b"file-\xff\0ignored").expect("fixture has a NUL");
        let command = Command::new(
            CMD_TABLE[0],
            Default::default(),
            Some(std::rc::Rc::from(source.to_bytes())),
            17,
            CmdParseFlags::empty(),
        );
        assert_eq!(command.file(), Some(BStr::new(b"file-\xff")));
        assert_eq!(command.line(), 17);

        let empty = Command::new(
            CMD_TABLE[0],
            Default::default(),
            Some(std::rc::Rc::from([])),
            0,
            CmdParseFlags::empty(),
        );
        assert_eq!(empty.file(), Some(BStr::new(b"")));
        assert_eq!(empty.line(), 0);

        let unknown = Command::new(CMD_TABLE[0], Default::default(), None, 9, CmdParseFlags::empty());
        assert_eq!(unknown.file(), None);
        assert_eq!(unknown.line(), 9);
    }

    /// Given a raw source name with a NUL, when its text is parsed, then each command keeps the name up to the NUL.
    #[test]
    fn raw_source_and_nul_cut() {
        let core = crate::app::core::test_support::test_core();
        let mut input = crate::command::parser::CommandParseInput {
            file: Some(BString::from(b"file-\xff\0ignored")),
            line: 17,
            ..Default::default()
        };
        let list =
            super::CmdList::parse_config(&core, b"list-keys ; list-keys", &mut input).unwrap_or_else(|cause| {
                panic!(
                    "command was rejected: {}",
                    cause
                        .message()
                        .escape_ascii()
                )
            });
        for command in list.commands() {
            assert_eq!(command.file(), Some(BStr::new(b"file-\xff")));
            assert_eq!(command.line(), 17);
        }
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
        strvisx_into(&mut encoded, src, VisFlags::OCTAL | VisFlags::CSTYLE | VisFlags::TAB | VisFlags::NL);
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
        use crate::error::Message;

        #[test]
        fn template_forms() {
            type TemplateCase<'a> = (&'a [u8], &'a [u8], i32, &'a [u8]);
            let cases: &[TemplateCase<'_>] = &[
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
                cmd_find(name)
                    .map(|entry| {
                        entry
                            .name
                            .to_bytes()
                    })
                    .map_err(|error| error.message())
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

        /// Given registry spellings and byte variants, when looking them up,
        /// then the spelling index answers exactly as the table-order scan.
        #[test]
        fn lookup_matches_scan() {
            let mut inputs = vec![b"zzz".to_vec(), b"-".to_vec(), b"\xff".to_vec()];
            for entry in CMD_TABLE {
                for spelling in [Some(entry.name), entry.alias]
                    .into_iter()
                    .flatten()
                {
                    let spelling = spelling.to_bytes();
                    for length in 0..=spelling.len() {
                        let prefix = &spelling[..length];
                        inputs.push(prefix.to_vec());
                        let mut extended = prefix.to_vec();
                        extended.push(b'x');
                        inputs.push(extended);
                        let mut replaced = prefix.to_vec();
                        if let Some(last) = replaced.last_mut() {
                            *last = 0xff;
                            inputs.push(replaced);
                        }
                    }
                }
            }

            for name in inputs {
                match (cmd_find(&name), scan_table(&name)) {
                    (Ok(actual), Ok(expected)) => {
                        assert!(
                            std::ptr::eq(actual, expected.entry),
                            "entry differs for {}",
                            name.escape_ascii()
                        );
                    }
                    (Err(actual), Err(expected)) => {
                        assert_eq!(
                            actual.message(),
                            expected.message(),
                            "error differs for {}",
                            name.escape_ascii()
                        );
                    }
                    _ => panic!("result differs for {}", name.escape_ascii()),
                }
            }
        }

        fn round_trip(words: &[&CStr], asked: i32) -> crate::error::Result<Vec<BString>> {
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
            assert_eq!(round_trip(&words, 4).unwrap(), expected);
            // More words asked for than the buffer holds, or a count out of range.
            for count in [5, -1, 1001] {
                let error = round_trip(&words, count).unwrap_err();
                assert!(matches!(error.code(), crate::error::Code::Ipc(IpcError::CommandArgvInvalid)));
            }
            assert!(
                round_trip(&words, 0)
                    .unwrap()
                    .is_empty()
            );

            // Unpacking ends the buffer with NUL itself, so the last word stops
            // there.
            let unpacked = cmd_unpack_argv(b"ab\0cd", 2).unwrap();
            assert_eq!(unpacked, [BString::from(b"ab"), BString::from(b"c")]);
        }

        #[test]
        fn argv_stringifying() {
            let _guard = crate::terminal::utf8::tests::utf8_fixture();
            let words = [b"new-window".as_slice(), b"", b"echo hi", b"~", b"\xe9"];
            let line = |count: usize| {
                cmd_stringify_words(
                    _guard.utf8(),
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
    /// parser errors and the append / append-all / move operations follow.
    /// Group numbers come from a process-wide counter, so they are recorded as
    /// the order in which each group was first seen. The transcript is long, so
    /// only its hash is kept; a mismatch prints it.
    mod snapshot {
        use std::collections::HashMap;
        use std::ffi::CStr;
        use std::fmt::Write as _;
        use std::rc::Rc;

        use super::super::test_support::parse_command;
        use super::super::*;
        use crate::app::server::tests::message::global_options_guard;
        use crate::command::arguments::ArgString;
        use crate::command::parser::CommandParseInput;
        use crate::config::options::{OPTIONS_TABLE, OptionStore};
        use crate::error::Message;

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
        const INPUTS: &[(CmdParseFlags, Option<&CStr>, u32)] = &[
            (CmdParseFlags::empty(), Some(c"test.conf"), 7),
            (CmdParseFlags::ONE_GROUP, None, 0),
            (CmdParseFlags::NO_ALIAS, None, 3),
        ];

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
            let mut values: Vec<ArgValue> = words
                .iter()
                .map(|word| ArgValue::from(*word))
                .collect();
            let file = Some(Rc::from(b"one.conf".as_slice()));
            parse_command(&mut values, file, 11, CmdParseFlags::empty()).map_err(|cause| {
                cause
                    .message()
                    .escape_ascii()
                    .to_string()
            })
        }

        // --- end of the representation-specific half ---

        fn describe(out: &mut String, list: &CmdList, groups: &mut Groups) {
            for flags in [
                CmdListPrint::empty(),
                CmdListPrint::ESCAPED,
                CmdListPrint::NO_GROUPS,
                CmdListPrint::ESCAPED | CmdListPrint::NO_GROUPS,
            ] {
                // The transcript digest keeps the numeric flag values.
                writeln!(out, "  print {}: {}", flags.bits(), shown(&list.print(flags))).unwrap();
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
                    command
                        .parse_flags()
                        .bits(),
                    shown(&command.print(&list.utf8)),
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

        fn record_result(core: &CoreState, out: &mut String, result: crate::error::Result<Rc<CmdList>>) {
            match result {
                Ok(list) => describe_with_copy(core, out, &list),
                Err(error) => writeln!(
                    out,
                    " error: {}",
                    error
                        .message()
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
                    writeln!(out, "source {} {:?}:", flags.bits(), source).unwrap();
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
                            values.push(ArgValue::String(ArgString::from(*bytes)));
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
                let result = CmdList::from_arguments(core, &values, None);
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

            // A move of a one-group list: its commands get a group of their own, then
            // the target starts another for whatever is appended next.
            let mut moved = parsed_owned(core, c"display-message m1\ndisplay-message m2");
            target.start_group(core);
            target.append_all(&mut moved);
            target.start_group(core);
            target.append(parse_one(&[c"list-buffers"]).unwrap());
            writeln!(out, "move target:").unwrap();
            describe(out, &target, &mut groups);
            writeln!(out, "move source:").unwrap();
            describe(out, &moved, &mut groups);

            // Appending to an emptied source uses the source's own group.
            let mut emptied = parsed_owned(core, c"display-message e");
            target.start_group(core);
            target.append_all(&mut emptied);
            target.start_group(core);
            emptied.append(parse_one(&[c"list-sessions"]).unwrap());
            emptied.append(parse_one(&[c"list-windows"]).unwrap());
            writeln!(out, "emptied source:").unwrap();
            describe(out, &emptied, &mut groups);

            writeln!(out, "final target:").unwrap();
            describe_with_copy(core, out, &target);
        }

        fn transcript() -> String {
            let _guard = global_options_guard();
            let core = crate::app::core::test_support::test_core();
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
            // The recorded digest predates the unsigned bound; an unbounded count stays `-1` in the transcript.
            let upper = match entry
                .args
                .upper
            {
                u32::MAX => -1,
                bound => i64::from(bound),
            };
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
                upper,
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

    mod copy_edges {
        use super::super::{ArgValue, CmdList, CmdListPrint};
        use super::*;
        use std::rc::Rc;

        fn singleton(core: &crate::app::core::CoreState, values: &mut [ArgValue]) -> CmdList {
            let mut list = CmdList::new(core);
            list.append(parse_command(values, None, 0, CmdParseFlags::empty()).unwrap());
            list
        }

        /// Given two groups and a child block, when copied, then group allocation retains DFS preorder.
        #[test]
        fn group_order() {
            let core = crate::app::core::test_support::test_core();
            let child = Rc::new(singleton(&core, &mut [ArgValue::from(c"send-keys"), ArgValue::from(c"%1")]));
            let mut source = singleton(
                &core,
                &mut [ArgValue::from(c"bind-key"), ArgValue::from(c"x"), ArgValue::from(child)],
            );
            source.start_group(&core);
            source.append(
                parse_command(&mut [ArgValue::from(c"kill-server")], None, 0, CmdParseFlags::empty()).unwrap(),
            );
            let before = core
                .command_state()
                .take_list_group();
            let copy = source.copy_with_template(&core, &[BString::from(b"changed")]);
            // The list's initial id precedes the first command's differing group.
            assert_eq!(copy.commands()[0].group(), before + 2);
            let Some(ArgValue::Commands(child)) = copy.commands()[0]
                .args()
                .value(1)
            else {
                panic!("copied child block")
            };
            assert_eq!(child.commands()[0].group(), before + 3);
            assert_eq!(copy.commands()[1].group(), before + 4);
            assert_eq!(
                core.command_state()
                    .take_list_group(),
                before + 5
            );
            assert_eq!(copy.print(CmdListPrint::empty()), b"bind-key x { send-keys changed } ;; kill-server");
        }

        /// Given enabled logging, when nested templates copy, then list entry and exit logs bracket Args logs.
        #[test]
        fn log_order() {
            let run_root = new_run_root();
            let output = ProcessCommand::new("/usr/bin/timeout")
                .args(["--signal=TERM", "--kill-after=1s", "5s"])
                .arg(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "command::cmd::tests::copy_edges::log_child",
                    "--nocapture",
                    "--test-threads=1",
                ])
                .env("SOMA_CMD_COPY_LOG_CHILD", "1")
                .env("LC_ALL", "C")
                .current_dir(&run_root)
                .output()
                .unwrap();
            assert!(
                output
                    .status
                    .success(),
                "copy log child failed: {output:?}"
            );
            let log = child_log_bytes(&run_root);
            let expected: &[&[u8]] = &[
                b"cmd_list_copy: bind-key x { display-message \"%1\" ; kill-server }",
                b"args_copy: argv[0]=changed",
                b"cmd_list_copy: display-message \"%1\" ; kill-server",
                b"args_copy: argv[0]=changed",
                b"cmd_template_replace: %1 -> changed",
                b"args_copy: argv[0]=changed",
                b"cmd_list_copy: display-message changed ; kill-server",
                b"cmd_list_copy: bind-key x { display-message changed ; kill-server }",
            ];
            let expected: Vec<_> = expected
                .iter()
                .map(|line| vis_bytes(line))
                .collect();
            assert_eq!(log_messages(&log), expected);
            std::fs::remove_dir_all(run_root).unwrap();
        }

        /// Given the isolated logging child, when invoked, then only template-copy logs are captured.
        #[test]
        fn log_child() {
            if std::env::var_os("SOMA_CMD_COPY_LOG_CHILD").is_none() {
                return;
            }
            let core = crate::app::core::test_support::test_core();
            let source =
                CmdList::parse(&core, b"bind-key x { display-message '%1' ; kill-server }", None).unwrap();
            log_add_level();
            log_open(b"cmd-log-argv");
            let copy = source.copy_with_template(&core, &[BString::from(b"changed")]);
            crate::app::log::log_close();
            assert_eq!(
                copy.print(CmdListPrint::empty()),
                b"bind-key x { display-message changed ; kill-server }"
            );
        }
    }
}
