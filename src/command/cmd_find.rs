use crate::src::platform::libc_bindings::strtonum;
use crate::src::environment::{self as environment, environ, EnvironmentValue};
pub use crate::src::terminal::grid::{
    grid, grid_cell, grid_cell_entry, grid_extd_entry, grid_line, osc133_data, utf8_char,
    utf8_data,
};
pub use crate::src::terminal::screen::{
    hyperlinks, progress_bar, progress_bar_state, screen, screen_cursor_style, screen_sel,
    screen_titles, screen_write_cline,
};
pub use crate::src::app::server_client::{
    client, client_file, client_file_cb, client_files, client_theme, input_requests,
    key_event, mouse_event, overlay_check_cb, overlay_draw_cb, overlay_free_cb, overlay_key_cb,
    overlay_mode_cb, overlay_resize_cb, prompt,
};
use crate::src::app::server_client::clients as client_tree;
pub use crate::src::mux::session::{options, session};
use crate::src::mux::session::sessions as session_tree;
pub use crate::src::ui::status::status_line;
pub use crate::src::terminal::style::{
    format_tree, style, style_align, style_default_type, style_line_entry, style_list,
    style_range, style_range_type, style_ranges,
};
pub use crate::src::terminal::tty::{tty, tty_term};
pub use crate::src::mux::window::{
    colour_palette, layout_cell, layout_cells, layout_geometry, layout_type, visible_range,
    visible_ranges, winlink, winlink_stack, winlinks, window, window_mode, window_mode_entry,
    window_pane, window_pane_offset, window_pane_resize, window_pane_resizes, window_pane_tree,
    window_panes,
};

