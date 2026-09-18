use crate::src::platform::libc_bindings::{free, sscanf, strcmp, strtonum, tcgetattr};
pub use crate::src::command::cmd_find::cmd_find_state;
use crate::src::command::cmd_find::cmd_find_from_session;
use crate::src::environment::{environ, environ_create, environ_put};
pub use crate::src::mux::session::{
    client_file, options, session, session_create, session_destroy, session_find, session_group,
    session_group_add, session_group_contains, session_group_find, session_group_new,
    session_group_synchronize_to, session_select, tmuxpeer,
};
pub use crate::src::app::server_client::client;
use crate::src::app::server_client::{
    server_client_check_nested, server_client_get_cwd, server_client_open,
    server_client_set_flags, server_client_set_key_table, server_client_set_session,
};
pub use crate::src::ui::status::status_line;
pub use crate::src::terminal::tty::tty;
use crate::src::mux::window::winlinks_RB_MINMAX;
pub use crate::src::mux::window::{layout_cell, winlink, winlinks, window, window_pane};

unsafe extern "C" {
    pub type args;
    pub type hyperlinks;
    pub type screen_write_cline;
    pub type screen_sel;
    pub type screen_titles;
    pub type menu_data;
    pub type window_pane_prompt;
    pub type prompt;
    pub type format_tree;
    pub type cmdq_item;
    pub type input_ctx;
    pub type spawn_editor_state;
    pub type cmds;
    pub type input_request;
    pub type redraw_scene;
    pub type tty_key;
    pub type tty_code;
    pub type format_job_tree;
    pub type control_state;
    pub type cmdq_list;
    pub type cmd;
    pub type options_entry;
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    static mut global_s_options: *mut options;
    unsafe fn clean_name(
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn check_name(_: *const ::core::ffi::c_char) -> ::core::ffi::c_int;
    unsafe fn proc_send(
        _: *mut tmuxpeer,
        _: msgtype,
        _: ::core::ffi::c_int,
        _: *const ::core::ffi::c_void,
        _: size_t,
    ) -> ::core::ffi::c_int;
    static mut cfg_finished: ::core::ffi::c_int;
    unsafe fn cfg_show_causes(_: *mut session);
    unsafe fn format_single(
        _: *mut cmdq_item,
        _: *const ::core::ffi::c_char,
        _: *mut client,
        _: *mut session,
        _: *mut winlink,
        _: *mut window_pane,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn events_fire_session(_: *const ::core::ffi::c_char, _: *mut session);
    unsafe fn options_create(_: *mut options) -> *mut options;
    unsafe fn options_get_string(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> *const ::core::ffi::c_char;
    unsafe fn options_get_number(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_longlong;
    unsafe fn options_set_string(
        _: *mut options,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
        _: *const ::core::ffi::c_char,
        ...
    ) -> *mut options_entry;
    unsafe fn environ_update(_: *mut options, _: *mut environ, _: *mut environ);
    unsafe fn args_to_vector(
        _: *mut args,
        _: *mut ::core::ffi::c_int,
        _: *mut *mut *mut ::core::ffi::c_char,
    );
    unsafe fn args_has(_: *mut args, _: u_char) -> ::core::ffi::c_int;
    unsafe fn args_get(_: *mut args, _: u_char) -> *const ::core::ffi::c_char;
    unsafe fn args_count(_: *mut args) -> u_int;
    unsafe fn args_first_value(_: *mut args, _: u_char) -> *mut args_value;
    unsafe fn args_next_value(_: *mut args_value) -> *mut args_value;
    unsafe fn cmd_free_argv(_: ::core::ffi::c_int, _: *mut *mut ::core::ffi::c_char);
    unsafe fn cmd_get_entry(_: *mut cmd) -> *const cmd_entry;
    unsafe fn cmd_get_args(_: *mut cmd) -> *mut args;
    unsafe fn cmd_attach_session(
        _: *mut cmdq_item,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
        _: *const ::core::ffi::c_char,
    ) -> cmd_retval;
    unsafe fn cmdq_get_client(_: *mut cmdq_item) -> *mut client;
    unsafe fn cmdq_get_target(_: *mut cmdq_item) -> *mut cmd_find_state;
    unsafe fn cmdq_get_current(_: *mut cmdq_item) -> *mut cmd_find_state;
    unsafe fn cmdq_get_flags(_: *mut cmdq_item) -> ::core::ffi::c_int;
    unsafe fn cmdq_insert_hook(
        _: *mut session,
        _: *mut cmdq_item,
        _: *mut cmd_find_state,
        _: *const ::core::ffi::c_char,
        ...
    );
    unsafe fn cmdq_print(_: *mut cmdq_item, _: *const ::core::ffi::c_char, ...);
    unsafe fn cmdq_error(_: *mut cmdq_item, _: *const ::core::ffi::c_char, ...);
    unsafe fn fatal(_: *const ::core::ffi::c_char, ...) -> !;
    unsafe fn spawn_window(
        _: *mut spawn_context,
        _: *mut *mut ::core::ffi::c_char,
    ) -> *mut winlink;
}
pub use crate::src::platform::libc_bindings::{
    __pid_t, __suseconds_t, __time_t, __u_char, __u_int, __u_short, cc_t, pid_t, size_t,
    speed_t, tcflag_t, termios, termios_input_speed as C2Rust_Unnamed_0,
    termios_output_speed as C2Rust_Unnamed, time_t, timeval, u_char, u_int, u_short, uint8_t,
    uint64_t, USHRT_MAX, __SHRT_MAX__,
};
pub use crate::runtime::{bufferevent, bufferevent_data_cb, bufferevent_event_cb, evbuffer, evbuffer_eol_style, event};
pub use crate::src::platform::libc_bindings::bitstr_t;
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct msgtype(pub ::core::ffi::c_uint);
impl msgtype {
    pub const MSG_VERSION: Self = Self(12);
    pub const MSG_IDENTIFY_FLAGS: Self = Self(100);
    pub const MSG_IDENTIFY_TERM: Self = Self(101);
    pub const MSG_IDENTIFY_TTYNAME: Self = Self(102);
    pub const MSG_IDENTIFY_OLDCWD: Self = Self(103);
    pub const MSG_IDENTIFY_STDIN: Self = Self(104);
    pub const MSG_IDENTIFY_ENVIRON: Self = Self(105);
    pub const MSG_IDENTIFY_DONE: Self = Self(106);
    pub const MSG_IDENTIFY_CLIENTPID: Self = Self(107);
    pub const MSG_IDENTIFY_CWD: Self = Self(108);
    pub const MSG_IDENTIFY_FEATURES: Self = Self(109);
    pub const MSG_IDENTIFY_STDOUT: Self = Self(110);
    pub const MSG_IDENTIFY_LONGFLAGS: Self = Self(111);
    pub const MSG_IDENTIFY_TERMINFO: Self = Self(112);
    pub const MSG_COMMAND: Self = Self(200);
    pub const MSG_DETACH: Self = Self(201);
    pub const MSG_DETACHKILL: Self = Self(202);
    pub const MSG_EXIT: Self = Self(203);
    pub const MSG_EXITED: Self = Self(204);
    pub const MSG_EXITING: Self = Self(205);
    pub const MSG_LOCK: Self = Self(206);
    pub const MSG_READY: Self = Self(207);
    pub const MSG_RESIZE: Self = Self(208);
    pub const MSG_SHELL: Self = Self(209);
    pub const MSG_SHUTDOWN: Self = Self(210);
    pub const MSG_OLDSTDERR: Self = Self(211);
    pub const MSG_OLDSTDIN: Self = Self(212);
    pub const MSG_OLDSTDOUT: Self = Self(213);
    pub const MSG_SUSPEND: Self = Self(214);
    pub const MSG_UNLOCK: Self = Self(215);
    pub const MSG_WAKEUP: Self = Self(216);
    pub const MSG_EXEC: Self = Self(217);
    pub const MSG_FLAGS: Self = Self(218);
    pub const MSG_READ_OPEN: Self = Self(300);
    pub const MSG_READ: Self = Self(301);
    pub const MSG_READ_DONE: Self = Self(302);
    pub const MSG_WRITE_OPEN: Self = Self(303);
    pub const MSG_WRITE: Self = Self(304);
    pub const MSG_WRITE_READY: Self = Self(305);
    pub const MSG_WRITE_CLOSE: Self = Self(306);
    pub const MSG_READ_CANCEL: Self = Self(307);
    pub const MSG_WRITE_DONE: Self = Self(308);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd_list {
    pub references: ::core::ffi::c_int,
    pub group: u_int,
    pub list: *mut cmds,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct args_type(pub ::core::ffi::c_uint);
impl args_type {
    pub const ARGS_NONE: Self = Self(0);
    pub const ARGS_STRING: Self = Self(1);
    pub const ARGS_COMMANDS: Self = Self(2);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct args_value {
    pub r#type: args_type,
    pub c2rust_unnamed: C2Rust_Unnamed_38,
    pub cached: *mut ::core::ffi::c_char,
    pub entry: C2Rust_Unnamed_37,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_37 {
    pub tqe_next: *mut args_value,
    pub tqe_prev: *mut *mut args_value,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed_38 {
    pub string: *mut ::core::ffi::c_char,
    pub cmdlist: *mut cmd_list,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct args_parse_type(pub ::core::ffi::c_uint);
impl args_parse_type {
    pub const ARGS_PARSE_INVALID: Self = Self(0);
    pub const ARGS_PARSE_STRING: Self = Self(1);
    pub const ARGS_PARSE_COMMANDS_OR_STRING: Self = Self(2);
    pub const ARGS_PARSE_COMMANDS: Self = Self(3);
}
pub type args_parse_cb = Option<
    unsafe extern "C" fn(
        *mut args,
        u_int,
        *mut *mut ::core::ffi::c_char,
    ) -> args_parse_type,
>;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct args_parse {
    pub template: *const ::core::ffi::c_char,
    pub lower: ::core::ffi::c_int,
    pub upper: ::core::ffi::c_int,
    pub cb: args_parse_cb,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct cmd_find_type(pub ::core::ffi::c_uint);
impl cmd_find_type {
    pub const CMD_FIND_PANE: Self = Self(0);
    pub const CMD_FIND_WINDOW: Self = Self(1);
    pub const CMD_FIND_SESSION: Self = Self(2);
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
    pub exec: Option<unsafe extern "C" fn(*mut cmd, *mut cmdq_item) -> cmd_retval>,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct spawn_context {
    pub item: *mut cmdq_item,
    pub s: *mut session,
    pub wl: *mut winlink,
    pub tc: *mut client,
    pub wp0: *mut window_pane,
    pub lc: *mut layout_cell,
    pub name: *const ::core::ffi::c_char,
    pub argv: *mut *mut ::core::ffi::c_char,
    pub argc: ::core::ffi::c_int,
    pub environ: *mut environ,
    pub idx: ::core::ffi::c_int,
    pub cwd: *const ::core::ffi::c_char,
    pub flags: ::core::ffi::c_int,
}
pub use crate::src::platform::libc_bindings::NULL;
pub const RB_NEGINF: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
pub const CMD_FIND_CANFAIL: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const CMDQ_STATE_REPEAT: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const CMD_STARTSERVER: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const CLIENT_ATTACHED: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const CLIENT_CONTROL: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const CMD_TARGET_SESSION_USAGE: [::core::ffi::c_char; 20] = unsafe {
    ::core::mem::transmute::<
        [u8; 20],
        [::core::ffi::c_char; 20],
    >(*b"[-t target-session]\0")
};
pub const NEW_SESSION_TEMPLATE: [::core::ffi::c_char; 17] = unsafe {
    ::core::mem::transmute::<[u8; 17], [::core::ffi::c_char; 17]>(*b"#{session_name}:\0")
};
#[unsafe(no_mangle)]
pub static mut cmd_new_session_entry: cmd_entry = cmd_entry {
    name: b"new-session\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"new\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"Ac:dDe:EF:f:n:Ps:t:x:Xy:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: -1 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-AdDEPX] [-c start-directory] [-e environment] [-F format] [-f flags] [-n window-name] [-s session-name] [-t target-session] [-x width] [-y height] [shell-command [argument ...]]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    target: cmd_entry_flag {
        flag: 't' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_SESSION,
        flags: CMD_FIND_CANFAIL,
    },
    flags: CMD_STARTSERVER,
    exec: Some(
        cmd_new_session_exec
            as unsafe extern "C" fn(*mut cmd, *mut cmdq_item) -> cmd_retval,
    ),
};
#[unsafe(no_mangle)]
pub static mut cmd_has_session_entry: cmd_entry = cmd_entry {
    name: b"has-session\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"has\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"t:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 0 as ::core::ffi::c_int,
        cb: None,
    },
    usage: CMD_TARGET_SESSION_USAGE.as_ptr(),
    source: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    target: cmd_entry_flag {
        flag: 't' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_SESSION,
        flags: 0 as ::core::ffi::c_int,
    },
    flags: 0 as ::core::ffi::c_int,
    exec: Some(
        cmd_new_session_exec
            as unsafe extern "C" fn(*mut cmd, *mut cmdq_item) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_new_session_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut current: *mut cmd_find_state = cmdq_get_current(item);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut c: *mut client = cmdq_get_client(item);
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut r#as: *mut session = ::core::ptr::null_mut::<session>();
    let mut groupwith: *mut session = ::core::ptr::null_mut::<session>();
    let mut env: *mut environ = ::core::ptr::null_mut::<environ>();
    let mut oo: *mut options = ::core::ptr::null_mut::<options>();
    let mut tio: termios = termios {
        c_iflag: 0,
        c_oflag: 0,
        c_cflag: 0,
        c_lflag: 0,
        c_line: 0,
        c_cc: [0; 32],
        c2rust_unnamed: C2Rust_Unnamed_0 { __ispeed: 0 },
        c2rust_unnamed_0: C2Rust_Unnamed { __ospeed: 0 },
    };
    let mut tiop: *mut termios = ::core::ptr::null_mut::<termios>();
    let mut sg: *mut session_group = ::core::ptr::null_mut::<session_group>();
    let mut errstr: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut template: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut group: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut tmp: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut cwd: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut cp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut ename: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut wname: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut sname: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut prefix: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut detached: ::core::ffi::c_int = 0;
    let mut already_attached: ::core::ffi::c_int = 0;
    let mut is_control: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    let mut dsx: u_int = 0;
    let mut dsy: u_int = 0;
    let mut count: u_int = args_count(args);
    let mut sc: spawn_context = spawn_context {
        item: ::core::ptr::null_mut::<cmdq_item>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        tc: ::core::ptr::null_mut::<client>(),
        wp0: ::core::ptr::null_mut::<window_pane>(),
        lc: ::core::ptr::null_mut::<layout_cell>(),
        name: ::core::ptr::null::<::core::ffi::c_char>(),
        argv: ::core::ptr::null_mut::<*mut ::core::ffi::c_char>(),
        argc: 0,
        environ: ::core::ptr::null_mut::<environ>(),
        idx: 0,
        cwd: ::core::ptr::null::<::core::ffi::c_char>(),
        flags: 0,
    };
    let mut retval: cmd_retval = cmd_retval::CMD_RETURN_NORMAL;
    let mut fs: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    let mut av: *mut args_value = ::core::ptr::null_mut::<args_value>();
    if cmd_get_entry(self_0) == &raw const cmd_has_session_entry {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if args_has(args, 't' as u_char) != 0
        && (count != 0 as u_int || args_has(args, 'n' as u_char) != 0)
    {
        cmdq_error(
            item,
            b"command or window name given with target\0".as_ptr()
                as *const ::core::ffi::c_char,
        );
        return cmd_retval::CMD_RETURN_ERROR;
    }
    tmp = args_get(args, 'n' as u_char);
    if !tmp.is_null() {
        ename = format_single(
            item,
            tmp,
            c,
            ::core::ptr::null_mut::<session>(),
            ::core::ptr::null_mut::<winlink>(),
            ::core::ptr::null_mut::<window_pane>(),
        );
        if check_name(ename) == 0 {
            cmdq_error(
                item,
                b"invalid window name: %s\0".as_ptr() as *const ::core::ffi::c_char,
                ename,
            );
            free(ename as *mut ::core::ffi::c_void);
            return cmd_retval::CMD_RETURN_ERROR;
        }
        wname = clean_name(ename, 0 as ::core::ffi::c_int);
        free(ename as *mut ::core::ffi::c_void);
    }
    '_fail: {
        tmp = args_get(args, 's' as u_char);
        if !tmp.is_null() {
            ename = format_single(
                item,
                tmp,
                c,
                ::core::ptr::null_mut::<session>(),
                ::core::ptr::null_mut::<winlink>(),
                ::core::ptr::null_mut::<window_pane>(),
            );
            if check_name(ename) == 0 {
                cmdq_error(
                    item,
                    b"invalid session name: %s\0".as_ptr() as *const ::core::ffi::c_char,
                    ename,
                );
                free(ename as *mut ::core::ffi::c_void);
                break '_fail;
            } else {
                sname = clean_name(ename, 0 as ::core::ffi::c_int);
                free(ename as *mut ::core::ffi::c_void);
            }
        }
        if args_has(args, 'A' as u_char) != 0 {
            if !sname.is_null() {
                r#as = session_find(sname);
            } else {
                r#as = (*target).s;
            }
            if !r#as.is_null() {
                retval = cmd_attach_session(
                    item,
                    (*r#as).name,
                    args_has(args, 'D' as u_char),
                    args_has(args, 'X' as u_char),
                    0 as ::core::ffi::c_int,
                    args_get(args, 'c' as u_char),
                    args_has(args, 'E' as u_char),
                    args_get(args, 'f' as u_char),
                );
                free(wname as *mut ::core::ffi::c_void);
                free(sname as *mut ::core::ffi::c_void);
                return retval;
            }
        }
        if !sname.is_null() && !session_find(sname).is_null() {
            cmdq_error(
                item,
                b"duplicate session: %s\0".as_ptr() as *const ::core::ffi::c_char,
                sname,
            );
        } else {
            group = args_get(args, 't' as u_char);
            if !group.is_null() {
                groupwith = (*target).s;
                if groupwith.is_null() {
                    sg = session_group_find(group);
                } else {
                    sg = session_group_contains(groupwith);
                }
                if !sg.is_null() {
                    prefix = xstrdup((*sg).name);
                } else if !groupwith.is_null() {
                    prefix = xstrdup((*groupwith).name);
                } else if check_name(group) == 0 {
                    cmdq_error(
                        item,
                        b"invalid session group name: %s\0".as_ptr()
                            as *const ::core::ffi::c_char,
                        group,
                    );
                    break '_fail;
                } else {
                    prefix = clean_name(group, 0 as ::core::ffi::c_int);
                }
            }
            detached = args_has(args, 'd' as u_char);
            if c.is_null() {
                detached = 1 as ::core::ffi::c_int;
            } else if (*c).flags & CLIENT_CONTROL as uint64_t != 0 {
                is_control = 1 as ::core::ffi::c_int;
            }
            already_attached = 0 as ::core::ffi::c_int;
            if !c.is_null() && !(*c).session.is_null() {
                already_attached = 1 as ::core::ffi::c_int;
            }
            tmp = args_get(args, 'c' as u_char);
            if !tmp.is_null() {
                cwd = format_single(
                    item,
                    tmp,
                    c,
                    ::core::ptr::null_mut::<session>(),
                    ::core::ptr::null_mut::<winlink>(),
                    ::core::ptr::null_mut::<window_pane>(),
                );
            } else {
                cwd = xstrdup(
                    server_client_get_cwd(c, ::core::ptr::null_mut::<session>()),
                );
            }
            if detached == 0 && already_attached == 0
                && (*c).fd != -1 as ::core::ffi::c_int
                && !(*c).flags & CLIENT_CONTROL as uint64_t != 0
            {
                if server_client_check_nested(cmdq_get_client(item)) != 0 {
                    cmdq_error(
                        item,
                        b"sessions should be nested with care, unset $TMUX to force\0"
                            .as_ptr() as *const ::core::ffi::c_char,
                    );
                    break '_fail;
                } else {
                    if tcgetattr((*c).fd, &raw mut tio) != 0 as ::core::ffi::c_int {
                        fatal(
                            b"tcgetattr failed\0".as_ptr() as *const ::core::ffi::c_char,
                        );
                    }
                    tiop = &raw mut tio;
                }
            } else {
                tiop = ::core::ptr::null_mut::<termios>();
            }
            if detached == 0 && already_attached == 0 {
                if server_client_open(c, &raw mut cause) != 0 as ::core::ffi::c_int {
                    cmdq_error(
                        item,
                        b"open terminal failed: %s\0".as_ptr()
                            as *const ::core::ffi::c_char,
                        cause,
                    );
                    free(cause as *mut ::core::ffi::c_void);
                    break '_fail;
                }
            }
            if args_has(args, 'x' as u_char) != 0 {
                tmp = args_get(args, 'x' as u_char);
                if strcmp(tmp, b"-\0".as_ptr() as *const ::core::ffi::c_char)
                    == 0 as ::core::ffi::c_int
                {
                    if !c.is_null() {
                        dsx = (*c).tty.sx;
                    } else {
                        dsx = 80 as u_int;
                    }
                } else {
                    dsx = strtonum(
                        tmp,
                        1 as ::core::ffi::c_longlong,
                        USHRT_MAX as ::core::ffi::c_longlong,
                        &raw mut errstr,
                    ) as u_int;
                    if !errstr.is_null() {
                        cmdq_error(
                            item,
                            b"width %s\0".as_ptr() as *const ::core::ffi::c_char,
                            errstr,
                        );
                        break '_fail;
                    }
                }
            } else {
                dsx = 80 as u_int;
            }
            if args_has(args, 'y' as u_char) != 0 {
                tmp = args_get(args, 'y' as u_char);
                if strcmp(tmp, b"-\0".as_ptr() as *const ::core::ffi::c_char)
                    == 0 as ::core::ffi::c_int
                {
                    if !c.is_null() {
                        dsy = (*c).tty.sy;
                    } else {
                        dsy = 24 as u_int;
                    }
                } else {
                    dsy = strtonum(
                        tmp,
                        1 as ::core::ffi::c_longlong,
                        USHRT_MAX as ::core::ffi::c_longlong,
                        &raw mut errstr,
                    ) as u_int;
                    if !errstr.is_null() {
                        cmdq_error(
                            item,
                            b"height %s\0".as_ptr() as *const ::core::ffi::c_char,
                            errstr,
                        );
                        break '_fail;
                    }
                }
            } else {
                dsy = 24 as u_int;
            }
            if detached == 0 && is_control == 0 {
                sx = (*c).tty.sx;
                sy = (*c).tty.sy;
                if sy > 0 as u_int
                    && options_get_number(
                        global_s_options,
                        b"status\0".as_ptr() as *const ::core::ffi::c_char,
                    ) != 0
                {
                    sy = sy.wrapping_sub(1);
                }
            } else {
                tmp = options_get_string(
                    global_s_options,
                    b"default-size\0".as_ptr() as *const ::core::ffi::c_char,
                );
                if sscanf(
                    tmp,
                    b"%ux%u\0".as_ptr() as *const ::core::ffi::c_char,
                    &raw mut sx,
                    &raw mut sy,
                ) != 2 as ::core::ffi::c_int
                {
                    sx = dsx;
                    sy = dsy;
                } else {
                    if args_has(args, 'x' as u_char) != 0 {
                        sx = dsx;
                    }
                    if args_has(args, 'y' as u_char) != 0 {
                        sy = dsy;
                    }
                }
            }
            if sx == 0 as u_int {
                sx = 1 as u_int;
            }
            if sy == 0 as u_int {
                sy = 1 as u_int;
            }
            oo = options_create(global_s_options);
            if args_has(args, 'x' as u_char) != 0 || args_has(args, 'y' as u_char) != 0 {
                if args_has(args, 'x' as u_char) == 0 {
                    dsx = sx;
                }
                if args_has(args, 'y' as u_char) == 0 {
                    dsy = sy;
                }
                options_set_string(
                    oo,
                    b"default-size\0".as_ptr() as *const ::core::ffi::c_char,
                    0 as ::core::ffi::c_int,
                    b"%ux%u\0".as_ptr() as *const ::core::ffi::c_char,
                    dsx,
                    dsy,
                );
            }
            env = environ_create();
            if !c.is_null() && args_has(args, 'E' as u_char) == 0 {
                environ_update(global_s_options, (*c).environ, env);
            }
            av = args_first_value(args, 'e' as u_char);
            while !av.is_null() {
                environ_put(env, (*av).c2rust_unnamed.string, 0 as ::core::ffi::c_int);
                av = args_next_value(av);
            }
            s = session_create(prefix, sname, cwd, env, oo, tiop);
            sc.item = item;
            sc.s = s;
            if detached == 0 {
                sc.tc = c;
            }
            sc.name = wname;
            args_to_vector(args, &raw mut sc.argc, &raw mut sc.argv);
            sc.idx = -1 as ::core::ffi::c_int;
            sc.cwd = args_get(args, 'c' as u_char);
            sc.flags = 0 as ::core::ffi::c_int;
            if spawn_window(&raw mut sc, &raw mut cause).is_null() {
                session_destroy(
                    s,
                    0 as ::core::ffi::c_int,
                    b"cmd_new_session_exec\0".as_ptr() as *const ::core::ffi::c_char,
                );
                cmdq_error(
                    item,
                    b"create window failed: %s\0".as_ptr() as *const ::core::ffi::c_char,
                    cause,
                );
                free(cause as *mut ::core::ffi::c_void);
            } else {
                if !group.is_null() {
                    if sg.is_null() {
                        if !groupwith.is_null() {
                            sg = session_group_new((*groupwith).name);
                            session_group_add(sg, groupwith);
                        } else {
                            sg = session_group_new(group);
                        }
                    }
                    session_group_add(sg, s);
                    session_group_synchronize_to(s);
                    session_select(
                        s,
                        (*winlinks_RB_MINMAX(&raw mut (*s).windows, RB_NEGINF)).idx,
                    );
                }
                events_fire_session(
                    b"session-created\0".as_ptr() as *const ::core::ffi::c_char,
                    s,
                );
                if detached == 0 {
                    if args_has(args, 'f' as u_char) != 0 {
                        server_client_set_flags(c, args_get(args, 'f' as u_char));
                    }
                    if already_attached == 0 {
                        if !(*c).flags & CLIENT_CONTROL as uint64_t != 0 {
                            proc_send(
                                (*c).peer,
                                msgtype::MSG_READY,
                                -1 as ::core::ffi::c_int,
                                ::core::ptr::null::<::core::ffi::c_void>(),
                                0 as size_t,
                            );
                        }
                    } else if !(*c).session.is_null() {
                        (*c).last_session = (*c).session;
                    }
                    server_client_set_session(c, s);
                    if !cmdq_get_flags(item) & CMDQ_STATE_REPEAT != 0 {
                        server_client_set_key_table(
                            c,
                            ::core::ptr::null::<::core::ffi::c_char>(),
                        );
                    }
                }
                if args_has(args, 'P' as u_char) != 0 {
                    template = args_get(args, 'F' as u_char);
                    if template.is_null() {
                        template = NEW_SESSION_TEMPLATE.as_ptr();
                    }
                    cp = format_single(
                        item,
                        template,
                        c,
                        s,
                        (*s).curw,
                        ::core::ptr::null_mut::<window_pane>(),
                    );
                    cmdq_print(item, b"%s\0".as_ptr() as *const ::core::ffi::c_char, cp);
                    free(cp as *mut ::core::ffi::c_void);
                }
                if detached == 0 {
                    (*c).flags |= CLIENT_ATTACHED as uint64_t;
                }
                if args_has(args, 'd' as u_char) == 0 {
                    cmd_find_from_session(current, s, 0 as ::core::ffi::c_int);
                }
                cmd_find_from_session(&raw mut fs, s, 0 as ::core::ffi::c_int);
                cmdq_insert_hook(
                    s,
                    item,
                    &raw mut fs,
                    b"after-new-session\0".as_ptr() as *const ::core::ffi::c_char,
                );
                if cfg_finished != 0 {
                    cfg_show_causes(s);
                }
                if !sc.argv.is_null() {
                    cmd_free_argv(sc.argc, sc.argv);
                }
                free(cwd as *mut ::core::ffi::c_void);
                free(wname as *mut ::core::ffi::c_void);
                free(sname as *mut ::core::ffi::c_void);
                free(prefix as *mut ::core::ffi::c_void);
                return cmd_retval::CMD_RETURN_NORMAL;
            }
        }
    }
    if !sc.argv.is_null() {
        cmd_free_argv(sc.argc, sc.argv);
    }
    free(cwd as *mut ::core::ffi::c_void);
    free(wname as *mut ::core::ffi::c_void);
    free(sname as *mut ::core::ffi::c_void);
    free(prefix as *mut ::core::ffi::c_void);
    return cmd_retval::CMD_RETURN_ERROR;
}
