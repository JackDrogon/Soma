use std::ffi::{CStr, CString};
use std::mem::ManuallyDrop;
use std::rc::Rc;

use crate::command::arguments::Args;
pub use crate::command::arguments::{ArgValue, args_parse};
pub use crate::command::cmd_find::{FindFlags, TargetKind};
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::mux::session::session;
use crate::mux::session::session_find_by_id;
use crate::mux::window::{window_find_by_id, window_has_pane, window_pane_find_by_id, winlink_find_by_window};
pub use crate::mux::window::{window_pane, winlink};
use crate::mux::{PaneId, SessionId, WindowId};
use crate::terminal::tty_keys::MouseEvent;

use crate::app::log::LogBytes;
use crate::app::tmux::global_options;
use crate::command::arguments::{ArgsError, args_escape_bytes};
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
use crate::config::options::options_array_item_string;
use crate::config::options::{options_array_first, options_array_next, options_get_only};
use crate::platform::libc_bindings::free;
pub use crate::platform::libc_bindings::{size_t, u_int};
use crate::platform::xmalloc::{xcalloc, xmemdup, xreallocarray, xstrdup};

/// One parsed command: its table entry, its arguments and where it was read.
///
/// Queue items and handlers still reach a command through a `*mut cmd`
/// pointer into its [`CmdList`]; the pointer stays valid because a list is not
/// changed once it is shared (see [`CmdList`]), and nothing writes through it.
pub struct Command {
    entry: &'static cmd_entry,
    args: Box<Args>,
    /// The group of the list the command was appended to.
    group: u_int,
    file: Option<CString>,
    line: u_int,
    parse_flags: ::core::ffi::c_int,
}

/// The C name, kept until the handler signatures are renamed.
pub type cmd = Command;