unsafe extern "C" {
    pub type args;
    pub type tmuxpeer;
    pub type menu_data;
    pub type window_pane_prompt;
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
    unsafe fn xreallocarray(
        _: *mut ::core::ffi::c_void,
        _: size_t,
        _: size_t,
    ) -> *mut ::core::ffi::c_void;
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn cmd_mouse_window(
        _: *mut mouse_event,
        _: *mut *mut session,
    ) -> *mut winlink;
    unsafe fn cmd_mouse_pane(
        _: *mut mouse_event,
        _: *mut *mut session,
        _: *mut *mut winlink,
    ) -> *mut window_pane;
    unsafe fn cmdq_get_client(_: *mut cmdq_item) -> *mut client;
    unsafe fn cmdq_get_event(_: *mut cmdq_item) -> *mut key_event;
    unsafe fn cmdq_get_current(_: *mut cmdq_item) -> *mut cmd_find_state;
    unsafe fn cmdq_error(_: *mut cmdq_item, _: *const ::core::ffi::c_char, ...);
    static mut clients: client_tree;
    static mut marked_pane: cmd_find_state;
    unsafe fn server_check_marked() -> ::core::ffi::c_int;
    static mut all_window_panes: window_pane_tree;
    unsafe fn winlinks_RB_NEXT(_: *mut winlink) -> *mut winlink;
    unsafe fn winlinks_RB_MINMAX(
        _: *mut winlinks,
        _: ::core::ffi::c_int,
    ) -> *mut winlink;
    unsafe fn window_pane_tree_RB_NEXT(_: *mut window_pane) -> *mut window_pane;
    unsafe fn window_pane_tree_RB_MINMAX(
        _: *mut window_pane_tree,
        _: ::core::ffi::c_int,
    ) -> *mut window_pane;
    unsafe fn winlink_find_by_index(
        _: *mut winlinks,
        _: ::core::ffi::c_int,
    ) -> *mut winlink;
    unsafe fn winlink_next_by_number(
        _: *mut winlink,
        _: *mut session,
        _: ::core::ffi::c_int,
    ) -> *mut winlink;
    unsafe fn winlink_previous_by_number(
        _: *mut winlink,
        _: *mut session,
        _: ::core::ffi::c_int,
    ) -> *mut winlink;
    unsafe fn window_find_by_id_str(_: *const ::core::ffi::c_char) -> *mut window;
    unsafe fn window_find_string(
        _: *mut window,
        _: *const ::core::ffi::c_char,
    ) -> *mut window_pane;
    unsafe fn window_has_pane(_: *mut window, _: *mut window_pane) -> ::core::ffi::c_int;
    unsafe fn window_pane_at_index(_: *mut window, _: u_int) -> *mut window_pane;
    unsafe fn window_pane_next_by_number(
        _: *mut window,
        _: *mut window_pane,
        _: u_int,
    ) -> *mut window_pane;
    unsafe fn window_pane_previous_by_number(
        _: *mut window,
        _: *mut window_pane,
        _: u_int,
    ) -> *mut window_pane;
    unsafe fn window_pane_find_by_id_str(
        _: *const ::core::ffi::c_char,
    ) -> *mut window_pane;
    unsafe fn window_pane_find_up(_: *mut window_pane) -> *mut window_pane;
    unsafe fn window_pane_find_down(_: *mut window_pane) -> *mut window_pane;
    unsafe fn window_pane_find_left(_: *mut window_pane) -> *mut window_pane;
    unsafe fn window_pane_find_right(_: *mut window_pane) -> *mut window_pane;
    static mut sessions: session_tree;
    unsafe fn sessions_RB_NEXT(_: *mut session) -> *mut session;
    unsafe fn sessions_RB_MINMAX(
        _: *mut session_tree,
        _: ::core::ffi::c_int,
    ) -> *mut session;
    unsafe fn session_alive(_: *mut session) -> ::core::ffi::c_int;
    unsafe fn session_find(_: *const ::core::ffi::c_char) -> *mut session;
    unsafe fn session_find_by_id_str(_: *const ::core::ffi::c_char) -> *mut session;
    unsafe fn session_has(_: *mut session, _: *mut window) -> ::core::ffi::c_int;
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
    unsafe fn fatalx(_: *const ::core::ffi::c_char, ...) -> !;
}
use crate::src::platform::libc_bindings::{free, fnmatch, memset, strchr, strcmp, strlcat, strlen, strncmp};
pub use crate::src::platform::libc_bindings::{
    __INT_MAX__, __pid_t, __suseconds_t, __time_t, __u_char, __u_int, __u_short, cc_t, pid_t,
    size_t, speed_t, tcflag_t, termios, termios_input_speed as C2Rust_Unnamed_0,
    termios_output_speed as C2Rust_Unnamed, time_t, timeval, u_char, u_int, u_short, uint8_t,
    uint64_t, INT_MAX, _PATH_DEV,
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
pub type key_code = ::core::ffi::c_ulonglong;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd_find_state {
    pub flags: ::core::ffi::c_int,
    pub current: *mut cmd_find_state,
    pub s: *mut session,
    pub wl: *mut winlink,
    pub w: *mut window,
    pub wp: *mut window_pane,
    pub idx: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct key_table {
    pub name: *const ::core::ffi::c_char,
    pub activity_time: timeval,
    pub key_bindings: key_bindings,
    pub default_key_bindings: key_bindings,
    pub references: u_int,
    pub entry: C2Rust_Unnamed_31,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_31 {
    pub rbe_left: *mut key_table,
    pub rbe_right: *mut key_table,
    pub rbe_parent: *mut key_table,
    pub rbe_color: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct key_bindings {
    pub rbh_root: *mut key_binding,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct key_binding {
    pub key: key_code,
    pub cmdlist: *mut cmd_list,
    pub note: *const ::core::ffi::c_char,
    pub tablename: *const ::core::ffi::c_char,
    pub flags: ::core::ffi::c_int,
    pub entry: C2Rust_Unnamed_32,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_32 {
    pub rbe_left: *mut key_binding,
    pub rbe_right: *mut key_binding,
    pub rbe_parent: *mut key_binding,
    pub rbe_color: ::core::ffi::c_int,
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
pub struct cmd_find_type(pub ::core::ffi::c_uint);
impl cmd_find_type {
    pub const CMD_FIND_PANE: Self = Self(0);
    pub const CMD_FIND_WINDOW: Self = Self(1);
    pub const CMD_FIND_SESSION: Self = Self(2);
}
pub use crate::src::platform::libc_bindings::NULL;
pub const RB_NEGINF: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
pub const RB_INF: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const CMD_FIND_PREFER_UNATTACHED: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const CMD_FIND_QUIET: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const CMD_FIND_WINDOW_INDEX: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const CMD_FIND_DEFAULT_MARKED: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const CMD_FIND_EXACT_SESSION: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const CMD_FIND_EXACT_WINDOW: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const CMD_FIND_CANFAIL: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
static mut cmd_find_session_table: [[*const ::core::ffi::c_char; 2]; 1] = [
    [
        ::core::ptr::null::<::core::ffi::c_char>(),
        ::core::ptr::null::<::core::ffi::c_char>(),
    ],
];
static mut cmd_find_window_table: [[*const ::core::ffi::c_char; 2]; 6] = [
    [
        b"{start}\0".as_ptr() as *const ::core::ffi::c_char,
        b"^\0".as_ptr() as *const ::core::ffi::c_char,
    ],
    [
        b"{last}\0".as_ptr() as *const ::core::ffi::c_char,
        b"!\0".as_ptr() as *const ::core::ffi::c_char,
    ],
    [
        b"{end}\0".as_ptr() as *const ::core::ffi::c_char,
        b"$\0".as_ptr() as *const ::core::ffi::c_char,
    ],
    [
        b"{next}\0".as_ptr() as *const ::core::ffi::c_char,
        b"+\0".as_ptr() as *const ::core::ffi::c_char,
    ],
    [
        b"{previous}\0".as_ptr() as *const ::core::ffi::c_char,
        b"-\0".as_ptr() as *const ::core::ffi::c_char,
    ],
    [
        ::core::ptr::null::<::core::ffi::c_char>(),
        ::core::ptr::null::<::core::ffi::c_char>(),
    ],
];
static mut cmd_find_pane_table: [[*const ::core::ffi::c_char; 2]; 16] = [
    [
        b"{last}\0".as_ptr() as *const ::core::ffi::c_char,
        b"!\0".as_ptr() as *const ::core::ffi::c_char,
    ],
    [
        b"{next}\0".as_ptr() as *const ::core::ffi::c_char,
        b"+\0".as_ptr() as *const ::core::ffi::c_char,
    ],
    [
        b"{previous}\0".as_ptr() as *const ::core::ffi::c_char,
        b"-\0".as_ptr() as *const ::core::ffi::c_char,
    ],
    [
        b"{top}\0".as_ptr() as *const ::core::ffi::c_char,
        b"top\0".as_ptr() as *const ::core::ffi::c_char,
    ],
    [
        b"{bottom}\0".as_ptr() as *const ::core::ffi::c_char,
        b"bottom\0".as_ptr() as *const ::core::ffi::c_char,
    ],
    [
        b"{left}\0".as_ptr() as *const ::core::ffi::c_char,
        b"left\0".as_ptr() as *const ::core::ffi::c_char,
    ],
    [
        b"{right}\0".as_ptr() as *const ::core::ffi::c_char,
        b"right\0".as_ptr() as *const ::core::ffi::c_char,
    ],
    [
        b"{top-left}\0".as_ptr() as *const ::core::ffi::c_char,
        b"top-left\0".as_ptr() as *const ::core::ffi::c_char,
    ],
    [
        b"{top-right}\0".as_ptr() as *const ::core::ffi::c_char,
        b"top-right\0".as_ptr() as *const ::core::ffi::c_char,
    ],
    [
        b"{bottom-left}\0".as_ptr() as *const ::core::ffi::c_char,
        b"bottom-left\0".as_ptr() as *const ::core::ffi::c_char,
    ],
    [
        b"{bottom-right}\0".as_ptr() as *const ::core::ffi::c_char,
        b"bottom-right\0".as_ptr() as *const ::core::ffi::c_char,
    ],
    [
        b"{up-of}\0".as_ptr() as *const ::core::ffi::c_char,
        b"{up-of}\0".as_ptr() as *const ::core::ffi::c_char,
    ],
    [
        b"{down-of}\0".as_ptr() as *const ::core::ffi::c_char,
        b"{down-of}\0".as_ptr() as *const ::core::ffi::c_char,
    ],
    [
        b"{left-of}\0".as_ptr() as *const ::core::ffi::c_char,
        b"{left-of}\0".as_ptr() as *const ::core::ffi::c_char,
    ],
    [
        b"{right-of}\0".as_ptr() as *const ::core::ffi::c_char,
        b"{right-of}\0".as_ptr() as *const ::core::ffi::c_char,
    ],
    [
        ::core::ptr::null::<::core::ffi::c_char>(),
        ::core::ptr::null::<::core::ffi::c_char>(),
    ],
];
unsafe extern "C" fn cmd_find_inside_pane(mut c: *mut client) -> *mut window_pane {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    if c.is_null() {
        return ::core::ptr::null_mut::<window_pane>();
    }
    wp = window_pane_tree_RB_MINMAX(&raw mut all_window_panes, RB_NEGINF);
    while !wp.is_null() {
        if (*wp).fd != -1 as ::core::ffi::c_int
            && strcmp(&raw mut (*wp).tty as *mut ::core::ffi::c_char, (*c).ttyname)
                == 0 as ::core::ffi::c_int
        {
            break;
        }
        wp = window_pane_tree_RB_NEXT(wp);
    }
    if wp.is_null() {
        if let Some(envent) = environment::find_entry(
            (*c).environ,
            b"TMUX_PANE\0".as_ptr() as *const ::core::ffi::c_char,
        ) {
            let value = match envent.value() {
                EnvironmentValue::Cleared => ::core::ptr::null(),
                EnvironmentValue::Value(value) => value,
            };
            wp = window_pane_find_by_id_str(value);
        }
    }
    if !wp.is_null() {
        log_debug(
            b"%s: got pane %%%u (%s)\0".as_ptr() as *const ::core::ffi::c_char,
            b"cmd_find_inside_pane\0".as_ptr() as *const ::core::ffi::c_char,
            (*wp).id,
            &raw mut (*wp).tty as *mut ::core::ffi::c_char,
        );
    }
    return wp;
}
unsafe extern "C" fn cmd_find_client_better(
    mut c: *mut client,
    mut than: *mut client,
) -> ::core::ffi::c_int {
    if than.is_null() {
        return 1 as ::core::ffi::c_int;
    }
    return if (*c).activity_time.tv_sec == (*than).activity_time.tv_sec {
        ((*c).activity_time.tv_usec > (*than).activity_time.tv_usec)
            as ::core::ffi::c_int
    } else {
        ((*c).activity_time.tv_sec > (*than).activity_time.tv_sec) as ::core::ffi::c_int
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_find_best_client(mut s: *mut session) -> *mut client {
    let mut c_loop: *mut client = ::core::ptr::null_mut::<client>();
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    if (*s).attached == 0 as u_int {
        s = ::core::ptr::null_mut::<session>();
    }
    c = ::core::ptr::null_mut::<client>();
    c_loop = clients.tqh_first;
    while !c_loop.is_null() {
        if !(*c_loop).session.is_null() {
            if !(!s.is_null() && (*c_loop).session != s) {
                if cmd_find_client_better(c_loop, c) != 0 {
                    c = c_loop;
                }
            }
        }
        c_loop = (*c_loop).entry.tqe_next;
    }
    return c;
}
unsafe extern "C" fn cmd_find_session_better(
    mut s: *mut session,
    mut than: *mut session,
    mut flags: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut attached: ::core::ffi::c_int = 0;
    if than.is_null() {
        return 1 as ::core::ffi::c_int;
    }
    if flags & CMD_FIND_PREFER_UNATTACHED != 0 {
        attached = ((*than).attached != 0 as u_int) as ::core::ffi::c_int;
        if attached != 0 && (*s).attached == 0 as u_int {
            return 1 as ::core::ffi::c_int
        } else if attached == 0 && (*s).attached != 0 as u_int {
            return 0 as ::core::ffi::c_int
        }
    }
    return if (*s).activity_time.tv_sec == (*than).activity_time.tv_sec {
        ((*s).activity_time.tv_usec > (*than).activity_time.tv_usec)
            as ::core::ffi::c_int
    } else {
        ((*s).activity_time.tv_sec > (*than).activity_time.tv_sec) as ::core::ffi::c_int
    };
}
unsafe extern "C" fn cmd_find_session_valid(mut s: *mut session) -> ::core::ffi::c_int {
    if session_alive(s) == 0 || (*s).curw.is_null() || (*(*s).curw).window.is_null()
        || (*(*(*s).curw).window).active.is_null()
    {
        return 0 as ::core::ffi::c_int;
    }
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn cmd_find_best_session(
    mut slist: *mut *mut session,
    mut ssize: u_int,
    mut flags: ::core::ffi::c_int,
) -> *mut session {
    let mut s_loop: *mut session = ::core::ptr::null_mut::<session>();
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut i: u_int = 0;
    log_debug(
        b"%s: %u sessions to try\0".as_ptr() as *const ::core::ffi::c_char,
        b"cmd_find_best_session\0".as_ptr() as *const ::core::ffi::c_char,
        ssize,
    );
    s = ::core::ptr::null_mut::<session>();
    if !slist.is_null() {
        i = 0 as u_int;
        while i < ssize {
            if cmd_find_session_valid(*slist.offset(i as isize)) != 0 {
                if cmd_find_session_better(*slist.offset(i as isize), s, flags) != 0 {
                    s = *slist.offset(i as isize);
                }
            }
            i = i.wrapping_add(1);
        }
    } else {
        s_loop = sessions_RB_MINMAX(&raw mut sessions, RB_NEGINF);
        while !s_loop.is_null() {
            if cmd_find_session_valid(s_loop) != 0 {
                if cmd_find_session_better(s_loop, s, flags) != 0 {
                    s = s_loop;
                }
            }
            s_loop = sessions_RB_NEXT(s_loop);
        }
    }
    return s;
}
unsafe extern "C" fn cmd_find_best_session_with_window(
    mut fs: *mut cmd_find_state,
) -> ::core::ffi::c_int {
    let mut slist: *mut *mut session = ::core::ptr::null_mut::<*mut session>();
    let mut ssize: u_int = 0;
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    log_debug(
        b"%s: window is @%u\0".as_ptr() as *const ::core::ffi::c_char,
        b"cmd_find_best_session_with_window\0".as_ptr() as *const ::core::ffi::c_char,
        (*(*fs).w).id,
    );
    ssize = 0 as u_int;
    s = sessions_RB_MINMAX(&raw mut sessions, RB_NEGINF);
    while !s.is_null() {
        if session_has(s, (*fs).w) != 0 {
            slist = xreallocarray(
                slist as *mut ::core::ffi::c_void,
                ssize.wrapping_add(1 as u_int) as size_t,
                ::core::mem::size_of::<*mut session>(),
            ) as *mut *mut session;
            let c2rust_fresh2 = ssize;
            ssize = ssize.wrapping_add(1);
            *slist.offset(c2rust_fresh2 as isize) = s;
        }
        s = sessions_RB_NEXT(s);
    }
    if ssize != 0 as u_int {
        (*fs).s = cmd_find_best_session(slist, ssize, (*fs).flags);
        if !(*fs).s.is_null() {
            free(slist as *mut ::core::ffi::c_void);
            return cmd_find_best_winlink_with_window(fs);
        }
    }
    free(slist as *mut ::core::ffi::c_void);
    return -1 as ::core::ffi::c_int;
}
unsafe extern "C" fn cmd_find_best_winlink_with_window(
    mut fs: *mut cmd_find_state,
) -> ::core::ffi::c_int {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut wl_loop: *mut winlink = ::core::ptr::null_mut::<winlink>();
    log_debug(
        b"%s: window is @%u\0".as_ptr() as *const ::core::ffi::c_char,
        b"cmd_find_best_winlink_with_window\0".as_ptr() as *const ::core::ffi::c_char,
        (*(*fs).w).id,
    );
    wl = ::core::ptr::null_mut::<winlink>();
    if !(*(*fs).s).curw.is_null() && (*(*(*fs).s).curw).window == (*fs).w {
        wl = (*(*fs).s).curw;
    } else {
        wl_loop = winlinks_RB_MINMAX(&raw mut (*(*fs).s).windows, RB_NEGINF);
        while !wl_loop.is_null() {
            if (*wl_loop).window == (*fs).w {
                wl = wl_loop;
                break;
            } else {
                wl_loop = winlinks_RB_NEXT(wl_loop);
            }
        }
    }
    if wl.is_null() {
        return -1 as ::core::ffi::c_int;
    }
    (*fs).wl = wl;
    (*fs).idx = (*(*fs).wl).idx;
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn cmd_find_map_table(
    mut table: *mut [*const ::core::ffi::c_char; 2],
    mut s: *const ::core::ffi::c_char,
) -> *const ::core::ffi::c_char {
    let mut i: u_int = 0;
    i = 0 as u_int;
    while !(*table.offset(i as isize))[0usize].is_null() {
        if strcmp(s, (*table.offset(i as isize))[0usize]) == 0 as ::core::ffi::c_int {
            return (*table.offset(i as isize))[1usize];
        }
        i = i.wrapping_add(1);
    }
    return s;
}
unsafe extern "C" fn cmd_find_get_session(
    mut fs: *mut cmd_find_state,
    mut session: *const ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut s_loop: *mut session = ::core::ptr::null_mut::<session>();
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    log_debug(
        b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"cmd_find_get_session\0".as_ptr() as *const ::core::ffi::c_char,
        session,
    );
    if *session as ::core::ffi::c_int == '$' as ::core::ffi::c_int {
        (*fs).s = session_find_by_id_str(session);
        if (*fs).s.is_null() {
            return -1 as ::core::ffi::c_int;
        }
        return 0 as ::core::ffi::c_int;
    }
    (*fs).s = session_find(session);
    if !(*fs).s.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    c = cmd_find_client(
        ::core::ptr::null_mut::<cmdq_item>(),
        session,
        1 as ::core::ffi::c_int,
    );
    if !c.is_null() && !(*c).session.is_null() {
        (*fs).s = (*c).session;
        return 0 as ::core::ffi::c_int;
    }
    if (*fs).flags & CMD_FIND_EXACT_SESSION != 0 {
        return -1 as ::core::ffi::c_int;
    }
    s = ::core::ptr::null_mut::<session>();
    s_loop = sessions_RB_MINMAX(&raw mut sessions, RB_NEGINF);
    while !s_loop.is_null() {
        if strncmp(session, (*s_loop).name, strlen(session)) == 0 as ::core::ffi::c_int {
            if !s.is_null() {
                return -1 as ::core::ffi::c_int;
            }
            s = s_loop;
        }
        s_loop = sessions_RB_NEXT(s_loop);
    }
    if !s.is_null() {
        (*fs).s = s;
        return 0 as ::core::ffi::c_int;
    }
    s = ::core::ptr::null_mut::<session>();
    s_loop = sessions_RB_MINMAX(&raw mut sessions, RB_NEGINF);
    while !s_loop.is_null() {
        if fnmatch(session, (*s_loop).name, 0 as ::core::ffi::c_int)
            == 0 as ::core::ffi::c_int
        {
            if !s.is_null() {
                return -1 as ::core::ffi::c_int;
            }
            s = s_loop;
        }
        s_loop = sessions_RB_NEXT(s_loop);
    }
    if !s.is_null() {
        (*fs).s = s;
        return 0 as ::core::ffi::c_int;
    }
    return -1 as ::core::ffi::c_int;
}
unsafe extern "C" fn cmd_find_get_window(
    mut fs: *mut cmd_find_state,
    mut window: *const ::core::ffi::c_char,
    mut only: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    log_debug(
        b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"cmd_find_get_window\0".as_ptr() as *const ::core::ffi::c_char,
        window,
    );
    if *window as ::core::ffi::c_int == '@' as ::core::ffi::c_int {
        (*fs).w = window_find_by_id_str(window);
        if (*fs).w.is_null() {
            return -1 as ::core::ffi::c_int;
        }
        return cmd_find_best_session_with_window(fs);
    }
    (*fs).s = (*(*fs).current).s;
    if cmd_find_get_window_with_session(fs, window) == 0 as ::core::ffi::c_int {
        return 0 as ::core::ffi::c_int;
    }
    if only == 0 && cmd_find_get_session(fs, window) == 0 as ::core::ffi::c_int {
        (*fs).wl = (*(*fs).s).curw;
        (*fs).w = (*(*fs).wl).window;
        if !(*fs).flags & CMD_FIND_WINDOW_INDEX != 0 {
            (*fs).idx = (*(*fs).wl).idx;
        }
        return 0 as ::core::ffi::c_int;
    }
    return -1 as ::core::ffi::c_int;
}
unsafe extern "C" fn cmd_find_get_window_with_session(
    mut fs: *mut cmd_find_state,
    mut window: *const ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut errstr: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut idx: ::core::ffi::c_int = 0;
    let mut n: ::core::ffi::c_int = 0;
    let mut exact: ::core::ffi::c_int = 0;
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    log_debug(
        b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"cmd_find_get_window_with_session\0".as_ptr() as *const ::core::ffi::c_char,
        window,
    );
    exact = (*fs).flags & CMD_FIND_EXACT_WINDOW;
    (*fs).wl = (*(*fs).s).curw;
    (*fs).w = (*(*fs).wl).window;
    if *window as ::core::ffi::c_int == '@' as ::core::ffi::c_int {
        (*fs).w = window_find_by_id_str(window);
        if (*fs).w.is_null() || session_has((*fs).s, (*fs).w) == 0 {
            return -1 as ::core::ffi::c_int;
        }
        return cmd_find_best_winlink_with_window(fs);
    }
    if exact == 0
        && (*window.offset(0isize) as ::core::ffi::c_int == '+' as ::core::ffi::c_int
            || *window.offset(0isize) as ::core::ffi::c_int == '-' as ::core::ffi::c_int)
    {
        if *window.offset(1isize) as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
            n = strtonum(
                window.offset(1 as ::core::ffi::c_int as isize),
                1 as ::core::ffi::c_longlong,
                INT_MAX as ::core::ffi::c_longlong,
                &raw mut errstr,
            ) as ::core::ffi::c_int;
            if !errstr.is_null() {
                return -1 as ::core::ffi::c_int;
            }
        } else {
            n = 1 as ::core::ffi::c_int;
        }
        s = (*fs).s;
        if (*fs).flags & CMD_FIND_WINDOW_INDEX != 0 {
            if *window.offset(0isize) as ::core::ffi::c_int == '+' as ::core::ffi::c_int
            {
                if INT_MAX - (*(*s).curw).idx < n {
                    return -1 as ::core::ffi::c_int;
                }
                (*fs).idx = (*(*s).curw).idx + n;
            } else {
                if n > (*(*s).curw).idx {
                    return -1 as ::core::ffi::c_int;
                }
                (*fs).idx = (*(*s).curw).idx - n;
            }
            return 0 as ::core::ffi::c_int;
        }
        if *window.offset(0isize) as ::core::ffi::c_int == '+' as ::core::ffi::c_int {
            (*fs).wl = winlink_next_by_number((*s).curw, s, n);
        } else {
            (*fs).wl = winlink_previous_by_number((*s).curw, s, n);
        }
        if !(*fs).wl.is_null() {
            (*fs).idx = (*(*fs).wl).idx;
            (*fs).w = (*(*fs).wl).window;
            return 0 as ::core::ffi::c_int;
        }
    }
    if exact == 0 {
        if strcmp(window, b"!\0".as_ptr() as *const ::core::ffi::c_char)
            == 0 as ::core::ffi::c_int
        {
            (*fs).wl = (*(*fs).s).lastw.tqh_first;
            if (*fs).wl.is_null() {
                return -1 as ::core::ffi::c_int;
            }
            (*fs).idx = (*(*fs).wl).idx;
            (*fs).w = (*(*fs).wl).window;
            return 0 as ::core::ffi::c_int;
        } else if strcmp(window, b"^\0".as_ptr() as *const ::core::ffi::c_char)
            == 0 as ::core::ffi::c_int
        {
            (*fs).wl = winlinks_RB_MINMAX(&raw mut (*(*fs).s).windows, RB_NEGINF);
            if (*fs).wl.is_null() {
                return -1 as ::core::ffi::c_int;
            }
            (*fs).idx = (*(*fs).wl).idx;
            (*fs).w = (*(*fs).wl).window;
            return 0 as ::core::ffi::c_int;
        } else if strcmp(window, b"$\0".as_ptr() as *const ::core::ffi::c_char)
            == 0 as ::core::ffi::c_int
        {
            (*fs).wl = winlinks_RB_MINMAX(&raw mut (*(*fs).s).windows, RB_INF);
            if (*fs).wl.is_null() {
                return -1 as ::core::ffi::c_int;
            }
            (*fs).idx = (*(*fs).wl).idx;
            (*fs).w = (*(*fs).wl).window;
            return 0 as ::core::ffi::c_int;
        }
    }
    if *window.offset(0isize) as ::core::ffi::c_int != '+' as ::core::ffi::c_int
        && *window.offset(0isize) as ::core::ffi::c_int != '-' as ::core::ffi::c_int
    {
        idx = strtonum(
            window,
            0 as ::core::ffi::c_longlong,
            INT_MAX as ::core::ffi::c_longlong,
            &raw mut errstr,
        ) as ::core::ffi::c_int;
        if errstr.is_null() {
            (*fs).wl = winlink_find_by_index(&raw mut (*(*fs).s).windows, idx);
            if !(*fs).wl.is_null() {
                (*fs).idx = (*(*fs).wl).idx;
                (*fs).w = (*(*fs).wl).window;
                return 0 as ::core::ffi::c_int;
            }
            if (*fs).flags & CMD_FIND_WINDOW_INDEX != 0 {
                (*fs).idx = idx;
                return 0 as ::core::ffi::c_int;
            }
        }
    }
    (*fs).wl = ::core::ptr::null_mut::<winlink>();
    wl = winlinks_RB_MINMAX(&raw mut (*(*fs).s).windows, RB_NEGINF);
    while !wl.is_null() {
        if strcmp(window, (*(*wl).window).name) == 0 as ::core::ffi::c_int {
            if !(*fs).wl.is_null() {
                return -1 as ::core::ffi::c_int;
            }
            (*fs).wl = wl;
        }
        wl = winlinks_RB_NEXT(wl);
    }
    if !(*fs).wl.is_null() {
        (*fs).idx = (*(*fs).wl).idx;
        (*fs).w = (*(*fs).wl).window;
        return 0 as ::core::ffi::c_int;
    }
    if exact != 0 {
        return -1 as ::core::ffi::c_int;
    }
    (*fs).wl = ::core::ptr::null_mut::<winlink>();
    wl = winlinks_RB_MINMAX(&raw mut (*(*fs).s).windows, RB_NEGINF);
    while !wl.is_null() {
        if strncmp(window, (*(*wl).window).name, strlen(window))
            == 0 as ::core::ffi::c_int
        {
            if !(*fs).wl.is_null() {
                return -1 as ::core::ffi::c_int;
            }
            (*fs).wl = wl;
        }
        wl = winlinks_RB_NEXT(wl);
    }
    if !(*fs).wl.is_null() {
        (*fs).idx = (*(*fs).wl).idx;
        (*fs).w = (*(*fs).wl).window;
        return 0 as ::core::ffi::c_int;
    }
    (*fs).wl = ::core::ptr::null_mut::<winlink>();
    wl = winlinks_RB_MINMAX(&raw mut (*(*fs).s).windows, RB_NEGINF);
    while !wl.is_null() {
        if fnmatch(window, (*(*wl).window).name, 0 as ::core::ffi::c_int)
            == 0 as ::core::ffi::c_int
        {
            if !(*fs).wl.is_null() {
                return -1 as ::core::ffi::c_int;
            }
            (*fs).wl = wl;
        }
        wl = winlinks_RB_NEXT(wl);
    }
    if !(*fs).wl.is_null() {
        (*fs).idx = (*(*fs).wl).idx;
        (*fs).w = (*(*fs).wl).window;
        return 0 as ::core::ffi::c_int;
    }
    return -1 as ::core::ffi::c_int;
}
unsafe extern "C" fn cmd_find_get_pane(
    mut fs: *mut cmd_find_state,
    mut pane: *const ::core::ffi::c_char,
    mut only: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    log_debug(
        b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"cmd_find_get_pane\0".as_ptr() as *const ::core::ffi::c_char,
        pane,
    );
    if *pane as ::core::ffi::c_int == '%' as ::core::ffi::c_int {
        (*fs).wp = window_pane_find_by_id_str(pane);
        if (*fs).wp.is_null() {
            return -1 as ::core::ffi::c_int;
        }
        (*fs).w = (*(*fs).wp).window as *mut window;
        return cmd_find_best_session_with_window(fs);
    }
    (*fs).s = (*(*fs).current).s;
    (*fs).wl = (*(*fs).current).wl;
    (*fs).idx = (*(*fs).current).idx;
    (*fs).w = (*(*fs).current).w;
    if cmd_find_get_pane_with_window(fs, pane) == 0 as ::core::ffi::c_int {
        return 0 as ::core::ffi::c_int;
    }
    if only == 0
        && cmd_find_get_window(fs, pane, 0 as ::core::ffi::c_int)
            == 0 as ::core::ffi::c_int
    {
        (*fs).wp = (*(*fs).w).active;
        return 0 as ::core::ffi::c_int;
    }
    return -1 as ::core::ffi::c_int;
}
unsafe extern "C" fn cmd_find_get_pane_with_session(
    mut fs: *mut cmd_find_state,
    mut pane: *const ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    log_debug(
        b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"cmd_find_get_pane_with_session\0".as_ptr() as *const ::core::ffi::c_char,
        pane,
    );
    if *pane as ::core::ffi::c_int == '%' as ::core::ffi::c_int {
        (*fs).wp = window_pane_find_by_id_str(pane);
        if (*fs).wp.is_null() {
            return -1 as ::core::ffi::c_int;
        }
        (*fs).w = (*(*fs).wp).window as *mut window;
        return cmd_find_best_winlink_with_window(fs);
    }
    (*fs).wl = (*(*fs).s).curw;
    (*fs).idx = (*(*fs).wl).idx;
    (*fs).w = (*(*fs).wl).window;
    return cmd_find_get_pane_with_window(fs, pane);
}
unsafe extern "C" fn cmd_find_get_pane_with_window(
    mut fs: *mut cmd_find_state,
    mut pane: *const ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut errstr: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut idx: ::core::ffi::c_int = 0;
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut n: u_int = 0;
    log_debug(
        b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"cmd_find_get_pane_with_window\0".as_ptr() as *const ::core::ffi::c_char,
        pane,
    );
    if *pane as ::core::ffi::c_int == '%' as ::core::ffi::c_int {
        (*fs).wp = window_pane_find_by_id_str(pane);
        if (*fs).wp.is_null() {
            return -1 as ::core::ffi::c_int;
        }
        if (*(*fs).wp).window != (*fs).w {
            return -1 as ::core::ffi::c_int;
        }
        return 0 as ::core::ffi::c_int;
    }
    if strcmp(pane, b"!\0".as_ptr() as *const ::core::ffi::c_char)
        == 0 as ::core::ffi::c_int
    {
        (*fs).wp = (*(*fs).w).last_panes.tqh_first;
        if (*fs).wp.is_null() {
            return -1 as ::core::ffi::c_int;
        }
        return 0 as ::core::ffi::c_int;
    } else if strcmp(pane, b"{up-of}\0".as_ptr() as *const ::core::ffi::c_char)
        == 0 as ::core::ffi::c_int
    {
        (*fs).wp = window_pane_find_up((*(*fs).w).active);
        if (*fs).wp.is_null() {
            return -1 as ::core::ffi::c_int;
        }
        return 0 as ::core::ffi::c_int;
    } else if strcmp(pane, b"{down-of}\0".as_ptr() as *const ::core::ffi::c_char)
        == 0 as ::core::ffi::c_int
    {
        (*fs).wp = window_pane_find_down((*(*fs).w).active);
        if (*fs).wp.is_null() {
            return -1 as ::core::ffi::c_int;
        }
        return 0 as ::core::ffi::c_int;
    } else if strcmp(pane, b"{left-of}\0".as_ptr() as *const ::core::ffi::c_char)
        == 0 as ::core::ffi::c_int
    {
        (*fs).wp = window_pane_find_left((*(*fs).w).active);
        if (*fs).wp.is_null() {
            return -1 as ::core::ffi::c_int;
        }
        return 0 as ::core::ffi::c_int;
    } else if strcmp(pane, b"{right-of}\0".as_ptr() as *const ::core::ffi::c_char)
        == 0 as ::core::ffi::c_int
    {
        (*fs).wp = window_pane_find_right((*(*fs).w).active);
        if (*fs).wp.is_null() {
            return -1 as ::core::ffi::c_int;
        }
        return 0 as ::core::ffi::c_int;
    }
    if *pane.offset(0isize) as ::core::ffi::c_int == '+' as ::core::ffi::c_int
        || *pane.offset(0isize) as ::core::ffi::c_int == '-' as ::core::ffi::c_int
    {
        if *pane.offset(1isize) as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
            n = strtonum(
                pane.offset(1 as ::core::ffi::c_int as isize),
                1 as ::core::ffi::c_longlong,
                INT_MAX as ::core::ffi::c_longlong,
                &raw mut errstr,
            ) as u_int;
            if !errstr.is_null() {
                return -1 as ::core::ffi::c_int;
            }
        } else {
            n = 1 as u_int;
        }
        wp = (*(*fs).w).active;
        if *pane.offset(0isize) as ::core::ffi::c_int == '+' as ::core::ffi::c_int {
            (*fs).wp = window_pane_next_by_number((*fs).w, wp, n);
        } else {
            (*fs).wp = window_pane_previous_by_number((*fs).w, wp, n);
        }
        if !(*fs).wp.is_null() {
            return 0 as ::core::ffi::c_int;
        }
    }
    idx = strtonum(
        pane,
        0 as ::core::ffi::c_longlong,
        INT_MAX as ::core::ffi::c_longlong,
        &raw mut errstr,
    ) as ::core::ffi::c_int;
    if errstr.is_null() {
        (*fs).wp = window_pane_at_index((*fs).w, idx as u_int);
        if !(*fs).wp.is_null() {
            return 0 as ::core::ffi::c_int;
        }
    }
    (*fs).wp = window_find_string((*fs).w, pane);
    if !(*fs).wp.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    return -1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_find_clear_state(
    mut fs: *mut cmd_find_state,
    mut flags: ::core::ffi::c_int,
) {
    memset(
        fs as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<cmd_find_state>(),
    );
    (*fs).flags = flags;
    (*fs).idx = -1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_find_empty_state(
    mut fs: *mut cmd_find_state,
) -> ::core::ffi::c_int {
    if (*fs).s.is_null() && (*fs).wl.is_null() && (*fs).w.is_null() && (*fs).wp.is_null()
    {
        return 1 as ::core::ffi::c_int;
    }
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_find_valid_state(
    mut fs: *mut cmd_find_state,
) -> ::core::ffi::c_int {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    if (*fs).s.is_null() || (*fs).wl.is_null() || (*fs).w.is_null() || (*fs).wp.is_null()
    {
        return 0 as ::core::ffi::c_int;
    }
    if session_alive((*fs).s) == 0 {
        return 0 as ::core::ffi::c_int;
    }
    wl = winlinks_RB_MINMAX(&raw mut (*(*fs).s).windows, RB_NEGINF);
    while !wl.is_null() {
        if (*wl).window == (*fs).w && wl == (*fs).wl {
            break;
        }
        wl = winlinks_RB_NEXT(wl);
    }
    if wl.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    if (*fs).w != (*(*fs).wl).window {
        return 0 as ::core::ffi::c_int;
    }
    return window_has_pane((*fs).w, (*fs).wp);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_find_copy_state(
    mut dst: *mut cmd_find_state,
    mut src: *mut cmd_find_state,
) {
    (*dst).s = (*src).s;
    (*dst).wl = (*src).wl;
    (*dst).idx = (*src).idx;
    (*dst).w = (*src).w;
    (*dst).wp = (*src).wp;
}
unsafe extern "C" fn cmd_find_log_state(
    mut prefix: *const ::core::ffi::c_char,
    mut fs: *mut cmd_find_state,
) {
    if !(*fs).s.is_null() {
        log_debug(
            b"%s: s=$%u %s\0".as_ptr() as *const ::core::ffi::c_char,
            prefix,
            (*(*fs).s).id,
            (*(*fs).s).name,
        );
    } else {
        log_debug(b"%s: s=none\0".as_ptr() as *const ::core::ffi::c_char, prefix);
    }
    if !(*fs).wl.is_null() {
        log_debug(
            b"%s: wl=%u %d w=@%u %s\0".as_ptr() as *const ::core::ffi::c_char,
            prefix,
            (*(*fs).wl).idx,
            ((*(*fs).wl).window == (*fs).w) as ::core::ffi::c_int,
            (*(*fs).w).id,
            (*(*fs).w).name,
        );
    } else {
        log_debug(b"%s: wl=none\0".as_ptr() as *const ::core::ffi::c_char, prefix);
    }
    if !(*fs).wp.is_null() {
        log_debug(
            b"%s: wp=%%%u\0".as_ptr() as *const ::core::ffi::c_char,
            prefix,
            (*(*fs).wp).id,
        );
    } else {
        log_debug(b"%s: wp=none\0".as_ptr() as *const ::core::ffi::c_char, prefix);
    }
    if (*fs).idx != -1 as ::core::ffi::c_int {
        log_debug(
            b"%s: idx=%d\0".as_ptr() as *const ::core::ffi::c_char,
            prefix,
            (*fs).idx,
        );
    } else {
        log_debug(b"%s: idx=none\0".as_ptr() as *const ::core::ffi::c_char, prefix);
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_find_from_session(
    mut fs: *mut cmd_find_state,
    mut s: *mut session,
    mut flags: ::core::ffi::c_int,
) {
    cmd_find_clear_state(fs, flags);
    (*fs).s = s;
    (*fs).wl = (*(*fs).s).curw;
    (*fs).w = (*(*fs).wl).window;
    (*fs).wp = (*(*fs).w).active;
    cmd_find_log_state(
        b"cmd_find_from_session\0".as_ptr() as *const ::core::ffi::c_char,
        fs,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_find_from_winlink(
    mut fs: *mut cmd_find_state,
    mut wl: *mut winlink,
    mut flags: ::core::ffi::c_int,
) {
    cmd_find_clear_state(fs, flags);
    (*fs).s = (*wl).session as *mut session;
    (*fs).wl = wl;
    (*fs).w = (*wl).window;
    (*fs).wp = (*(*wl).window).active;
    cmd_find_log_state(
        b"cmd_find_from_winlink\0".as_ptr() as *const ::core::ffi::c_char,
        fs,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_find_from_session_window(
    mut fs: *mut cmd_find_state,
    mut s: *mut session,
    mut w: *mut window,
    mut flags: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    cmd_find_clear_state(fs, flags);
    (*fs).s = s;
    (*fs).w = w;
    if cmd_find_best_winlink_with_window(fs) != 0 as ::core::ffi::c_int {
        cmd_find_clear_state(fs, flags);
        return -1 as ::core::ffi::c_int;
    }
    (*fs).wp = (*(*fs).w).active;
    cmd_find_log_state(
        b"cmd_find_from_session_window\0".as_ptr() as *const ::core::ffi::c_char,
        fs,
    );
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_find_from_window(
    mut fs: *mut cmd_find_state,
    mut w: *mut window,
    mut flags: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    cmd_find_clear_state(fs, flags);
    (*fs).w = w;
    if cmd_find_best_session_with_window(fs) != 0 as ::core::ffi::c_int {
        cmd_find_clear_state(fs, flags);
        return -1 as ::core::ffi::c_int;
    }
    if cmd_find_best_winlink_with_window(fs) != 0 as ::core::ffi::c_int {
        cmd_find_clear_state(fs, flags);
        return -1 as ::core::ffi::c_int;
    }
    (*fs).wp = (*(*fs).w).active;
    cmd_find_log_state(
        b"cmd_find_from_window\0".as_ptr() as *const ::core::ffi::c_char,
        fs,
    );
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_find_from_winlink_pane(
    mut fs: *mut cmd_find_state,
    mut wl: *mut winlink,
    mut wp: *mut window_pane,
    mut flags: ::core::ffi::c_int,
) {
    cmd_find_clear_state(fs, flags);
    (*fs).s = (*wl).session as *mut session;
    (*fs).wl = wl;
    (*fs).idx = (*(*fs).wl).idx;
    (*fs).w = (*(*fs).wl).window;
    (*fs).wp = wp;
    cmd_find_log_state(
        b"cmd_find_from_winlink_pane\0".as_ptr() as *const ::core::ffi::c_char,
        fs,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_find_from_pane(
    mut fs: *mut cmd_find_state,
    mut wp: *mut window_pane,
    mut flags: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    if cmd_find_from_window(fs, (*wp).window, flags) != 0 as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    (*fs).wp = wp;
    cmd_find_log_state(
        b"cmd_find_from_pane\0".as_ptr() as *const ::core::ffi::c_char,
        fs,
    );
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_find_from_nothing(
    mut fs: *mut cmd_find_state,
    mut flags: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    cmd_find_clear_state(fs, flags);
    (*fs).s = cmd_find_best_session(
        ::core::ptr::null_mut::<*mut session>(),
        0 as u_int,
        flags,
    );
    if (*fs).s.is_null() {
        cmd_find_clear_state(fs, flags);
        return -1 as ::core::ffi::c_int;
    }
    (*fs).wl = (*(*fs).s).curw;
    (*fs).idx = (*(*fs).wl).idx;
    (*fs).w = (*(*fs).wl).window;
    (*fs).wp = (*(*fs).w).active;
    cmd_find_log_state(
        b"cmd_find_from_nothing\0".as_ptr() as *const ::core::ffi::c_char,
        fs,
    );
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_find_from_mouse(
    mut fs: *mut cmd_find_state,
    mut m: *mut mouse_event,
    mut flags: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    cmd_find_clear_state(fs, flags);
    if (*m).valid == 0 {
        return -1 as ::core::ffi::c_int;
    }
    (*fs).wp = cmd_mouse_pane(m, &raw mut (*fs).s, &raw mut (*fs).wl);
    if (*fs).wp.is_null() {
        cmd_find_clear_state(fs, flags);
        return -1 as ::core::ffi::c_int;
    }
    (*fs).w = (*(*fs).wl).window;
    cmd_find_log_state(
        b"cmd_find_from_mouse\0".as_ptr() as *const ::core::ffi::c_char,
        fs,
    );
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_find_from_client(
    mut fs: *mut cmd_find_state,
    mut c: *mut client,
    mut flags: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    if c.is_null() {
        return cmd_find_from_nothing(fs, flags);
    }
    if !(*c).session.is_null() {
        cmd_find_clear_state(fs, flags);
        (*fs).wp = (*(*(*(*c).session).curw).window).active;
        if (*fs).wp.is_null() {
            cmd_find_from_session(fs, (*c).session, flags);
            return 0 as ::core::ffi::c_int;
        }
        (*fs).s = (*c).session;
        (*fs).wl = (*(*fs).s).curw;
        (*fs).w = (*(*fs).wl).window;
        cmd_find_log_state(
            b"cmd_find_from_client\0".as_ptr() as *const ::core::ffi::c_char,
            fs,
        );
        return 0 as ::core::ffi::c_int;
    }
    cmd_find_clear_state(fs, flags);
    wp = cmd_find_inside_pane(c);
    if !wp.is_null() {
        (*fs).w = (*wp).window as *mut window;
        if cmd_find_best_session_with_window(fs) == 0 as ::core::ffi::c_int {
            (*fs).wl = (*(*fs).s).curw;
            (*fs).w = (*(*fs).wl).window;
            (*fs).wp = (*(*fs).w).active;
            cmd_find_log_state(
                b"cmd_find_from_client\0".as_ptr() as *const ::core::ffi::c_char,
                fs,
            );
            return 0 as ::core::ffi::c_int;
        }
    }
    return cmd_find_from_nothing(fs, flags);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_find_target(
    mut fs: *mut cmd_find_state,
    mut item: *mut cmdq_item,
    mut target: *const ::core::ffi::c_char,
    mut r#type: cmd_find_type,
    mut flags: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut m: *mut mouse_event = ::core::ptr::null_mut::<mouse_event>();
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut current: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    let mut colon: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut period: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut copy: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut tmp: [::core::ffi::c_char; 256] = [0; 256];
    let mut session: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut window: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut pane: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut s: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut window_only: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut pane_only: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    if flags & CMD_FIND_CANFAIL != 0 {
        flags |= CMD_FIND_QUIET;
    }
    if r#type.0 == cmd_find_type::CMD_FIND_PANE.0 {
        s = b"pane\0".as_ptr() as *const ::core::ffi::c_char;
    } else if r#type.0 == cmd_find_type::CMD_FIND_WINDOW.0 {
        s = b"window\0".as_ptr() as *const ::core::ffi::c_char;
    } else if r#type.0 == cmd_find_type::CMD_FIND_SESSION.0 {
        s = b"session\0".as_ptr() as *const ::core::ffi::c_char;
    } else {
        s = b"unknown\0".as_ptr() as *const ::core::ffi::c_char;
    }
    *(&raw mut tmp as *mut ::core::ffi::c_char) = '\0' as ::core::ffi::c_char;
    if flags & CMD_FIND_PREFER_UNATTACHED != 0 {
        strlcat(
            &raw mut tmp as *mut ::core::ffi::c_char,
            b"PREFER_UNATTACHED,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if flags & CMD_FIND_QUIET != 0 {
        strlcat(
            &raw mut tmp as *mut ::core::ffi::c_char,
            b"QUIET,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if flags & CMD_FIND_WINDOW_INDEX != 0 {
        strlcat(
            &raw mut tmp as *mut ::core::ffi::c_char,
            b"WINDOW_INDEX,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if flags & CMD_FIND_DEFAULT_MARKED != 0 {
        strlcat(
            &raw mut tmp as *mut ::core::ffi::c_char,
            b"DEFAULT_MARKED,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if flags & CMD_FIND_EXACT_SESSION != 0 {
        strlcat(
            &raw mut tmp as *mut ::core::ffi::c_char,
            b"EXACT_SESSION,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if flags & CMD_FIND_EXACT_WINDOW != 0 {
        strlcat(
            &raw mut tmp as *mut ::core::ffi::c_char,
            b"EXACT_WINDOW,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if flags & CMD_FIND_CANFAIL != 0 {
        strlcat(
            &raw mut tmp as *mut ::core::ffi::c_char,
            b"CANFAIL,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if *(&raw mut tmp as *mut ::core::ffi::c_char) as ::core::ffi::c_int
        != '\0' as ::core::ffi::c_int
    {
        tmp[strlen(&raw mut tmp as *mut ::core::ffi::c_char)
            .wrapping_sub(1 as size_t)] = '\0' as ::core::ffi::c_char;
    } else {
        strlcat(
            &raw mut tmp as *mut ::core::ffi::c_char,
            b"NONE\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    log_debug(
        b"%s: target %s, type %s, item %p, flags %s\0".as_ptr()
            as *const ::core::ffi::c_char,
        b"cmd_find_target\0".as_ptr() as *const ::core::ffi::c_char,
        if target.is_null() {
            b"none\0".as_ptr() as *const ::core::ffi::c_char
        } else {
            target
        },
        s,
        item,
        &raw mut tmp as *mut ::core::ffi::c_char,
    );
    cmd_find_clear_state(fs, flags);
    '_error: {
        if server_check_marked() != 0 && flags & CMD_FIND_DEFAULT_MARKED != 0 {
            (*fs).current = &raw mut marked_pane;
            log_debug(
                b"%s: current is marked pane\0".as_ptr() as *const ::core::ffi::c_char,
                b"cmd_find_target\0".as_ptr() as *const ::core::ffi::c_char,
            );
        } else if cmd_find_valid_state(cmdq_get_current(item)) != 0 {
            (*fs).current = cmdq_get_current(item);
            log_debug(
                b"%s: current is from queue\0".as_ptr() as *const ::core::ffi::c_char,
                b"cmd_find_target\0".as_ptr() as *const ::core::ffi::c_char,
            );
        } else if cmd_find_from_client(&raw mut current, cmdq_get_client(item), flags)
            == 0 as ::core::ffi::c_int
        {
            (*fs).current = &raw mut current;
            log_debug(
                b"%s: current is from client\0".as_ptr() as *const ::core::ffi::c_char,
                b"cmd_find_target\0".as_ptr() as *const ::core::ffi::c_char,
            );
        } else {
            if !flags & CMD_FIND_QUIET != 0 {
                cmdq_error(
                    item,
                    b"no current target\0".as_ptr() as *const ::core::ffi::c_char,
                );
            }
            break '_error;
        }
        if cmd_find_valid_state((*fs).current) == 0 {
            fatalx(
                b"invalid current find state\0".as_ptr() as *const ::core::ffi::c_char,
            );
        }
        '_found: {
            '_current: {
                if !(target.is_null()
                    || *target as ::core::ffi::c_int == '\0' as ::core::ffi::c_int)
                {
                    if strcmp(target, b"@\0".as_ptr() as *const ::core::ffi::c_char)
                        == 0 as ::core::ffi::c_int
                        || strcmp(
                            target,
                            b"{active}\0".as_ptr() as *const ::core::ffi::c_char,
                        ) == 0 as ::core::ffi::c_int
                        || strcmp(
                            target,
                            b"{current}\0".as_ptr() as *const ::core::ffi::c_char,
                        ) == 0 as ::core::ffi::c_int
                    {
                        c = cmdq_get_client(item);
                        if c.is_null() || (*c).session.is_null() {
                            cmdq_error(
                                item,
                                b"no current client\0".as_ptr()
                                    as *const ::core::ffi::c_char,
                            );
                            break '_error;
                        } else {
                            (*fs).wl = (*(*c).session).curw;
                            (*fs).wp = (*(*(*(*c).session).curw).window).active;
                            (*fs).w = (*(*(*c).session).curw).window;
                            break '_found;
                        }
                    } else if strcmp(
                        target,
                        b"=\0".as_ptr() as *const ::core::ffi::c_char,
                    ) == 0 as ::core::ffi::c_int
                        || strcmp(
                            target,
                            b"{mouse}\0".as_ptr() as *const ::core::ffi::c_char,
                        ) == 0 as ::core::ffi::c_int
                    {
                        m = &raw mut (*(cmdq_get_event
                            as unsafe extern "C" fn(
                                *mut cmdq_item,
                            ) -> *mut key_event)(item))
                            .m;
                        's_281: {
                            match r#type {
                                cmd_find_type::CMD_FIND_PANE => {
                                    (*fs).wp = cmd_mouse_pane(
                                        m,
                                        &raw mut (*fs).s,
                                        &raw mut (*fs).wl,
                                    );
                                    if !(*fs).wp.is_null() {
                                        (*fs).w = (*(*fs).wl).window;
                                        break 's_281;
                                    }
                                }
                                cmd_find_type::CMD_FIND_WINDOW
                                | cmd_find_type::CMD_FIND_SESSION => {}
                                _ => {
                                    break 's_281;
                                }
                            }
                            (*fs).wl = cmd_mouse_window(m, &raw mut (*fs).s);
                            if (*fs).wl.is_null() && !(*fs).s.is_null() {
                                (*fs).wl = (*(*fs).s).curw;
                            }
                            if !(*fs).wl.is_null() {
                                (*fs).w = (*(*fs).wl).window;
                                (*fs).wp = (*(*fs).w).active;
                            }
                        }
                        if (*fs).wp.is_null() {
                            if !flags & CMD_FIND_QUIET != 0 {
                                cmdq_error(
                                    item,
                                    b"no mouse target\0".as_ptr() as *const ::core::ffi::c_char,
                                );
                            }
                            break '_error;
                        } else {
                            break '_found;
                        }
                    } else if strcmp(
                        target,
                        b"~\0".as_ptr() as *const ::core::ffi::c_char,
                    ) == 0 as ::core::ffi::c_int
                        || strcmp(
                            target,
                            b"{marked}\0".as_ptr() as *const ::core::ffi::c_char,
                        ) == 0 as ::core::ffi::c_int
                    {
                        if server_check_marked() == 0 {
                            if !flags & CMD_FIND_QUIET != 0 {
                                cmdq_error(
                                    item,
                                    b"no marked target\0".as_ptr() as *const ::core::ffi::c_char,
                                );
                            }
                            break '_error;
                        } else {
                            cmd_find_copy_state(fs, &raw mut marked_pane);
                            break '_found;
                        }
                    } else {
                        copy = xstrdup(target);
                        colon = strchr(copy, ':' as ::core::ffi::c_int);
                        if !colon.is_null() {
                            let c2rust_fresh0 = colon;
                            colon = colon.offset(1);
                            *c2rust_fresh0 = '\0' as ::core::ffi::c_char;
                        }
                        if colon.is_null() {
                            period = strchr(copy, '.' as ::core::ffi::c_int);
                        } else {
                            period = strchr(colon, '.' as ::core::ffi::c_int);
                        }
                        if !period.is_null() {
                            let c2rust_fresh1 = period;
                            period = period.offset(1);
                            *c2rust_fresh1 = '\0' as ::core::ffi::c_char;
                        }
                        pane = ::core::ptr::null::<::core::ffi::c_char>();
                        window = pane;
                        session = window;
                        if !colon.is_null() && !period.is_null() {
                            session = copy;
                            window = colon;
                            window_only = 1 as ::core::ffi::c_int;
                            pane = period;
                            pane_only = 1 as ::core::ffi::c_int;
                        } else if !colon.is_null() && period.is_null() {
                            session = copy;
                            window = colon;
                            window_only = 1 as ::core::ffi::c_int;
                        } else if colon.is_null() && !period.is_null() {
                            window = copy;
                            pane = period;
                            pane_only = 1 as ::core::ffi::c_int;
                        } else if *copy as ::core::ffi::c_int
                            == '$' as ::core::ffi::c_int
                        {
                            session = copy;
                        } else if *copy as ::core::ffi::c_int
                            == '@' as ::core::ffi::c_int
                        {
                            window = copy;
                        } else if *copy as ::core::ffi::c_int
                            == '%' as ::core::ffi::c_int
                        {
                            pane = copy;
                        } else {
                            match r#type {
                                cmd_find_type::CMD_FIND_SESSION => {
                                    session = copy;
                                }
                                cmd_find_type::CMD_FIND_WINDOW => {
                                    window = copy;
                                }
                                cmd_find_type::CMD_FIND_PANE => {
                                    pane = copy;
                                }
                                _ => {}
                            }
                        }
                        if !session.is_null()
                            && *session as ::core::ffi::c_int
                                == '=' as ::core::ffi::c_int
                        {
                            session = session.offset(1);
                            (*fs).flags |= CMD_FIND_EXACT_SESSION;
                        }
                        if !window.is_null()
                            && *window as ::core::ffi::c_int == '=' as ::core::ffi::c_int
                        {
                            window = window.offset(1);
                            (*fs).flags |= CMD_FIND_EXACT_WINDOW;
                        }
                        if !session.is_null()
                            && *session as ::core::ffi::c_int
                                == '\0' as ::core::ffi::c_int
                        {
                            session = ::core::ptr::null::<::core::ffi::c_char>();
                        }
                        if !window.is_null()
                            && *window as ::core::ffi::c_int
                                == '\0' as ::core::ffi::c_int
                        {
                            window = ::core::ptr::null::<::core::ffi::c_char>();
                        }
                        if !pane.is_null()
                            && *pane as ::core::ffi::c_int == '\0' as ::core::ffi::c_int
                        {
                            pane = ::core::ptr::null::<::core::ffi::c_char>();
                        }
                        if !session.is_null() {
                            session = cmd_find_map_table(
                                &raw mut cmd_find_session_table
                                    as *mut [*const ::core::ffi::c_char; 2],
                                session,
                            );
                        }
                        if !window.is_null() {
                            window = cmd_find_map_table(
                                &raw mut cmd_find_window_table
                                    as *mut [*const ::core::ffi::c_char; 2],
                                window,
                            );
                        }
                        if !pane.is_null() {
                            pane = cmd_find_map_table(
                                &raw mut cmd_find_pane_table
                                    as *mut [*const ::core::ffi::c_char; 2],
                                pane,
                            );
                        }
                        if !session.is_null() || !window.is_null() || !pane.is_null() {
                            log_debug(
                                b"%s: target %s is %s%s%s%s%s%s\0".as_ptr()
                                    as *const ::core::ffi::c_char,
                                b"cmd_find_target\0".as_ptr() as *const ::core::ffi::c_char,
                                target,
                                if session.is_null() {
                                    b"\0".as_ptr() as *const ::core::ffi::c_char
                                } else {
                                    b"session \0".as_ptr() as *const ::core::ffi::c_char
                                },
                                if session.is_null() {
                                    b"\0".as_ptr() as *const ::core::ffi::c_char
                                } else {
                                    session
                                },
                                if window.is_null() {
                                    b"\0".as_ptr() as *const ::core::ffi::c_char
                                } else {
                                    b"window \0".as_ptr() as *const ::core::ffi::c_char
                                },
                                if window.is_null() {
                                    b"\0".as_ptr() as *const ::core::ffi::c_char
                                } else {
                                    window
                                },
                                if pane.is_null() {
                                    b"\0".as_ptr() as *const ::core::ffi::c_char
                                } else {
                                    b"pane \0".as_ptr() as *const ::core::ffi::c_char
                                },
                                if pane.is_null() {
                                    b"\0".as_ptr() as *const ::core::ffi::c_char
                                } else {
                                    pane
                                },
                            );
                        }
                        if !pane.is_null() && flags & CMD_FIND_WINDOW_INDEX != 0 {
                            if !flags & CMD_FIND_QUIET != 0 {
                                cmdq_error(
                                    item,
                                    b"can't specify pane here\0".as_ptr()
                                        as *const ::core::ffi::c_char,
                                );
                            }
                            break '_error;
                        } else {
                            '_no_window: {
                                if !session.is_null() {
                                    if cmd_find_get_session(fs, session)
                                        != 0 as ::core::ffi::c_int
                                    {
                                        if !flags & CMD_FIND_QUIET != 0 {
                                            cmdq_error(
                                                item,
                                                b"can't find session: %s\0".as_ptr()
                                                    as *const ::core::ffi::c_char,
                                                session,
                                            );
                                        }
                                        break '_error;
                                    } else if window.is_null() && pane.is_null() {
                                        (*fs).wl = (*(*fs).s).curw;
                                        (*fs).idx = -1 as ::core::ffi::c_int;
                                        (*fs).w = (*(*fs).wl).window;
                                        (*fs).wp = (*(*fs).w).active;
                                        break '_found;
                                    } else if !window.is_null() && pane.is_null() {
                                        if cmd_find_get_window_with_session(fs, window)
                                            != 0 as ::core::ffi::c_int
                                        {
                                            break '_no_window;
                                        } else {
                                            if !(*fs).wl.is_null() {
                                                (*fs).wp = (*(*(*fs).wl).window).active;
                                            }
                                            break '_found;
                                        }
                                    } else if window.is_null() && !pane.is_null() {
                                        if cmd_find_get_pane_with_session(fs, pane)
                                            == 0 as ::core::ffi::c_int
                                        {
                                            break '_found;
                                        }
                                    } else if cmd_find_get_window_with_session(fs, window)
                                        != 0 as ::core::ffi::c_int
                                    {
                                        break '_no_window;
                                    } else if cmd_find_get_pane_with_window(fs, pane)
                                        == 0 as ::core::ffi::c_int
                                    {
                                        break '_found;
                                    }
                                } else if !window.is_null() && !pane.is_null() {
                                    if cmd_find_get_window(fs, window, window_only)
                                        != 0 as ::core::ffi::c_int
                                    {
                                        break '_no_window;
                                    } else if cmd_find_get_pane_with_window(fs, pane)
                                        == 0 as ::core::ffi::c_int
                                    {
                                        break '_found;
                                    }
                                } else if !window.is_null() && pane.is_null() {
                                    if cmd_find_get_window(fs, window, window_only)
                                        != 0 as ::core::ffi::c_int
                                    {
                                        break '_no_window;
                                    } else {
                                        if !(*fs).wl.is_null() {
                                            (*fs).wp = (*(*(*fs).wl).window).active;
                                        }
                                        break '_found;
                                    }
                                } else if window.is_null() && !pane.is_null() {
                                    if cmd_find_get_pane(fs, pane, pane_only)
                                        == 0 as ::core::ffi::c_int
                                    {
                                        break '_found;
                                    }
                                } else {
                                    break '_current;
                                }
                                if !flags & CMD_FIND_QUIET != 0 {
                                    cmdq_error(
                                        item,
                                        b"can't find pane: %s\0".as_ptr()
                                            as *const ::core::ffi::c_char,
                                        pane,
                                    );
                                }
                                break '_error;
                            }
                            if !flags & CMD_FIND_QUIET != 0 {
                                cmdq_error(
                                    item,
                                    b"can't find window: %s\0".as_ptr()
                                        as *const ::core::ffi::c_char,
                                    window,
                                );
                            }
                            break '_error;
                        }
                    }
                }
            }
            cmd_find_copy_state(fs, (*fs).current);
            if flags & CMD_FIND_WINDOW_INDEX != 0 {
                (*fs).idx = -1 as ::core::ffi::c_int;
            }
        }
        (*fs).current = ::core::ptr::null_mut::<cmd_find_state>();
        cmd_find_log_state(
            b"cmd_find_target\0".as_ptr() as *const ::core::ffi::c_char,
            fs,
        );
        free(copy as *mut ::core::ffi::c_void);
        return 0 as ::core::ffi::c_int;
    }
    (*fs).current = ::core::ptr::null_mut::<cmd_find_state>();
    log_debug(
        b"%s: error\0".as_ptr() as *const ::core::ffi::c_char,
        b"cmd_find_target\0".as_ptr() as *const ::core::ffi::c_char,
    );
    free(copy as *mut ::core::ffi::c_void);
    if flags & CMD_FIND_CANFAIL != 0 {
        return 0 as ::core::ffi::c_int;
    }
    return -1 as ::core::ffi::c_int;
}
unsafe extern "C" fn cmd_find_current_client(
    mut item: *mut cmdq_item,
    mut quiet: ::core::ffi::c_int,
) -> *mut client {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut found: *mut client = ::core::ptr::null_mut::<client>();
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut fs: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    if !item.is_null() {
        c = cmdq_get_client(item);
    }
    if !c.is_null() && !(*c).session.is_null() {
        return c;
    }
    found = ::core::ptr::null_mut::<client>();
    if !c.is_null()
        && {
            wp = cmd_find_inside_pane(c);
            !wp.is_null()
        }
    {
        cmd_find_clear_state(&raw mut fs, CMD_FIND_QUIET);
        fs.w = (*wp).window as *mut window;
        if cmd_find_best_session_with_window(&raw mut fs) == 0 as ::core::ffi::c_int {
            found = cmd_find_best_client(fs.s);
        }
    } else {
        s = cmd_find_best_session(
            ::core::ptr::null_mut::<*mut session>(),
            0 as u_int,
            CMD_FIND_QUIET,
        );
        if !s.is_null() {
            found = cmd_find_best_client(s);
        }
    }
    if found.is_null() && !item.is_null() && quiet == 0 {
        cmdq_error(item, b"no current client\0".as_ptr() as *const ::core::ffi::c_char);
    }
    log_debug(
        b"%s: no target, return %p\0".as_ptr() as *const ::core::ffi::c_char,
        b"cmd_find_current_client\0".as_ptr() as *const ::core::ffi::c_char,
        found,
    );
    return found;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_find_client(
    mut item: *mut cmdq_item,
    mut target: *const ::core::ffi::c_char,
    mut quiet: ::core::ffi::c_int,
) -> *mut client {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut copy: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut size: size_t = 0;
    if target.is_null() {
        return cmd_find_current_client(item, quiet);
    }
    copy = xstrdup(target);
    size = strlen(copy);
    if size != 0 as size_t
        && *copy.offset(size.wrapping_sub(1 as size_t) as isize) as ::core::ffi::c_int
            == ':' as ::core::ffi::c_int
    {
        *copy.offset(size.wrapping_sub(1 as size_t) as isize) = '\0'
            as ::core::ffi::c_char;
    }
    c = clients.tqh_first;
    while !c.is_null() {
        if !(*c).session.is_null() {
            if strcmp(copy, (*c).name) == 0 as ::core::ffi::c_int {
                break;
            }
            if *(*c).ttyname as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
                if strcmp(copy, (*c).ttyname) == 0 as ::core::ffi::c_int {
                    break;
                }
                if strncmp(
                    (*c).ttyname,
                    _PATH_DEV.as_ptr(),
                    ::core::mem::size_of::<[::core::ffi::c_char; 6]>()
                        .wrapping_sub(1 as size_t),
                ) == 0 as ::core::ffi::c_int
                {
                    if strcmp(
                        copy,
                        (*c)
                            .ttyname
                            .offset(
                                ::core::mem::size_of::<[::core::ffi::c_char; 6]>() as isize,
                            )
                            .offset(-(1 as ::core::ffi::c_int as isize)),
                    ) == 0 as ::core::ffi::c_int
                    {
                        break;
                    }
                }
            }
        }
        c = (*c).entry.tqe_next;
    }
    if c.is_null() && quiet == 0 {
        cmdq_error(
            item,
            b"can't find client: %s\0".as_ptr() as *const ::core::ffi::c_char,
            copy,
        );
    }
    free(copy as *mut ::core::ffi::c_void);
    log_debug(
        b"%s: target %s, return %p\0".as_ptr() as *const ::core::ffi::c_char,
        b"cmd_find_client\0".as_ptr() as *const ::core::ffi::c_char,
        target,
        c,
    );
    return c;
}
