use std::ffi::CStr;

pub use crate::app::server_client::mouse_event;
pub use crate::command::arguments::{args, args_parse, args_type, args_value};
pub use crate::command::cmd_find::cmd_find_type;
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::config::options::options;
pub use crate::mux::session::session;
use crate::mux::session::session_find_by_id;
pub use crate::mux::window::{window, window_pane, winlink};
use crate::mux::window::{
    window_find_by_id, window_has_pane, window_pane_find_by_id, winlink_find_by_window,
};
use crate::mux::{PaneId, SessionId, WindowId};

pub use crate::config::options::options_entry;

pub use crate::config::options::options_array_item;
use crate::config::options::options_array_item_string;

unsafe extern "C" {
    unsafe fn xmalloc(_: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xrealloc(_: *mut ::core::ffi::c_void, _: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xreallocarray(
        _: *mut ::core::ffi::c_void,
        _: size_t,
        _: size_t,
    ) -> *mut ::core::ffi::c_void;
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn xasprintf(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    static mut global_options: *mut options;
    unsafe fn options_get_only(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> *mut options_entry;
    unsafe fn options_array_first(_: *mut options_entry) -> *mut options_array_item;
    unsafe fn options_array_next(_: *mut options_array_item) -> *mut options_array_item;
    unsafe fn args_copy(
        _: *mut args,
        _: ::core::ffi::c_int,
        _: *mut *mut ::core::ffi::c_char,
    ) -> *mut args;
    unsafe fn args_free(_: *mut args);
    unsafe fn args_print(_: *mut args) -> *mut ::core::ffi::c_char;
    unsafe fn args_escape(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
    unsafe fn fatalx(_: *const ::core::ffi::c_char, ...) -> !;
    static cmd_attach_session_entry: cmd_entry;
    static cmd_bind_key_entry: cmd_entry;
    static cmd_break_pane_entry: cmd_entry;
    static cmd_capture_pane_entry: cmd_entry;
    static cmd_choose_buffer_entry: cmd_entry;
    static cmd_choose_client_entry: cmd_entry;
    static cmd_choose_tree_entry: cmd_entry;
    static cmd_clear_history_entry: cmd_entry;
    static cmd_clear_prompt_history_entry: cmd_entry;
    static cmd_clock_mode_entry: cmd_entry;
    static cmd_command_prompt_entry: cmd_entry;
    static cmd_confirm_before_entry: cmd_entry;
    static cmd_copy_mode_entry: cmd_entry;
    static cmd_customize_mode_entry: cmd_entry;
    static cmd_delete_buffer_entry: cmd_entry;
    static cmd_detach_client_entry: cmd_entry;
    static cmd_display_menu_entry: cmd_entry;
    static cmd_display_message_entry: cmd_entry;
    static cmd_display_popup_entry: cmd_entry;
    static cmd_display_panes_entry: cmd_entry;
    static cmd_find_window_entry: cmd_entry;
    static cmd_has_session_entry: cmd_entry;
    static cmd_if_shell_entry: cmd_entry;
    static cmd_join_pane_entry: cmd_entry;
    static cmd_kill_pane_entry: cmd_entry;
    static cmd_kill_server_entry: cmd_entry;
    static cmd_kill_session_entry: cmd_entry;
    static cmd_kill_window_entry: cmd_entry;
    static cmd_last_pane_entry: cmd_entry;
    static cmd_last_window_entry: cmd_entry;
    static cmd_link_window_entry: cmd_entry;
    static cmd_list_buffers_entry: cmd_entry;
    static cmd_list_clients_entry: cmd_entry;
    static cmd_list_commands_entry: cmd_entry;
    static cmd_list_keys_entry: cmd_entry;
    static cmd_list_panes_entry: cmd_entry;
    static cmd_list_sessions_entry: cmd_entry;
    static cmd_list_windows_entry: cmd_entry;
    static cmd_load_buffer_entry: cmd_entry;
    static cmd_lock_client_entry: cmd_entry;
    static cmd_lock_server_entry: cmd_entry;
    static cmd_lock_session_entry: cmd_entry;
    static cmd_move_pane_entry: cmd_entry;
    static cmd_move_window_entry: cmd_entry;
    static cmd_new_pane_entry: cmd_entry;
    static cmd_new_session_entry: cmd_entry;
    static cmd_new_window_entry: cmd_entry;
    static cmd_next_layout_entry: cmd_entry;
    static cmd_next_window_entry: cmd_entry;
    static cmd_paste_buffer_entry: cmd_entry;
    static cmd_pipe_pane_entry: cmd_entry;
    static cmd_previous_layout_entry: cmd_entry;
    static cmd_previous_window_entry: cmd_entry;
    static cmd_refresh_client_entry: cmd_entry;
    static cmd_rename_session_entry: cmd_entry;
    static cmd_rename_window_entry: cmd_entry;
    static cmd_resize_pane_entry: cmd_entry;
    static cmd_resize_window_entry: cmd_entry;
    static cmd_respawn_pane_entry: cmd_entry;
    static cmd_respawn_window_entry: cmd_entry;
    static cmd_rotate_window_entry: cmd_entry;
    static cmd_run_shell_entry: cmd_entry;
    static cmd_save_buffer_entry: cmd_entry;
    static cmd_select_layout_entry: cmd_entry;
    static cmd_select_pane_entry: cmd_entry;
    static cmd_select_window_entry: cmd_entry;
    static cmd_send_keys_entry: cmd_entry;
    static cmd_send_prefix_entry: cmd_entry;
    static cmd_server_access_entry: cmd_entry;
    static cmd_set_buffer_entry: cmd_entry;
    static cmd_set_environment_entry: cmd_entry;
    static cmd_set_hook_entry: cmd_entry;
    static cmd_set_option_entry: cmd_entry;
    static cmd_set_window_option_entry: cmd_entry;
    static cmd_show_buffer_entry: cmd_entry;
    static cmd_show_environment_entry: cmd_entry;
    static cmd_show_hooks_entry: cmd_entry;
    static cmd_show_messages_entry: cmd_entry;
    static cmd_show_options_entry: cmd_entry;
    static cmd_show_prompt_history_entry: cmd_entry;
    static cmd_show_window_options_entry: cmd_entry;
    static cmd_source_file_entry: cmd_entry;
    static cmd_split_window_entry: cmd_entry;
    static cmd_start_server_entry: cmd_entry;
    static cmd_suspend_client_entry: cmd_entry;
    static cmd_swap_pane_entry: cmd_entry;
    static cmd_swap_window_entry: cmd_entry;
    static cmd_switch_client_entry: cmd_entry;
    static cmd_switch_mode_entry: cmd_entry;
    static cmd_unbind_key_entry: cmd_entry;
    static cmd_unlink_window_entry: cmd_entry;
    static cmd_wait_for_entry: cmd_entry;
}
pub use crate::platform::libc_bindings::{SIZE_MAX, size_t, u_int};
use crate::platform::libc_bindings::{free, strchr, strcmp, strlcat, strlcpy, strlen, strncmp};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd_list {
    pub references: ::core::ffi::c_int,
    pub group: u_int,
    pub list: *mut cmds,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmds {
    pub tqh_first: *mut cmd,
    pub tqh_last: *mut *mut cmd,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd {
    pub entry: *const cmd_entry,
    pub args: *mut args,
    pub group: u_int,
    pub file: *mut ::core::ffi::c_char,
    pub line: u_int,
    pub parse_flags: ::core::ffi::c_int,
    pub qentry: C2Rust_Unnamed_33,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_33 {
    pub tqe_next: *mut cmd,
    pub tqe_prev: *mut *mut cmd,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd_entry {
    pub name: *const ::core::ffi::c_char,
    pub alias: *const ::core::ffi::c_char,
    pub args: args_parse,
    pub usage: *const ::core::ffi::c_char,
    pub source: cmd_entry_flag,
    pub target: cmd_entry_flag,
    pub flags: ::core::ffi::c_int,
    pub exec: Option<
        unsafe extern "C" fn(
            *mut cmd,
            *mut cmdq_item,
            &mut crate::app::driver::IoContext<'_>,
        ) -> cmd_retval,
    >,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct cmd_retval(pub ::core::ffi::c_int);
impl cmd_retval {
    pub const CMD_RETURN_ERROR: Self = Self(-1);
    pub const CMD_RETURN_NORMAL: Self = Self(0);
    pub const CMD_RETURN_WAIT: Self = Self(1);
    pub const CMD_RETURN_STOP: Self = Self(2);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd_entry_flag {
    pub flag: ::core::ffi::c_char,
    pub r#type: cmd_find_type,
    pub flags: ::core::ffi::c_int,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct C2Rust_Unnamed_38(pub ::core::ffi::c_uint);
impl C2Rust_Unnamed_38 {
    pub const NQ: Self = Self(0);
    pub const SQ: Self = Self(1);
    pub const DQ: Self = Self(2);
}
pub use crate::platform::libc_bindings::NULL;
pub const CMD_LIST_PRINT_ESCAPED: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const CMD_LIST_PRINT_NO_GROUPS: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_table: [*const cmd_entry; 93] = [
    &raw const cmd_attach_session_entry,
    &raw const cmd_bind_key_entry,
    &raw const cmd_break_pane_entry,
    &raw const cmd_capture_pane_entry,
    &raw const cmd_choose_buffer_entry,
    &raw const cmd_choose_client_entry,
    &raw const cmd_choose_tree_entry,
    &raw const cmd_clear_history_entry,
    &raw const cmd_clear_prompt_history_entry,
    &raw const cmd_clock_mode_entry,
    &raw const cmd_command_prompt_entry,
    &raw const cmd_confirm_before_entry,
    &raw const cmd_copy_mode_entry,
    &raw const cmd_customize_mode_entry,
    &raw const cmd_delete_buffer_entry,
    &raw const cmd_detach_client_entry,
    &raw const cmd_display_menu_entry,
    &raw const cmd_display_message_entry,
    &raw const cmd_display_popup_entry,
    &raw const cmd_display_panes_entry,
    &raw const cmd_find_window_entry,
    &raw const cmd_has_session_entry,
    &raw const cmd_if_shell_entry,
    &raw const cmd_join_pane_entry,
    &raw const cmd_kill_pane_entry,
    &raw const cmd_kill_server_entry,
    &raw const cmd_kill_session_entry,
    &raw const cmd_kill_window_entry,
    &raw const cmd_last_pane_entry,
    &raw const cmd_last_window_entry,
    &raw const cmd_link_window_entry,
    &raw const cmd_list_buffers_entry,
    &raw const cmd_list_clients_entry,
    &raw const cmd_list_commands_entry,
    &raw const cmd_list_keys_entry,
    &raw const cmd_list_panes_entry,
    &raw const cmd_list_sessions_entry,
    &raw const cmd_list_windows_entry,
    &raw const cmd_load_buffer_entry,
    &raw const cmd_lock_client_entry,
    &raw const cmd_lock_server_entry,
    &raw const cmd_lock_session_entry,
    &raw const cmd_move_pane_entry,
    &raw const cmd_move_window_entry,
    &raw const cmd_new_pane_entry,
    &raw const cmd_new_session_entry,
    &raw const cmd_new_window_entry,
    &raw const cmd_next_layout_entry,
    &raw const cmd_next_window_entry,
    &raw const cmd_paste_buffer_entry,
    &raw const cmd_pipe_pane_entry,
    &raw const cmd_previous_layout_entry,
    &raw const cmd_previous_window_entry,
    &raw const cmd_refresh_client_entry,
    &raw const cmd_rename_session_entry,
    &raw const cmd_rename_window_entry,
    &raw const cmd_resize_pane_entry,
    &raw const cmd_resize_window_entry,
    &raw const cmd_respawn_pane_entry,
    &raw const cmd_respawn_window_entry,
    &raw const cmd_rotate_window_entry,
    &raw const cmd_run_shell_entry,
    &raw const cmd_save_buffer_entry,
    &raw const cmd_select_layout_entry,
    &raw const cmd_select_pane_entry,
    &raw const cmd_select_window_entry,
    &raw const cmd_send_keys_entry,
    &raw const cmd_send_prefix_entry,
    &raw const cmd_server_access_entry,
    &raw const cmd_set_buffer_entry,
    &raw const cmd_set_environment_entry,
    &raw const cmd_set_hook_entry,
    &raw const cmd_set_option_entry,
    &raw const cmd_set_window_option_entry,
    &raw const cmd_show_buffer_entry,
    &raw const cmd_show_environment_entry,
    &raw const cmd_show_hooks_entry,
    &raw const cmd_show_messages_entry,
    &raw const cmd_show_options_entry,
    &raw const cmd_show_prompt_history_entry,
    &raw const cmd_show_window_options_entry,
    &raw const cmd_source_file_entry,
    &raw const cmd_split_window_entry,
    &raw const cmd_start_server_entry,
    &raw const cmd_suspend_client_entry,
    &raw const cmd_swap_pane_entry,
    &raw const cmd_swap_window_entry,
    &raw const cmd_switch_client_entry,
    &raw const cmd_switch_mode_entry,
    &raw const cmd_unbind_key_entry,
    &raw const cmd_unlink_window_entry,
    &raw const cmd_wait_for_entry,
    ::core::ptr::null::<cmd_entry>(),
];
static mut cmd_list_next_group: u_int = 1 as u_int;
pub(crate) unsafe fn cmd_log_argv(
    argc: ::core::ffi::c_int,
    argv: *mut *mut ::core::ffi::c_char,
    prefix: &CStr,
) {
    let mut i: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    while i < argc {
        log_debug(
            b"%s: argv[%d]=%s\0".as_ptr() as *const ::core::ffi::c_char,
            prefix.as_ptr(),
            i,
            *argv.offset(i as isize),
        );
        i += 1;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_prepend_argv(
    mut argc: *mut ::core::ffi::c_int,
    mut argv: *mut *mut *mut ::core::ffi::c_char,
    mut arg: *const ::core::ffi::c_char,
) {
    let mut new_argv: *mut *mut ::core::ffi::c_char =
        ::core::ptr::null_mut::<*mut ::core::ffi::c_char>();
    let mut i: ::core::ffi::c_int = 0;
    new_argv = xreallocarray(
        NULL,
        (*argc + 1 as ::core::ffi::c_int) as size_t,
        ::core::mem::size_of::<*mut ::core::ffi::c_char>(),
    ) as *mut *mut ::core::ffi::c_char;
    *new_argv.offset(0isize) = xstrdup(arg);
    i = 0 as ::core::ffi::c_int;
    while i < *argc {
        *new_argv.offset((1 as ::core::ffi::c_int + i) as isize) = *(*argv).offset(i as isize);
        i += 1;
    }
    free(*argv as *mut ::core::ffi::c_void);
    *argv = new_argv;
    *argc += 1;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_append_argv(
    mut argc: *mut ::core::ffi::c_int,
    mut argv: *mut *mut *mut ::core::ffi::c_char,
    mut arg: *const ::core::ffi::c_char,
) {
    *argv = xreallocarray(
        *argv as *mut ::core::ffi::c_void,
        (*argc + 1 as ::core::ffi::c_int) as size_t,
        ::core::mem::size_of::<*mut ::core::ffi::c_char>(),
    ) as *mut *mut ::core::ffi::c_char;
    let c2rust_fresh0 = *argc;
    *argc += 1;
    *(*argv).offset(c2rust_fresh0 as isize) = xstrdup(arg);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_pack_argv(
    mut argc: ::core::ffi::c_int,
    mut argv: *mut *mut ::core::ffi::c_char,
    mut buf: *mut ::core::ffi::c_char,
    mut len: size_t,
) -> ::core::ffi::c_int {
    let mut arglen: size_t = 0;
    let mut i: ::core::ffi::c_int = 0;
    if argc == 0 as ::core::ffi::c_int {
        return 0 as ::core::ffi::c_int;
    }
    cmd_log_argv(argc, argv, c"cmd_pack_argv");
    *buf = '\0' as ::core::ffi::c_char;
    i = 0 as ::core::ffi::c_int;
    while i < argc {
        if strlcpy(buf, *argv.offset(i as isize), len) >= len {
            return -1 as ::core::ffi::c_int;
        }
        arglen = strlen(*argv.offset(i as isize)).wrapping_add(1 as size_t);
        buf = buf.offset(arglen as isize);
        len = len.wrapping_sub(arglen);
        i += 1;
    }
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_unpack_argv(
    mut buf: *mut ::core::ffi::c_char,
    mut len: size_t,
    mut argc: ::core::ffi::c_int,
    mut argv: *mut *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut i: ::core::ffi::c_int = 0;
    let mut arglen: size_t = 0;
    if argc == 0 as ::core::ffi::c_int {
        return 0 as ::core::ffi::c_int;
    }
    if argc < 0 as ::core::ffi::c_int || argc > 1000 as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    *argv = xcalloc(
        argc as size_t,
        ::core::mem::size_of::<*mut ::core::ffi::c_char>(),
    ) as *mut *mut ::core::ffi::c_char;
    *buf.offset(len.wrapping_sub(1 as size_t) as isize) = '\0' as ::core::ffi::c_char;
    i = 0 as ::core::ffi::c_int;
    while i < argc {
        if len == 0 as size_t {
            cmd_free_argv(argc, *argv);
            return -1 as ::core::ffi::c_int;
        }
        arglen = strlen(buf).wrapping_add(1 as size_t);
        *(*argv).offset(i as isize) = xstrdup(buf);
        buf = buf.offset(arglen as isize);
        len = len.wrapping_sub(arglen);
        i += 1;
    }
    cmd_log_argv(argc, *argv, c"cmd_unpack_argv");
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_copy_argv(
    mut argc: ::core::ffi::c_int,
    mut argv: *mut *mut ::core::ffi::c_char,
) -> *mut *mut ::core::ffi::c_char {
    let mut new_argv: *mut *mut ::core::ffi::c_char =
        ::core::ptr::null_mut::<*mut ::core::ffi::c_char>();
    let mut i: ::core::ffi::c_int = 0;
    if argc == 0 as ::core::ffi::c_int {
        return ::core::ptr::null_mut::<*mut ::core::ffi::c_char>();
    }
    new_argv = xcalloc(
        (argc + 1 as ::core::ffi::c_int) as size_t,
        ::core::mem::size_of::<*mut ::core::ffi::c_char>(),
    ) as *mut *mut ::core::ffi::c_char;
    i = 0 as ::core::ffi::c_int;
    while i < argc {
        if !(*argv.offset(i as isize)).is_null() {
            *new_argv.offset(i as isize) = xstrdup(*argv.offset(i as isize));
        }
        i += 1;
    }
    return new_argv;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_free_argv(
    mut argc: ::core::ffi::c_int,
    mut argv: *mut *mut ::core::ffi::c_char,
) {
    let mut i: ::core::ffi::c_int = 0;
    if argc == 0 as ::core::ffi::c_int {
        return;
    }
    i = 0 as ::core::ffi::c_int;
    while i < argc {
        free(*argv.offset(i as isize) as *mut ::core::ffi::c_void);
        i += 1;
    }
    free(argv as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_stringify_argv(
    mut argc: ::core::ffi::c_int,
    mut argv: *mut *mut ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut buf: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut s: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut len: size_t = 0 as size_t;
    let mut i: ::core::ffi::c_int = 0;
    if argc == 0 as ::core::ffi::c_int {
        return xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
    }
    i = 0 as ::core::ffi::c_int;
    while i < argc {
        s = args_escape(*argv.offset(i as isize));
        log_debug(
            b"%s: %u %s = %s\0".as_ptr() as *const ::core::ffi::c_char,
            b"cmd_stringify_argv\0".as_ptr() as *const ::core::ffi::c_char,
            i,
            *argv.offset(i as isize),
            s,
        );
        len = len.wrapping_add(strlen(s).wrapping_add(1 as size_t));
        buf = xrealloc(buf as *mut ::core::ffi::c_void, len) as *mut ::core::ffi::c_char;
        if i == 0 as ::core::ffi::c_int {
            *buf = '\0' as ::core::ffi::c_char;
        } else {
            strlcat(buf, b" \0".as_ptr() as *const ::core::ffi::c_char, len);
        }
        strlcat(buf, s, len);
        free(s as *mut ::core::ffi::c_void);
        i += 1;
    }
    return buf;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_get_entry(mut cmd: *mut cmd) -> *const cmd_entry {
    return (*cmd).entry;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_get_args(mut cmd: *mut cmd) -> *mut args {
    return (*cmd).args;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_get_group(mut cmd: *mut cmd) -> u_int {
    return (*cmd).group;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_get_source(
    mut cmd: *mut cmd,
    mut file: *mut *const ::core::ffi::c_char,
    mut line: *mut u_int,
) {
    if !file.is_null() {
        *file = (*cmd).file;
    }
    if !line.is_null() {
        *line = (*cmd).line;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_get_parse_flags(mut cmd: *mut cmd) -> ::core::ffi::c_int {
    return (*cmd).parse_flags;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_get_alias(
    mut name: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut a: *mut options_array_item = ::core::ptr::null_mut::<options_array_item>();
    let mut wanted: size_t = 0;
    let mut n: size_t = 0;
    let mut equals: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    o = options_get_only(
        global_options,
        b"command-alias\0".as_ptr() as *const ::core::ffi::c_char,
    );
    if o.is_null() {
        return ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    wanted = strlen(name);
    a = options_array_first(o);
    while !a.is_null() {
        let text = options_array_item_string(a);
        equals = strchr(text, '=' as ::core::ffi::c_int);
        if !equals.is_null() {
            n = equals.offset_from(text) as size_t;
            if n == wanted && strncmp(name, text, n) == 0 as ::core::ffi::c_int {
                return xstrdup(equals.offset(1 as ::core::ffi::c_int as isize));
            }
        }
        a = options_array_next(a);
    }
    return ::core::ptr::null_mut::<::core::ffi::c_char>();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_find(
    mut name: *const ::core::ffi::c_char,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> *const cmd_entry {
    let mut r#loop: *mut *const cmd_entry = ::core::ptr::null_mut::<*const cmd_entry>();
    let mut entry: *const cmd_entry = ::core::ptr::null::<cmd_entry>();
    let mut found: *const cmd_entry = ::core::ptr::null::<cmd_entry>();
    let mut ambiguous: ::core::ffi::c_int = 0;
    let mut s: [::core::ffi::c_char; 8192] = [0; 8192];
    ambiguous = 0 as ::core::ffi::c_int;
    r#loop = &raw mut cmd_table as *mut *const cmd_entry;
    while !(*r#loop).is_null() {
        entry = *r#loop;
        if !(*entry).alias.is_null() && strcmp((*entry).alias, name) == 0 as ::core::ffi::c_int {
            ambiguous = 0 as ::core::ffi::c_int;
            found = entry;
            break;
        } else {
            if strncmp((*entry).name, name, strlen(name)) == 0 as ::core::ffi::c_int {
                if !found.is_null() {
                    ambiguous = 1 as ::core::ffi::c_int;
                }
                found = entry;
                if strcmp((*entry).name, name) == 0 as ::core::ffi::c_int {
                    break;
                }
            }
            r#loop = r#loop.offset(1);
        }
    }
    if ambiguous != 0 {
        *(&raw mut s as *mut ::core::ffi::c_char) = '\0' as ::core::ffi::c_char;
        r#loop = &raw mut cmd_table as *mut *const cmd_entry;
        while !(*r#loop).is_null() {
            entry = *r#loop;
            if strncmp((*entry).name, name, strlen(name)) == 0 as ::core::ffi::c_int {
                if strlcat(
                    &raw mut s as *mut ::core::ffi::c_char,
                    (*entry).name,
                    ::core::mem::size_of::<[::core::ffi::c_char; 8192]>(),
                ) >= ::core::mem::size_of::<[::core::ffi::c_char; 8192]>()
                {
                    break;
                }
                if strlcat(
                    &raw mut s as *mut ::core::ffi::c_char,
                    b", \0".as_ptr() as *const ::core::ffi::c_char,
                    ::core::mem::size_of::<[::core::ffi::c_char; 8192]>(),
                ) >= ::core::mem::size_of::<[::core::ffi::c_char; 8192]>()
                {
                    break;
                }
            }
            r#loop = r#loop.offset(1);
        }
        s[strlen(&raw mut s as *mut ::core::ffi::c_char).wrapping_sub(2 as size_t)] =
            '\0' as ::core::ffi::c_char;
        xasprintf(
            cause,
            b"ambiguous command: %s, could be: %s\0".as_ptr() as *const ::core::ffi::c_char,
            name,
            &raw mut s as *mut ::core::ffi::c_char,
        );
        return ::core::ptr::null::<cmd_entry>();
    } else {
        if found.is_null() {
            xasprintf(
                cause,
                b"unknown command: %s\0".as_ptr() as *const ::core::ffi::c_char,
                name,
            );
            return ::core::ptr::null::<cmd_entry>();
        }
        return found;
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_parse(
    mut values: *mut args_value,
    mut count: u_int,
    mut file: *const ::core::ffi::c_char,
    mut line: u_int,
    mut parse_flags: ::core::ffi::c_int,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> *mut cmd {
    let mut entry: *const cmd_entry = ::core::ptr::null::<cmd_entry>();
    let mut cmd: *mut cmd = ::core::ptr::null_mut::<cmd>();
    let mut args: *mut args = ::core::ptr::null_mut::<args>();
    let mut error: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if count == 0 as u_int || (*values.offset(0isize)).r#type.0 != args_type::ARGS_STRING.0 {
        xasprintf(
            cause,
            b"no command\0".as_ptr() as *const ::core::ffi::c_char,
        );
        return ::core::ptr::null_mut::<cmd>();
    }
    entry = cmd_find((*values.offset(0isize)).c2rust_unnamed.string, cause);
    if entry.is_null() {
        return ::core::ptr::null_mut::<cmd>();
    }
    args = args_parse(&raw const (*entry).args, values, count, &raw mut error);
    if args.is_null() && error.is_null() {
        xasprintf(
            cause,
            b"usage: %s %s\0".as_ptr() as *const ::core::ffi::c_char,
            (*entry).name,
            (*entry).usage,
        );
        return ::core::ptr::null_mut::<cmd>();
    }
    if args.is_null() {
        xasprintf(
            cause,
            b"command %s: %s\0".as_ptr() as *const ::core::ffi::c_char,
            (*entry).name,
            error,
        );
        free(error as *mut ::core::ffi::c_void);
        return ::core::ptr::null_mut::<cmd>();
    }
    cmd = xcalloc(1 as size_t, ::core::mem::size_of::<cmd>()) as *mut cmd;
    (*cmd).entry = entry;
    (*cmd).args = args;
    (*cmd).parse_flags = parse_flags;
    if !file.is_null() {
        (*cmd).file = xstrdup(file);
    }
    (*cmd).line = line;
    return cmd;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_free(mut cmd: *mut cmd) {
    free((*cmd).file as *mut ::core::ffi::c_void);
    args_free((*cmd).args);
    free(cmd as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_copy(
    mut cmd: *mut cmd,
    mut argc: ::core::ffi::c_int,
    mut argv: *mut *mut ::core::ffi::c_char,
) -> *mut cmd {
    let mut new_cmd: *mut cmd = ::core::ptr::null_mut::<cmd>();
    new_cmd = xcalloc(1 as size_t, ::core::mem::size_of::<cmd>()) as *mut cmd;
    (*new_cmd).entry = (*cmd).entry;
    (*new_cmd).args = args_copy((*cmd).args, argc, argv);
    if !(*cmd).file.is_null() {
        (*new_cmd).file = xstrdup((*cmd).file);
    }
    (*new_cmd).line = (*cmd).line;
    return new_cmd;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_print(mut cmd: *mut cmd) -> *mut ::core::ffi::c_char {
    let mut out: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut s: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    s = args_print((*cmd).args);
    if *s as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        xasprintf(
            &raw mut out,
            b"%s %s\0".as_ptr() as *const ::core::ffi::c_char,
            (*(*cmd).entry).name,
            s,
        );
    } else {
        out = xstrdup((*(*cmd).entry).name);
    }
    free(s as *mut ::core::ffi::c_void);
    return out;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_list_new() -> *mut cmd_list {
    let mut cmdlist: *mut cmd_list = ::core::ptr::null_mut::<cmd_list>();
    cmdlist = xcalloc(1 as size_t, ::core::mem::size_of::<cmd_list>()) as *mut cmd_list;
    (*cmdlist).references = 1 as ::core::ffi::c_int;
    let c2rust_fresh1 = cmd_list_next_group;
    cmd_list_next_group = cmd_list_next_group.wrapping_add(1);
    (*cmdlist).group = c2rust_fresh1;
    (*cmdlist).list = xcalloc(1 as size_t, ::core::mem::size_of::<cmds>()) as *mut cmds;
    (*(*cmdlist).list).tqh_first = ::core::ptr::null_mut::<cmd>();
    (*(*cmdlist).list).tqh_last = &raw mut (*(*cmdlist).list).tqh_first;
    return cmdlist;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_list_append(mut cmdlist: *mut cmd_list, mut cmd: *mut cmd) {
    (*cmd).group = (*cmdlist).group;
    (*cmd).qentry.tqe_next = ::core::ptr::null_mut::<cmd>();
    (*cmd).qentry.tqe_prev = (*(*cmdlist).list).tqh_last;
    *(*(*cmdlist).list).tqh_last = cmd;
    (*(*cmdlist).list).tqh_last = &raw mut (*cmd).qentry.tqe_next;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_list_append_all(mut cmdlist: *mut cmd_list, mut from: *mut cmd_list) {
    let mut cmd: *mut cmd = ::core::ptr::null_mut::<cmd>();
    cmd = (*(*from).list).tqh_first;
    while !cmd.is_null() {
        (*cmd).group = (*cmdlist).group;
        cmd = (*cmd).qentry.tqe_next;
    }
    if !(*(*from).list).tqh_first.is_null() {
        *(*(*cmdlist).list).tqh_last = (*(*from).list).tqh_first;
        (*(*(*from).list).tqh_first).qentry.tqe_prev = (*(*cmdlist).list).tqh_last;
        (*(*cmdlist).list).tqh_last = (*(*from).list).tqh_last;
        (*(*from).list).tqh_first = ::core::ptr::null_mut::<cmd>();
        (*(*from).list).tqh_last = &raw mut (*(*from).list).tqh_first;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_list_move(mut cmdlist: *mut cmd_list, mut from: *mut cmd_list) {
    if !(*(*from).list).tqh_first.is_null() {
        *(*(*cmdlist).list).tqh_last = (*(*from).list).tqh_first;
        (*(*(*from).list).tqh_first).qentry.tqe_prev = (*(*cmdlist).list).tqh_last;
        (*(*cmdlist).list).tqh_last = (*(*from).list).tqh_last;
        (*(*from).list).tqh_first = ::core::ptr::null_mut::<cmd>();
        (*(*from).list).tqh_last = &raw mut (*(*from).list).tqh_first;
    }
    let c2rust_fresh3 = cmd_list_next_group;
    cmd_list_next_group = cmd_list_next_group.wrapping_add(1);
    (*cmdlist).group = c2rust_fresh3;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_list_free(mut cmdlist: *mut cmd_list) {
    let mut cmd: *mut cmd = ::core::ptr::null_mut::<cmd>();
    let mut cmd1: *mut cmd = ::core::ptr::null_mut::<cmd>();
    (*cmdlist).references -= 1;
    if (*cmdlist).references != 0 as ::core::ffi::c_int {
        return;
    }
    cmd = (*(*cmdlist).list).tqh_first;
    while !cmd.is_null() && {
        cmd1 = (*cmd).qentry.tqe_next;
        1 as ::core::ffi::c_int != 0
    } {
        if !(*cmd).qentry.tqe_next.is_null() {
            (*(*cmd).qentry.tqe_next).qentry.tqe_prev = (*cmd).qentry.tqe_prev;
        } else {
            (*(*cmdlist).list).tqh_last = (*cmd).qentry.tqe_prev;
        }
        *(*cmd).qentry.tqe_prev = (*cmd).qentry.tqe_next;
        cmd_free(cmd);
        cmd = cmd1;
    }
    free((*cmdlist).list as *mut ::core::ffi::c_void);
    free(cmdlist as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_list_copy(
    mut cmdlist: *const cmd_list,
    mut argc: ::core::ffi::c_int,
    mut argv: *mut *mut ::core::ffi::c_char,
) -> *mut cmd_list {
    let mut cmd: *mut cmd = ::core::ptr::null_mut::<cmd>();
    let mut new_cmdlist: *mut cmd_list = ::core::ptr::null_mut::<cmd_list>();
    let mut new_cmd: *mut cmd = ::core::ptr::null_mut::<cmd>();
    let mut group: u_int = (*cmdlist).group;
    let mut s: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    s = cmd_list_print(cmdlist, 0 as ::core::ffi::c_int);
    log_debug(
        b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"cmd_list_copy\0".as_ptr() as *const ::core::ffi::c_char,
        s,
    );
    free(s as *mut ::core::ffi::c_void);
    new_cmdlist = cmd_list_new();
    cmd = (*(*cmdlist).list).tqh_first;
    while !cmd.is_null() {
        if (*cmd).group != group {
            let c2rust_fresh2 = cmd_list_next_group;
            cmd_list_next_group = cmd_list_next_group.wrapping_add(1);
            (*new_cmdlist).group = c2rust_fresh2;
            group = (*cmd).group;
        }
        new_cmd = cmd_copy(cmd, argc, argv) as *mut cmd;
        cmd_list_append(new_cmdlist, new_cmd);
        cmd = (*cmd).qentry.tqe_next;
    }
    s = cmd_list_print(new_cmdlist, 0 as ::core::ffi::c_int);
    log_debug(
        b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"cmd_list_copy\0".as_ptr() as *const ::core::ffi::c_char,
        s,
    );
    free(s as *mut ::core::ffi::c_void);
    return new_cmdlist;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_list_print(
    mut cmdlist: *const cmd_list,
    mut flags: ::core::ffi::c_int,
) -> *mut ::core::ffi::c_char {
    let mut cmd: *mut cmd = ::core::ptr::null_mut::<cmd>();
    let mut next: *mut cmd = ::core::ptr::null_mut::<cmd>();
    let mut buf: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut this: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut len: size_t = 0;
    let mut separator: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut escaped: ::core::ffi::c_int = flags & CMD_LIST_PRINT_ESCAPED;
    let mut no_groups: ::core::ffi::c_int = flags & CMD_LIST_PRINT_NO_GROUPS;
    let mut single_separator: *const ::core::ffi::c_char = if escaped != 0 {
        b" \\; \0".as_ptr() as *const ::core::ffi::c_char
    } else {
        b" ; \0".as_ptr() as *const ::core::ffi::c_char
    };
    let mut double_separator: *const ::core::ffi::c_char = if escaped != 0 {
        b" \\;\\; \0".as_ptr() as *const ::core::ffi::c_char
    } else {
        b" ;; \0".as_ptr() as *const ::core::ffi::c_char
    };
    len = 1 as size_t;
    buf = xcalloc(1 as size_t, len) as *mut ::core::ffi::c_char;
    cmd = (*(*cmdlist).list).tqh_first;
    while !cmd.is_null() {
        this = cmd_print(cmd);
        len = len.wrapping_add(strlen(this).wrapping_add(6 as size_t));
        buf = xrealloc(buf as *mut ::core::ffi::c_void, len) as *mut ::core::ffi::c_char;
        strlcat(buf, this, len);
        next = (*cmd).qentry.tqe_next;
        if !next.is_null() {
            if no_groups == 0 && (*cmd).group != (*next).group {
                separator = double_separator;
            } else {
                separator = single_separator;
            }
            strlcat(buf, separator, len);
        }
        free(this as *mut ::core::ffi::c_void);
        cmd = (*cmd).qentry.tqe_next;
    }
    return buf;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_list_first(mut cmdlist: *mut cmd_list) -> *mut cmd {
    return (*(*cmdlist).list).tqh_first;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_list_next(mut cmd: *mut cmd) -> *mut cmd {
    return (*cmd).qentry.tqe_next;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_list_all_have(
    mut cmdlist: *mut cmd_list,
    mut flag: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut cmd: *mut cmd = ::core::ptr::null_mut::<cmd>();
    cmd = (*(*cmdlist).list).tqh_first;
    while !cmd.is_null() {
        if !(*(*cmd).entry).flags & flag != 0 {
            return 0 as ::core::ffi::c_int;
        }
        cmd = (*cmd).qentry.tqe_next;
    }
    return 1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_list_any_have(
    mut cmdlist: *mut cmd_list,
    mut flag: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut cmd: *mut cmd = ::core::ptr::null_mut::<cmd>();
    cmd = (*(*cmdlist).list).tqh_first;
    while !cmd.is_null() {
        if (*(*cmd).entry).flags & flag != 0 {
            return 1 as ::core::ffi::c_int;
        }
        cmd = (*cmd).qentry.tqe_next;
    }
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_mouse_at(
    mut wp: *mut window_pane,
    mut m: *mut mouse_event,
    mut xp: *mut u_int,
    mut yp: *mut u_int,
    mut last: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut x: u_int = 0;
    let mut y: u_int = 0;
    if last != 0 {
        x = (*m).lx.wrapping_add((*m).ox);
        y = (*m).ly.wrapping_add((*m).oy);
    } else {
        x = (*m).x.wrapping_add((*m).ox);
        y = (*m).y.wrapping_add((*m).oy);
    }
    log_debug(
        b"%s: x=%u, y=%u%s\0".as_ptr() as *const ::core::ffi::c_char,
        b"cmd_mouse_at\0".as_ptr() as *const ::core::ffi::c_char,
        x,
        y,
        if last != 0 {
            b" (last)\0".as_ptr() as *const ::core::ffi::c_char
        } else {
            b"\0".as_ptr() as *const ::core::ffi::c_char
        },
    );
    if (*m).statusat == 0 as ::core::ffi::c_int && y >= (*m).statuslines {
        y = y.wrapping_sub((*m).statuslines);
    }
    if (x as ::core::ffi::c_int) < (*wp).xoff
        || x as ::core::ffi::c_int >= (*wp).xoff + (*wp).sx as ::core::ffi::c_int
    {
        return -1 as ::core::ffi::c_int;
    }
    if (y as ::core::ffi::c_int) < (*wp).yoff
        || y as ::core::ffi::c_int >= (*wp).yoff + (*wp).sy as ::core::ffi::c_int
    {
        return -1 as ::core::ffi::c_int;
    }
    if !xp.is_null() {
        *xp = x.wrapping_sub((*wp).xoff as u_int);
    }
    if !yp.is_null() {
        *yp = y.wrapping_sub((*wp).yoff as u_int);
    }
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_mouse_window(
    mut m: *mut mouse_event,
    mut sp: *mut *mut session,
) -> *mut winlink {
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    if (*m).valid == 0 {
        return ::core::ptr::null_mut::<winlink>();
    }
    if (*m).s == -1 as ::core::ffi::c_int || {
        s = session_find_by_id(SessionId::new((*m).s as u_int));
        s.is_null()
    } {
        return ::core::ptr::null_mut::<winlink>();
    }
    if (*m).w == -1 as ::core::ffi::c_int {
        wl = (*s).curw;
    } else {
        w = window_find_by_id(WindowId::new((*m).w as u_int));
        if w.is_null() {
            return ::core::ptr::null_mut::<winlink>();
        }
        wl = winlink_find_by_window(&raw mut (*s).windows, w);
    }
    if !sp.is_null() {
        *sp = s;
    }
    return wl;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_mouse_pane(
    mut m: *mut mouse_event,
    mut sp: *mut *mut session,
    mut wlp: *mut *mut winlink,
) -> *mut window_pane {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    wl = cmd_mouse_window(m, sp);
    if wl.is_null() {
        return ::core::ptr::null_mut::<window_pane>();
    }
    if (*m).wp == -1 as ::core::ffi::c_int {
        wp = (*(*wl).window).active;
    } else {
        wp = window_pane_find_by_id(PaneId::new((*m).wp as u_int));
        if wp.is_null() {
            return ::core::ptr::null_mut::<window_pane>();
        }
        if window_has_pane((*wl).window, wp) == 0 {
            return ::core::ptr::null_mut::<window_pane>();
        }
    }
    if !(*(*wl).window).modal.is_null() && wp != (*(*wl).window).modal {
        return ::core::ptr::null_mut::<window_pane>();
    }
    if !wlp.is_null() {
        *wlp = wl;
    }
    return wp;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_template_replace(
    mut template: *const ::core::ffi::c_char,
    mut s: *const ::core::ffi::c_char,
    mut idx: ::core::ffi::c_int,
) -> *mut ::core::ffi::c_char {
    let mut ch: ::core::ffi::c_char = 0;
    let mut buf: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut ptr: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut cp: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let dquote: [::core::ffi::c_char; 6] =
        ::core::mem::transmute::<[u8; 6], [::core::ffi::c_char; 6]>(*b"\"\\$;~\0");
    let mut replaced: ::core::ffi::c_int = 0;
    let mut len: size_t = 0;
    let mut slen: size_t = 0;
    let mut quote: C2Rust_Unnamed_38 = C2Rust_Unnamed_38::NQ;
    if (strchr(template, '%' as ::core::ffi::c_int) as *const ::core::ffi::c_char).is_null() {
        return xstrdup(template);
    }
    buf = xmalloc(1 as size_t) as *mut ::core::ffi::c_char;
    *buf = '\0' as ::core::ffi::c_char;
    len = 0 as size_t;
    replaced = 0 as ::core::ffi::c_int;
    ptr = template;
    's_186: while *ptr as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        's_167: {
            let c2rust_fresh4 = ptr;
            ptr = ptr.offset(1);
            ch = *c2rust_fresh4;
            match ch as ::core::ffi::c_int {
                37 => {
                    if *ptr as ::core::ffi::c_int >= '1' as ::core::ffi::c_int
                        && *ptr as ::core::ffi::c_int <= '9' as ::core::ffi::c_int
                        && *ptr as ::core::ffi::c_int - '0' as ::core::ffi::c_int == idx
                    {
                        ptr = ptr.offset(1);
                        quote = C2Rust_Unnamed_38::NQ;
                        if *ptr as ::core::ffi::c_int == '%' as ::core::ffi::c_int {
                            quote = C2Rust_Unnamed_38::DQ;
                            ptr = ptr.offset(1);
                        }
                    } else if *ptr as ::core::ffi::c_int != '%' as ::core::ffi::c_int
                        || replaced != 0
                    {
                        break 's_167;
                    } else {
                        replaced = 1 as ::core::ffi::c_int;
                        ptr = ptr.offset(1);
                        quote = C2Rust_Unnamed_38::SQ;
                        if *ptr as ::core::ffi::c_int == '%' as ::core::ffi::c_int {
                            quote = C2Rust_Unnamed_38::DQ;
                            ptr = ptr.offset(1);
                        }
                    }
                    slen = strlen(s);
                    if slen >= (SIZE_MAX as size_t).wrapping_div(4 as size_t)
                        || len
                            > (SIZE_MAX as size_t)
                                .wrapping_sub(slen.wrapping_mul(4 as size_t))
                                .wrapping_sub(1 as size_t)
                    {
                        fatalx(b"argument too long\0".as_ptr() as *const ::core::ffi::c_char);
                    }
                    buf = xrealloc(
                        buf as *mut ::core::ffi::c_void,
                        len.wrapping_add(slen.wrapping_mul(4 as size_t))
                            .wrapping_add(1 as size_t),
                    ) as *mut ::core::ffi::c_char;
                    cp = s;
                    while *cp as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
                        if quote.0 == C2Rust_Unnamed_38::SQ.0
                            && *cp as ::core::ffi::c_int == '\'' as ::core::ffi::c_int
                        {
                            let c2rust_fresh5 = len;
                            len = len.wrapping_add(1);
                            *buf.offset(c2rust_fresh5 as isize) = '\'' as ::core::ffi::c_char;
                            let c2rust_fresh6 = len;
                            len = len.wrapping_add(1);
                            *buf.offset(c2rust_fresh6 as isize) = '\\' as ::core::ffi::c_char;
                            let c2rust_fresh7 = len;
                            len = len.wrapping_add(1);
                            *buf.offset(c2rust_fresh7 as isize) = '\'' as ::core::ffi::c_char;
                            let c2rust_fresh8 = len;
                            len = len.wrapping_add(1);
                            *buf.offset(c2rust_fresh8 as isize) = '\'' as ::core::ffi::c_char;
                        } else {
                            if quote.0 == C2Rust_Unnamed_38::DQ.0
                                && !(strchr(
                                    &raw const dquote as *const ::core::ffi::c_char,
                                    *cp as ::core::ffi::c_int,
                                )
                                    as *const ::core::ffi::c_char)
                                    .is_null()
                            {
                                let c2rust_fresh9 = len;
                                len = len.wrapping_add(1);
                                *buf.offset(c2rust_fresh9 as isize) = '\\' as ::core::ffi::c_char;
                            }
                            let c2rust_fresh10 = len;
                            len = len.wrapping_add(1);
                            *buf.offset(c2rust_fresh10 as isize) = *cp;
                        }
                        cp = cp.offset(1);
                    }
                    *buf.offset(len as isize) = '\0' as ::core::ffi::c_char;
                    continue 's_186;
                }
                _ => {}
            }
        }
        if len > (SIZE_MAX as size_t).wrapping_sub(2 as size_t) {
            fatalx(b"argument too long\0".as_ptr() as *const ::core::ffi::c_char);
        }
        buf = xrealloc(
            buf as *mut ::core::ffi::c_void,
            len.wrapping_add(2 as size_t),
        ) as *mut ::core::ffi::c_char;
        let c2rust_fresh11 = len;
        len = len.wrapping_add(1);
        *buf.offset(c2rust_fresh11 as isize) = ch;
        *buf.offset(len as isize) = '\0' as ::core::ffi::c_char;
    }
    log_debug(
        b"%s: %s -> %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"cmd_template_replace\0".as_ptr() as *const ::core::ffi::c_char,
        template,
        buf,
    );
    return buf;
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
            output.status.code(),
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
            log_fixture_argv();
        }
    }

    unsafe fn log_fixture_argv() {
        let ascii = CString::new("foo").unwrap();
        let raw = CString::new(b"caf\xe9 \xff".as_slice()).unwrap();
        let mut argv = [ascii.as_ptr().cast_mut(), raw.as_ptr().cast_mut()];
        cmd_log_argv(2, argv.as_mut_ptr(), c"cmd_pack_argv");
        cmd_log_argv(2, argv.as_mut_ptr(), c"job_run:");
        cmd_log_argv(0, argv.as_mut_ptr(), c"args_copy");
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
        formatted.extend_from_slice(index.to_string().as_bytes());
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
        std::fs::create_dir_all(&run_root)
            .expect("failed to create cmd_log_argv capture directory");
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
}