impl Command {
    /// A command that is in no list yet.
    pub(crate) fn new(
        entry: &'static cmd_entry,
        args: Box<Args>,
        file: Option<CString>,
        line: u_int,
        parse_flags: ::core::ffi::c_int,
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
    fn copy_with_template(&self, words: &[&CStr]) -> Self {
        let args = Box::new(
            self.args
                .copy_with_template(words),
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
    pub fn entry(&self) -> &'static cmd_entry {
        self.entry
    }

    /// The file and line the command was read from.
    #[inline]
    #[must_use]
    pub fn source(&self) -> (Option<&CStr>, u_int) {
        (
            self.file
                .as_deref(),
            self.line,
        )
    }

    /// The arguments as the pointer the C-shaped accessors take; they only
    /// read through it.
    #[inline]
    fn args_ptr(&self) -> *mut Args {
        (&raw const *self.args).cast_mut()
    }

    /// The command as it is typed: the name, then the arguments if any.
    fn print(&self) -> Vec<u8> {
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
/// Queue items and the C-shaped parse structures hold their `Rc` as the raw
/// pointer `Rc::into_raw` gave (see [`cmd_list_new`] and [`cmd_list_free`]).
pub struct CmdList {
    group: u_int,
    commands: Vec<Command>,
}

/// The C name, kept until its users are renamed.
pub type cmd_list = CmdList;

/// The next list group; 0 is left for items that belong to no group.
///
/// Mutable server-wide state: it moves into the server's role state with the
/// other globals in B10 (M8), not into a thread-local here.
static mut cmd_list_next_group: u_int = 1 as u_int;

fn cmd_list_take_group() -> u_int {
    // SAFETY: lists are only made on the server's single thread.
    unsafe {
        let group = cmd_list_next_group;
        // A serial number: it wraps like the C `u_int` counter did.
        cmd_list_next_group = group.wrapping_add(1);
        group
    }
}

impl CmdList {
    /// An empty list with a group of its own.
    #[must_use]
    pub fn new() -> Self {
        CmdList {
            group: cmd_list_take_group(),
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
    pub fn move_from(&mut self, from: &mut CmdList) {
        self.commands
            .append(&mut from.commands);
        self.group = cmd_list_take_group();
    }

    /// A copy with `%1`, `%2`… replaced by `words`. The copy's groups are new
    /// but split the commands where the original's did.
    pub(crate) fn copy_with_template(&self, words: &[&CStr]) -> CmdList {
        crate::log_debug!("cmd_list_copy: {}", LogBytes(&self.print(0)));
        let mut copy = CmdList::new();
        let mut group = self.group;
        for command in &self.commands {
            if command.group != group {
                copy.group = cmd_list_take_group();
                group = command.group;
            }
            copy.append(command.copy_with_template(words));
        }
        crate::log_debug!("cmd_list_copy: {}", LogBytes(&copy.print(0)));
        copy
    }

    /// The commands joined by ` ; `, or by ` ;; ` where the group changes
    /// unless [`CMD_LIST_PRINT_NO_GROUPS`] is given;
    /// [`CMD_LIST_PRINT_ESCAPED`] escapes the semicolons.
    pub fn print(&self, flags: ::core::ffi::c_int) -> Vec<u8> {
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
pub struct cmd_entry {
    pub name: &'static CStr,
    pub alias: Option<&'static CStr>,
    pub args: args_parse,
    pub usage: &'static CStr,
    pub source: cmd_entry_flag,
    pub target: cmd_entry_flag,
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
///
/// The item is still the queue's raw handle until the queue and the object
/// graph are converted (B5.T5, B12): the queue calls a handler only with the
/// live item that holds `command`'s list.
pub type CmdExec = fn(&Command, *mut cmdq_item, &mut crate::app::driver::IoContext<'_>) -> CmdResult;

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

/// The C return code, still used by handler bodies (until B6) and queue
/// callbacks (until B5.T5); see [`CmdResult`]'s `From`.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct cmd_retval(pub ::core::ffi::c_int);
impl cmd_retval {
    pub const CMD_RETURN_ERROR: Self = Self(-1);
    pub const CMD_RETURN_NORMAL: Self = Self(0);
    pub const CMD_RETURN_WAIT: Self = Self(1);
    pub const CMD_RETURN_STOP: Self = Self(2);
}

impl From<cmd_retval> for CmdResult {
    fn from(retval: cmd_retval) -> Self {
        match retval {
            cmd_retval::CMD_RETURN_ERROR => Err(CmdError),
            cmd_retval::CMD_RETURN_WAIT => Ok(CmdFlow::Wait),
            cmd_retval::CMD_RETURN_STOP => Ok(CmdFlow::Stop),
            // The C queue took anything but error and wait as normal.
            _ => Ok(CmdFlow::Normal),
        }
    }
}

/// Registers a C-shaped handler, `unsafe fn(*mut cmd, *mut cmdq_item,
/// &mut IoContext) -> cmd_retval`, as an entry's [`CmdExec`].
///
/// Transitional (adapter ledger `legacy-exec`): retired in B6, when each
/// handler returns [`CmdResult`] itself.
macro_rules! legacy_exec {
    ($handler:path) => {
        |command, item, io| {
            // SAFETY: the queue passes the live item that holds `command`'s
            // list (see `CmdExec`); handlers only read the command.
            unsafe { $handler((&raw const *command).cast_mut(), item, io) }.into()
        }
    };
}
pub(crate) use legacy_exec;

/// How a command finds its source or target state.
#[derive(Copy, Clone)]
pub struct cmd_entry_flag {
    /// The argument flag naming it; without one the state comes from the
    /// target client.
    pub flag: Option<u8>,
    pub r#type: TargetKind,
    pub flags: FindFlags,
}

impl cmd_entry_flag {
    /// No source or target flag.
    pub const NONE: Self = cmd_entry_flag {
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
pub const CMD_LIST_PRINT_ESCAPED: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const CMD_LIST_PRINT_NO_GROUPS: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
/// Every command, in the order `list-commands` prints them and name lookup
/// walks them.
pub static CMD_TABLE: [&cmd_entry; 92] = [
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
/// The words of a C argument vector, borrowed while the caller keeps the
/// vector alive; a count of zero or less is no words.
pub(crate) unsafe fn argv_words<'a>(
    argc: ::core::ffi::c_int,
    argv: *const *mut ::core::ffi::c_char,
) -> Vec<&'a CStr> {
    let Ok(count) = usize::try_from(argc) else {
        return Vec::new();
    };
    if count == 0 {
        return Vec::new();
    }
    ::core::slice::from_raw_parts(argv, count)
        .iter()
        .map(|&word| CStr::from_ptr(word))
        .collect()
}
/// Logs each word as `<prefix>: argv[<i>]=<word>`.
pub(crate) fn cmd_log_argv(words: &[&CStr], prefix: &CStr) {
    for (index, word) in words
        .iter()
        .enumerate()
    {
        crate::log_debug!("{}: argv[{}]={}", LogBytes(prefix.to_bytes()), index, LogBytes(word.to_bytes()));
    }
}
/// Appends a copy of `arg` to the C-heap argv in `*argc`/`*argv`.
pub unsafe fn cmd_append_argv(
    argc: *mut ::core::ffi::c_int,
    argv: *mut *mut *mut ::core::ffi::c_char,
    arg: *const ::core::ffi::c_char,
) {
    let count = *argc as size_t;
    *argv = xreallocarray((*argv).cast(), count + 1, ::core::mem::size_of::<*mut ::core::ffi::c_char>()).cast();
    *(*argv).add(count) = xstrdup(arg);
    *argc += 1;
}
/// Packs the words of `argv` into the `len` bytes at `buf`, each followed by
/// its NUL, for the command message. Returns -1 when they do not fit.
pub unsafe fn cmd_pack_argv(
    argc: ::core::ffi::c_int,
    argv: *mut *mut ::core::ffi::c_char,
    buf: *mut ::core::ffi::c_char,
    len: size_t,
) -> ::core::ffi::c_int {
    let words = argv_words(argc, argv);
    if words.is_empty() {
        return 0;
    }
    cmd_log_argv(&words, c"cmd_pack_argv");
    let mut rest = ::core::slice::from_raw_parts_mut(buf.cast::<u8>(), len);
    for word in words {
        let packed = word.to_bytes_with_nul();
        // C wrote a truncated copy before failing; the caller discards the
        // buffer then, so only the result matters.
        if packed.len() > rest.len() {
            return -1;
        }
        let (used, unused) = rest.split_at_mut(packed.len());
        used.copy_from_slice(packed);
        rest = unused;
    }
    0
}
/// Unpacks `argc` NUL-separated words from the `len` bytes at `buf` into a
/// new C-heap argv in `*argv`. Returns -1, leaving `*argv` alone, for a
/// count out of 0..=1000 or a buffer with too few words.
///
/// The last byte of the buffer is overwritten with NUL so no word runs past
/// it, as in C.
pub unsafe fn cmd_unpack_argv(
    buf: *mut ::core::ffi::c_char,
    len: size_t,
    argc: ::core::ffi::c_int,
    argv: *mut *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    if argc == 0 {
        return 0;
    }
    if !(0..=1000).contains(&argc) {
        return -1;
    }
    let buffer: &mut [u8] = if len == 0 {
        &mut []
    } else {
        ::core::slice::from_raw_parts_mut(buf.cast::<u8>(), len)
    };
    if let Some(last) = buffer.last_mut() {
        *last = 0;
    }

    let mut rest: &[u8] = buffer;
    let mut words = Vec::with_capacity(argc as usize);
    for _ in 0..argc {
        if rest.is_empty() {
            return -1;
        }
        let word = CStr::from_bytes_until_nul(rest).expect("the buffer ends in NUL");
        rest = &rest[word
            .to_bytes_with_nul()
            .len()..];
        words.push(word);
    }

    let copy: *mut *mut ::core::ffi::c_char =
        xcalloc(words.len(), ::core::mem::size_of::<*mut ::core::ffi::c_char>()).cast();
    for (index, word) in words
        .iter()
        .enumerate()
    {
        *copy.add(index) = xstrdup(word.as_ptr());
    }
    *argv = copy;
    cmd_log_argv(&words, c"cmd_unpack_argv");
    0
}
/// A C-heap copy of the argv with a null slot at the end (null for no
/// words); null words stay null.
pub unsafe fn cmd_copy_argv(
    argc: ::core::ffi::c_int,
    argv: *mut *mut ::core::ffi::c_char,
) -> *mut *mut ::core::ffi::c_char {
    if argc == 0 {
        return ::core::ptr::null_mut();
    }
    let count = argc as usize;
    let copy: *mut *mut ::core::ffi::c_char =
        xcalloc(count + 1, ::core::mem::size_of::<*mut ::core::ffi::c_char>()).cast();
    for (index, &word) in ::core::slice::from_raw_parts(argv, count)
        .iter()
        .enumerate()
    {
        if !word.is_null() {
            *copy.add(index) = xstrdup(word);
        }
    }
    copy
}
/// Frees a C-heap argv and its words.
pub unsafe fn cmd_free_argv(argc: ::core::ffi::c_int, argv: *mut *mut ::core::ffi::c_char) {
    if argc == 0 {
        return;
    }
    for &word in ::core::slice::from_raw_parts(argv, argc as usize) {
        free(word.cast());
    }
    free(argv.cast());
}
/// The argv as one line the command parser reads back: each word escaped,
/// separated by spaces. A C-heap string the caller frees.
pub unsafe fn cmd_stringify_argv(
    argc: ::core::ffi::c_int,
    argv: *mut *mut ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut line = Vec::new();
    for (index, word) in argv_words(argc, argv)
        .iter()
        .enumerate()
    {
        let escaped = args_escape_bytes(word.to_bytes());
        crate::log_debug!(
            "cmd_stringify_argv: {} {} = {}",
            index,
            LogBytes(word.to_bytes()),
            LogBytes(&escaped)
        );
        if index > 0 {
            line.push(b' ');
        }
        line.extend_from_slice(&escaped);
    }
    xmemdup(
        line.as_ptr()
            .cast(),
        line.len(),
    )
}
pub unsafe fn cmd_get_entry(cmd: *mut cmd) -> *const cmd_entry {
    (*cmd).entry()
}
pub unsafe fn cmd_get_args(cmd: *mut cmd) -> *mut Args {
    (*cmd).args_ptr()
}
pub unsafe fn cmd_get_group(cmd: *mut cmd) -> u_int {
    (*cmd).group
}
pub unsafe fn cmd_get_source(cmd: *mut cmd, file: *mut *const ::core::ffi::c_char, line: *mut u_int) {
    let (source_file, source_line) = (*cmd).source();
    if !file.is_null() {
        *file = source_file.map_or(::core::ptr::null(), CStr::as_ptr);
    }
    if !line.is_null() {
        *line = source_line;
    }
}
pub unsafe fn cmd_get_parse_flags(cmd: *mut cmd) -> ::core::ffi::c_int {
    (*cmd).parse_flags
}
/// What `command-alias` maps `name` to: the text after `=` of the first
/// `name=...` item.
pub unsafe fn cmd_get_alias(name: &[u8]) -> Option<CString> {
    let aliases = options_get_only(global_options, c"command-alias".as_ptr());
    if aliases.is_null() {
        return None;
    }
    let mut item = options_array_first(aliases);
    while !item.is_null() {
        let text = CStr::from_ptr(options_array_item_string(item)).to_bytes();
        if let Some(equals) = text
            .iter()
            .position(|&byte| byte == b'=')
            && &text[..equals] == name
        {
            return Some(CString::new(&text[equals + 1..]).expect("the rest of a C string"));
        }
        item = options_array_next(item);
    }
    None
}
/// The registry entry `name` names: an alias, an exact name, or a prefix of
/// only one name. The error is the message tmux prints.
pub fn cmd_find(name: &[u8]) -> Result<&'static cmd_entry, Vec<u8>> {
    let is_prefix = |entry: &cmd_entry| {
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
/// The command `values` spell; the error is the message tmux prints.
pub unsafe fn cmd_parse(
    values: &[ArgValue],
    file: *const ::core::ffi::c_char,
    line: u_int,
    parse_flags: ::core::ffi::c_int,
) -> Result<Command, Vec<u8>> {
    let Some(ArgValue::String(name)) = values.first() else {
        return Err(b"no command".to_vec());
    };
    let entry = cmd_find(name.to_bytes())?;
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
    let file = (!file.is_null()).then(|| CStr::from_ptr(file).to_owned());
    Ok(Command::new(entry, args, file, line, parse_flags))
}
/// The command as it is typed, as a C-heap string the caller frees.
pub unsafe fn cmd_print(cmd: *mut cmd) -> *mut ::core::ffi::c_char {
    let printed = (*cmd).print();
    xmemdup(
        printed
            .as_ptr()
            .cast(),
        printed.len(),
    )
}

// Raw list handles. Queue items and the C-shaped parse structures hold a list
// as the pointer `Rc::into_raw` gave, and each such pointer owns one strong
// count; `Rc::increment_strong_count` takes another. The functions below that
// take a handle only borrow it, except `cmd_list_free`.

/// A handle to a new empty list.
pub unsafe fn cmd_list_new() -> *mut cmd_list {
    Rc::into_raw(Rc::new(CmdList::new())).cast_mut()
}
/// Gives back the count one handle owns, freeing the list with the last one.
pub unsafe fn cmd_list_free(cmdlist: *mut cmd_list) {
    Rc::decrement_strong_count(cmdlist);
}
/// The list behind a handle, for building it before it is shared.
///
/// A list that anything else holds is never changed, which is what keeps
/// queue items' command pointers valid, so a shared list here is a bug.
unsafe fn cmd_list_unshared<'a>(cmdlist: *mut cmd_list) -> &'a mut CmdList {
    let mut handle = ManuallyDrop::new(Rc::from_raw(cmdlist));
    let list: *mut CmdList = Rc::get_mut(&mut handle).expect("a shared command list was changed");
    &mut *list
}
pub unsafe fn cmd_list_append(cmdlist: *mut cmd_list, command: Command) {
    cmd_list_unshared(cmdlist).append(command);
}
pub unsafe fn cmd_list_append_all(cmdlist: *mut cmd_list, from: *mut cmd_list) {
    cmd_list_unshared(cmdlist).append_all(cmd_list_unshared(from));
}
pub unsafe fn cmd_list_move(cmdlist: *mut cmd_list, from: *mut cmd_list) {
    cmd_list_unshared(cmdlist).move_from(cmd_list_unshared(from));
}
/// A handle to a template copy of the list (see [`CmdList::copy_with_template`]).
pub unsafe fn cmd_list_copy(
    cmdlist: *const cmd_list,
    argc: ::core::ffi::c_int,
    argv: *mut *mut ::core::ffi::c_char,
) -> *mut cmd_list {
    let words = argv_words(argc, argv);
    Rc::into_raw(Rc::new((*cmdlist).copy_with_template(&words))).cast_mut()
}
/// The printed list as a C-heap string the caller frees.
pub unsafe fn cmd_list_print(cmdlist: *const cmd_list, flags: ::core::ffi::c_int) -> *mut ::core::ffi::c_char {
    let printed = (*cmdlist).print(flags);
    xmemdup(
        printed
            .as_ptr()
            .cast(),
        printed.len(),
    )
}
/// The first command, null for an empty list.
pub unsafe fn cmd_list_first(cmdlist: *mut cmd_list) -> *mut cmd {
    (*cmdlist)
        .commands
        .first()
        .map_or(::core::ptr::null_mut(), |command| (&raw const *command).cast_mut())
}
pub unsafe fn cmd_list_all_have(cmdlist: *mut cmd_list, flag: CmdEntryFlags) -> ::core::ffi::c_int {
    (*cmdlist)
        .all_have(flag)
        .into()
}
pub unsafe fn cmd_list_any_have(cmdlist: *mut cmd_list, flag: CmdEntryFlags) -> ::core::ffi::c_int {
    (*cmdlist)
        .any_have(flag)
        .into()
}
/// Where the mouse event is inside `wp`, in `*xp`/`*yp` (either may be
/// null); -1 when it is outside the pane. `last` uses the previous report's
/// position.
pub unsafe fn cmd_mouse_at(
    wp: *mut window_pane,
    m: *mut MouseEvent,
    xp: *mut u_int,
    yp: *mut u_int,
    last: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let (x, y) = if last != 0 {
        ((*m).last_x, (*m).last_y)
    } else {
        ((*m).x, (*m).y)
    };
    // Wraps like C: the terminal reports any unsigned position.
    let x = x.wrapping_add((*m).offset_x);
    let mut y = y.wrapping_add((*m).offset_y);
    crate::log_debug!("cmd_mouse_at: x={}, y={}{}", x, y, if last != 0 { " (last)" } else { "" });
    if (*m).status_at == 0 && y >= (*m).status_lines {
        y -= (*m).status_lines;
    }

    // C compared the positions as `int`; inside the pane they are at least
    // its offset, so the differences below are the positions in the pane.
    let (x, y) = (x as ::core::ffi::c_int, y as ::core::ffi::c_int);
    if x < (*wp).xoff || x >= (*wp).xoff + (*wp).sx as ::core::ffi::c_int {
        return -1;
    }
    if y < (*wp).yoff || y >= (*wp).yoff + (*wp).sy as ::core::ffi::c_int {
        return -1;
    }
    if !xp.is_null() {
        *xp = (x - (*wp).xoff) as u_int;
    }
    if !yp.is_null() {
        *yp = (y - (*wp).yoff) as u_int;
    }
    0
}
/// The winlink the mouse event is in, and its session in `*sp` (may be
/// null); null when the event names no live session or window.
pub unsafe fn cmd_mouse_window(m: *mut MouseEvent, sp: *mut *mut session) -> *mut winlink {
    if !(*m).valid || (*m).session_id == -1 {
        return ::core::ptr::null_mut();
    }
    let s = session_find_by_id(SessionId::new((*m).session_id as u_int));
    if s.is_null() {
        return ::core::ptr::null_mut();
    }
    let wl = if (*m).window_id == -1 {
        (*s).curw
    } else {
        let w = window_find_by_id(WindowId::new((*m).window_id as u_int));
        if w.is_null() {
            return ::core::ptr::null_mut();
        }
        winlink_find_by_window(&raw mut (*s).windows, w)
    };
    if !sp.is_null() {
        *sp = s;
    }
    wl
}
/// The pane the mouse event is in, with its session and winlink in
/// `*sp`/`*wlp` (either may be null); null when there is none or another
/// pane holds the window modally.
pub unsafe fn cmd_mouse_pane(
    m: *mut MouseEvent,
    sp: *mut *mut session,
    wlp: *mut *mut winlink,
) -> *mut window_pane {
    let wl = cmd_mouse_window(m, sp);
    if wl.is_null() {
        return ::core::ptr::null_mut();
    }
    let w = (*wl).window;
    let wp = if (*m).pane_id == -1 {
        (*w).active
    } else {
        let wp = window_pane_find_by_id(PaneId::new((*m).pane_id as u_int));
        if wp.is_null() || window_has_pane(w, wp) == 0 {
            return ::core::ptr::null_mut();
        }
        wp
    };
    if !(*w)
        .modal
        .is_null()
        && wp != (*w).modal
    {
        return ::core::ptr::null_mut();
    }
    if !wlp.is_null() {
        *wlp = wl;
    }
    wp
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
pub(crate) fn template_replace(template: &[u8], replacement: &[u8], index: ::core::ffi::c_int) -> Vec<u8> {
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
            .is_some_and(|&digit| {
                (b'1'..=b'9').contains(&digit) && ::core::ffi::c_int::from(digit - b'0') == index
            });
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

/// [`template_replace`] on C strings, as a C-heap string the caller frees.
pub unsafe fn cmd_template_replace(
    template: *const ::core::ffi::c_char,
    replacement: *const ::core::ffi::c_char,
    index: ::core::ffi::c_int,
) -> *mut ::core::ffi::c_char {
    let replaced =
        template_replace(CStr::from_ptr(template).to_bytes(), CStr::from_ptr(replacement).to_bytes(), index);
    xmemdup(
        replaced
            .as_ptr()
            .cast(),
        replaced.len(),
    )
}

#[cfg(test)]
mod tests {
    //! Captured `cmd_log_argv` lines: prefix, indices, and raw argv bytes.
    //!
    //! Logging writes a timestamped file rather than a return value, so the case
    //! re-runs this binary as a child in a private directory and reads that file.

    use std::ffi::CString;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use crate::app::log::{log_add_level, log_open};
    use crate::platform::compat::vis::strvisx;
    use crate::platform::libc_bindings::{VIS_CSTYLE, VIS_NL, VIS_OCTAL, VIS_TAB};

    use super::cmd_log_argv;

    const CHILD_ENV: &str = "SOMA_CMD_LOG_ARGV_CHILD";
    const CHILD_TEST: &str = "command::cmd::tests::capture_child";
    const LOG_PREFIX: &str = "tmux-cmd-log-argv-";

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
        unsafe {
            log_add_level();
            log_open(c"cmd-log-argv".as_ptr());
        }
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
        strvisx(src, VIS_OCTAL | VIS_CSTYLE | VIS_TAB | VIS_NL)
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
        Command::new("/usr/bin/timeout")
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

    /// Template, lookup and argv cases kept from the B5.F1/F2 differential
    /// against the C-shaped `cmd_template_replace`, `cmd_find` and
    /// `cmd_pack_argv`/`cmd_unpack_argv`/`cmd_stringify_argv`.
    mod replaced_algorithms {
        use std::ffi::{CStr, CString};

        use super::super::*;

        #[test]
        fn template_forms() {
            let cases: &[(&[u8], &[u8], ::core::ffi::c_int, &[u8])] = &[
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
        /// Packs `words`, unpacks them as `asked` words, and gives the
        /// results with the unpacked words.
        unsafe fn round_trip(
            words: &[&CStr],
            buffer_len: usize,
            asked: ::core::ffi::c_int,
        ) -> (::core::ffi::c_int, ::core::ffi::c_int, Vec<Vec<u8>>) {
            let mut argv: Vec<*mut ::core::ffi::c_char> = words
                .iter()
                .map(|word| {
                    word.as_ptr()
                        .cast_mut()
                })
                .collect();
            let mut buffer = vec![0x55_u8; buffer_len.max(1)];
            let packed = cmd_pack_argv(
                argv.len() as ::core::ffi::c_int,
                argv.as_mut_ptr(),
                buffer
                    .as_mut_ptr()
                    .cast(),
                buffer_len,
            );
            let mut unpacked_argv = ::core::ptr::null_mut();
            let unpacked = cmd_unpack_argv(
                buffer
                    .as_mut_ptr()
                    .cast(),
                buffer_len,
                asked,
                &raw mut unpacked_argv,
            );
            if unpacked != 0 || asked <= 0 {
                return (packed, unpacked, Vec::new());
            }
            let unpacked_words = argv_words(asked, unpacked_argv)
                .iter()
                .map(|word| {
                    word.to_bytes()
                        .to_vec()
                })
                .collect();
            cmd_free_argv(asked, unpacked_argv);
            (packed, unpacked, unpacked_words)
        }

        #[test]
        fn argv_packing_round_trip() {
            let words = [c"a", c"", c"b c", c"\xe9\xff"];
            let exact: usize = words
                .iter()
                .map(|word| {
                    word.to_bytes_with_nul()
                        .len()
                })
                .sum();
            let expected: Vec<Vec<u8>> = words
                .iter()
                .map(|word| {
                    word.to_bytes()
                        .to_vec()
                })
                .collect();
            unsafe {
                assert_eq!(round_trip(&words, exact, 4), (0, 0, expected.clone()));
                assert_eq!(round_trip(&words, exact + 3, 4), (0, 0, expected));
                assert_eq!(round_trip(&words, exact - 1, 4).0, -1);
                // More words asked for than the buffer holds, or a count out of range.
                assert_eq!(round_trip(&words, exact, 5).1, -1);
                assert_eq!(round_trip(&words, exact, -1).1, -1);
                assert_eq!(round_trip(&words, exact, 1001).1, -1);
                assert_eq!(round_trip(&words, exact, 0), (0, 0, Vec::new()));
            }

            // Unpacking ends the buffer with NUL itself, so the last word stops
            // there.
            let mut buffer = *b"ab\0cd";
            let mut unpacked = ::core::ptr::null_mut();
            unsafe {
                assert_eq!(
                    cmd_unpack_argv(
                        buffer
                            .as_mut_ptr()
                            .cast(),
                        5,
                        2,
                        &raw mut unpacked
                    ),
                    0
                );
                let words: Vec<&CStr> = argv_words(2, unpacked);
                assert_eq!(words, [c"ab", c"c"]);
                cmd_free_argv(2, unpacked);
            }
            assert_eq!(&buffer, b"ab\0c\0");
        }

        #[test]
        fn argv_stringifying() {
            let _guard = crate::terminal::utf8::tests::utf8_ctype();
            let owned = [c"new-window", c"", c"echo hi", c"~", c"\xe9"].map(CString::from);
            let mut argv: Vec<*mut ::core::ffi::c_char> = owned
                .iter()
                .map(|word| {
                    word.as_ptr()
                        .cast_mut()
                })
                .collect();
            let mut line = |count: usize| unsafe {
                let line = cmd_stringify_argv(count as ::core::ffi::c_int, argv.as_mut_ptr());
                let bytes = CStr::from_ptr(line)
                    .to_bytes()
                    .to_vec();
                free(line.cast());
                bytes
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
        use std::ffi::{CStr, CString};
        use std::fmt::Write as _;

        use super::super::*;
        use crate::app::server::tests::message::global_options_guard;
        use crate::command::cmd_parse::{
            CMD_PARSE_NOALIAS, CMD_PARSE_ONEGROUP, ParseError, cmd_parse_from_arguments, cmd_parse_from_string,
            cmd_parse_input,
        };
        use crate::config::options::{
            OptionStore, options_array_set, options_create, options_default, options_free,
        };
        use crate::config::options_table::OPTIONS_TABLE;

        /// Recorded from the TAILQ-based `cmd`/`cmd_list` implementation.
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
        const INPUTS: &[(::core::ffi::c_int, Option<&CStr>, u_int)] =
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

        /// FNV-1a: a fixed, dependency-free digest of the transcript. The
        /// multiplication is modular by definition of the hash.
        fn digest(bytes: &[u8]) -> u64 {
            bytes
                .iter()
                .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
                    (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
                })
        }

        /// A C-heap string handed over by the code under test, released here.
        unsafe fn take(text: *mut ::core::ffi::c_char) -> String {
            if text.is_null() {
                return "(null)".to_owned();
            }
            let shown = CStr::from_ptr(text)
                .to_bytes()
                .escape_ascii()
                .to_string();
            free(text as *mut ::core::ffi::c_void);
            shown
        }

        unsafe fn borrowed(text: *const ::core::ffi::c_char) -> String {
            if text.is_null() {
                return "(null)".to_owned();
            }
            CStr::from_ptr(text)
                .to_bytes()
                .escape_ascii()
                .to_string()
        }

        /// Group numbers in the order they were first seen.
        #[derive(Default)]
        struct Groups(HashMap<u_int, usize>);

        impl Groups {
            fn name(&mut self, group: u_int) -> usize {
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
        unsafe fn alias_options() -> *mut OptionStore {
            let options = options_create(::core::ptr::null_mut());
            let table = OPTIONS_TABLE
                .iter()
                .find(|entry| entry.name == c"command-alias")
                .expect("command-alias is in the options table");
            let aliases = options_default(options, table);
            options_array_set(aliases, c"100", c"multi=display-message m1 ; display-message m2", false)
                .expect("the test alias is accepted");
            options
        }

        // --- the representation-specific half of the harness ---

        unsafe fn commands(list: *mut cmd_list) -> Vec<*mut cmd> {
            (*list)
                .commands()
                .iter()
                .map(|command| (&raw const *command).cast_mut())
                .collect()
        }

        /// A single parsed command, or the parse error.
        unsafe fn parse_one(words: &[&CStr]) -> Result<Command, String> {
            let values: Vec<ArgValue> = words
                .iter()
                .map(|word| ArgValue::from(*word))
                .collect();
            cmd_parse(&values, c"one.conf".as_ptr(), 11, 0).map_err(|cause| {
                cause
                    .escape_ascii()
                    .to_string()
            })
        }

        unsafe fn append(list: *mut cmd_list, command: Command) {
            cmd_list_append(list, command);
        }

        // --- end of the representation-specific half ---

        unsafe fn describe(out: &mut String, list: *mut cmd_list, groups: &mut Groups) {
            for flags in [
                0,
                CMD_LIST_PRINT_ESCAPED,
                CMD_LIST_PRINT_NO_GROUPS,
                CMD_LIST_PRINT_ESCAPED | CMD_LIST_PRINT_NO_GROUPS,
            ] {
                writeln!(out, "  print {flags}: {}", take(cmd_list_print(list, flags))).unwrap();
            }
            for command in commands(list) {
                let mut file = ::core::ptr::null();
                let mut line = 0;
                cmd_get_source(command, &raw mut file, &raw mut line);
                writeln!(
                    out,
                    "  command {} group {} source {}:{line} flags {}: {}",
                    borrowed(
                        (*cmd_get_entry(command))
                            .name
                            .as_ptr()
                    ),
                    groups.name(cmd_get_group(command)),
                    borrowed(file),
                    cmd_get_parse_flags(command),
                    take(cmd_print(command)),
                )
                .unwrap();
            }
            let all: Vec<_> = FLAGS
                .iter()
                .map(|&flag| cmd_list_all_have(list, flag))
                .collect();
            let any: Vec<_> = FLAGS
                .iter()
                .map(|&flag| cmd_list_any_have(list, flag))
                .collect();
            writeln!(out, "  all {all:?} any {any:?}").unwrap();
        }

        /// The list, then its template copy, then the list again to show the
        /// copy left it alone.
        unsafe fn describe_with_copy(out: &mut String, list: *mut cmd_list) {
            let mut groups = Groups::default();
            describe(out, list, &mut groups);
            let mut template = [
                c"X".as_ptr()
                    .cast_mut(),
                c"Y'"
                    .as_ptr()
                    .cast_mut(),
            ];
            let copy = cmd_list_copy(list, 2, template.as_mut_ptr());
            writeln!(out, " copy:").unwrap();
            describe(out, copy, &mut groups);
            cmd_list_free(copy);
            writeln!(out, " after copy:").unwrap();
            describe(out, list, &mut groups);
        }

        unsafe fn record_result(out: &mut String, result: Result<Rc<CmdList>, ParseError>) {
            match result {
                Ok(list) => describe_with_copy(out, Rc::as_ptr(&list).cast_mut()),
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

        unsafe fn record_sources(out: &mut String) {
            for &(flags, file, line) in INPUTS {
                for source in SOURCES {
                    let mut input: cmd_parse_input = std::mem::zeroed();
                    input.flags = flags;
                    input.file = file.map_or(::core::ptr::null(), CStr::as_ptr);
                    input.line = line;
                    let result = cmd_parse_from_string(source.as_ptr(), &raw mut input);
                    writeln!(out, "source {flags} {:?}:", source).unwrap();
                    record_result(out, result);
                }
            }
        }

        unsafe fn record_argvs(out: &mut String) {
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
                            values.push(ArgValue::String(CString::new(*bytes).unwrap()));
                        }
                        Commands(source) => {
                            shown.push(format!(
                                "{{ {} }}",
                                source
                                    .to_str()
                                    .unwrap()
                            ));
                            values.push(ArgValue::from(Rc::from_raw(parsed(source))));
                        }
                    }
                }
                writeln!(out, "argv {shown:?}:").unwrap();
                let result = cmd_parse_from_arguments(&values, ::core::ptr::null_mut());
                drop(values);
                record_result(out, result);
            }
        }

        unsafe fn record_single_commands(out: &mut String) {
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
                        let list = cmd_list_new();
                        append(list, command);
                        writeln!(out, "one {words:?}:").unwrap();
                        describe_with_copy(out, list);
                        cmd_list_free(list);
                    }
                }
            }
        }

        unsafe fn parsed(source: &CStr) -> *mut cmd_list {
            let Ok(list) = cmd_parse_from_string(source.as_ptr(), ::core::ptr::null_mut()) else {
                panic!("the test source parses");
            };
            Rc::into_raw(list).cast_mut()
        }

        unsafe fn record_list_operations(out: &mut String) {
            let mut groups = Groups::default();

            // append-all takes the commands into the target's group.
            let target = parsed(c"display-message t1\ndisplay-message t2");
            let from = parsed(c"list-keys\nkill-server ; lock-server");
            cmd_list_append_all(target, from);
            writeln!(out, "append-all target:").unwrap();
            describe(out, target, &mut groups);
            writeln!(out, "append-all source:").unwrap();
            describe(out, from, &mut groups);
            cmd_list_free(from);

            // move keeps the moved groups, then gives the target a new one.
            let moved = parsed(c"display-message m1\ndisplay-message m2");
            cmd_list_move(target, moved);
            append(target, parse_one(&[c"list-buffers"]).unwrap());
            writeln!(out, "move target:").unwrap();
            describe(out, target, &mut groups);
            writeln!(out, "move source:").unwrap();
            describe(out, moved, &mut groups);
            cmd_list_free(moved);

            // Appending to an emptied source uses the source's own group.
            let emptied = parsed(c"display-message e");
            cmd_list_move(target, emptied);
            append(emptied, parse_one(&[c"list-sessions"]).unwrap());
            append(emptied, parse_one(&[c"list-windows"]).unwrap());
            writeln!(out, "emptied source:").unwrap();
            describe(out, emptied, &mut groups);
            cmd_list_free(emptied);

            writeln!(out, "final target:").unwrap();
            describe_with_copy(out, target);
            cmd_list_free(target);
        }

        fn transcript() -> String {
            let _guard = global_options_guard();
            let mut out = String::new();
            unsafe {
                let options = alias_options();
                crate::app::tmux::global_options = options;
                record_sources(&mut out);
                record_argvs(&mut out);
                record_single_commands(&mut out);
                record_list_operations(&mut out);
                crate::app::tmux::global_options = ::core::ptr::null_mut();
                options_free(options);
            }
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

        fn describe_flag(out: &mut String, label: &str, flag: &cmd_entry_flag) {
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
        fn describe(out: &mut String, entry: &cmd_entry) {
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
