use crate::src::platform::libc_bindings::strtonum;
pub use crate::src::terminal::grid::{
    grid, grid_cell, grid_cell_entry, grid_default_cell, grid_extd_entry, grid_line,
    osc133_data, utf8_char, utf8_data, C2Rust_Unnamed as C2Rust_Unnamed_12,
    C2Rust_Unnamed_0 as C2Rust_Unnamed_13,
};
pub use crate::src::terminal::screen::{
    hyperlinks, progress_bar, progress_bar_state, screen, screen_cursor_style, screen_sel,
    screen_titles, screen_write_cline,
};
pub use crate::src::app::server_client::{
    client, client_file, client_file_cb, client_files, client_theme, input_requests, key_event,
    mouse_event, overlay_check_cb, overlay_draw_cb, overlay_free_cb, overlay_key_cb,
    overlay_mode_cb, overlay_resize_cb,
};
pub use crate::src::mux::session::{options, session};
pub use crate::src::ui::status::status_line;
pub use crate::src::terminal::tty::{tty, tty_term};
pub use crate::src::mux::window::{
    cmd_find_state, colour_palette, layout_cell, layout_cells, layout_geometry, layout_type,
    visible_range, visible_ranges, winlink, winlink_stack, winlinks, window, window_mode,
    window_mode_entry, window_pane, window_pane_offset, window_pane_resize,
    window_pane_resizes, window_panes,
};

unsafe extern "C" {
    pub type args;
    pub type tmuxpeer;
    pub type environ;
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
    pub type options_entry;
    unsafe fn xsnprintf(
        _: *mut ::core::ffi::c_char,
        _: size_t,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    unsafe fn format_create(
        _: *mut client,
        _: *mut cmdq_item,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
    ) -> *mut format_tree;
    unsafe fn format_free(_: *mut format_tree);
    unsafe fn format_single(
        _: *mut cmdq_item,
        _: *const ::core::ffi::c_char,
        _: *mut client,
        _: *mut session,
        _: *mut winlink,
        _: *mut window_pane,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn options_table_entry(_: *mut options_entry) -> *const options_table_entry;
    unsafe fn options_get(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> *mut options_entry;
    unsafe fn options_get_string(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> *const ::core::ffi::c_char;
    unsafe fn options_string_to_style(
        _: *mut options,
        _: *const ::core::ffi::c_char,
        _: *mut format_tree,
    ) -> *mut style;
    unsafe fn colour_tostring(_: ::core::ffi::c_int) -> *const ::core::ffi::c_char;
    unsafe fn colour_fromstring(_: *const ::core::ffi::c_char) -> ::core::ffi::c_int;
    unsafe fn attributes_tostring(_: ::core::ffi::c_int) -> *const ::core::ffi::c_char;
    unsafe fn attributes_fromstring(_: *const ::core::ffi::c_char) -> ::core::ffi::c_int;
    unsafe fn utf8_set(_: *mut utf8_data, _: u_char);
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
    unsafe fn fatalx(_: *const ::core::ffi::c_char, ...) -> !;
    unsafe fn hyperlinks_put(
        _: *mut hyperlinks,
        _: *const ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
    ) -> u_int;
    unsafe fn hyperlinks_get(
        _: *mut hyperlinks,
        _: u_int,
        _: *mut *const ::core::ffi::c_char,
        _: *mut *const ::core::ffi::c_char,
        _: *mut *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
    unsafe fn hyperlinks_init() -> *mut hyperlinks;
}
use crate::src::platform::libc_bindings::{
    free, memcpy, snprintf, strcasecmp, strchr, strcmp, strcspn, strlcpy, strncasecmp, strspn,
};
pub use crate::src::platform::libc_bindings::{
    __pid_t, __suseconds_t, __time_t, __u_char, __u_int, __u_short, cc_t, pid_t, size_t,
    speed_t, tcflag_t, termios, termios_input_speed as C2Rust_Unnamed_0,
    termios_output_speed as C2Rust_Unnamed, time_t, timeval, u_char, u_int, u_short, uint8_t,
    uint64_t,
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
pub struct style {
    pub gc: grid_cell,
    pub ignore: ::core::ffi::c_int,
    pub dim: ::core::ffi::c_int,
    pub fill: ::core::ffi::c_int,
    pub align: style_align,
    pub list: style_list,
    pub range_type: style_range_type,
    pub range_argument: u_int,
    pub range_string: [::core::ffi::c_char; 16],
    pub width: ::core::ffi::c_int,
    pub width_percentage: ::core::ffi::c_int,
    pub pad: ::core::ffi::c_int,
    pub default_type: style_default_type,
    pub link: u_int,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct style_default_type(pub ::core::ffi::c_uint);
impl style_default_type {
    pub const STYLE_DEFAULT_BASE: Self = Self(0);
    pub const STYLE_DEFAULT_PUSH: Self = Self(1);
    pub const STYLE_DEFAULT_POP: Self = Self(2);
    pub const STYLE_DEFAULT_SET: Self = Self(3);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct style_range_type(pub ::core::ffi::c_uint);
impl style_range_type {
    pub const STYLE_RANGE_NONE: Self = Self(0);
    pub const STYLE_RANGE_LEFT: Self = Self(1);
    pub const STYLE_RANGE_RIGHT: Self = Self(2);
    pub const STYLE_RANGE_PANE: Self = Self(3);
    pub const STYLE_RANGE_WINDOW: Self = Self(4);
    pub const STYLE_RANGE_SESSION: Self = Self(5);
    pub const STYLE_RANGE_USER: Self = Self(6);
    pub const STYLE_RANGE_CONTROL: Self = Self(7);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct style_list(pub ::core::ffi::c_uint);
impl style_list {
    pub const STYLE_LIST_OFF: Self = Self(0);
    pub const STYLE_LIST_ON: Self = Self(1);
    pub const STYLE_LIST_FOCUS: Self = Self(2);
    pub const STYLE_LIST_LEFT_MARKER: Self = Self(3);
    pub const STYLE_LIST_RIGHT_MARKER: Self = Self(4);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct style_align(pub ::core::ffi::c_uint);
impl style_align {
    pub const STYLE_ALIGN_DEFAULT: Self = Self(0);
    pub const STYLE_ALIGN_LEFT: Self = Self(1);
    pub const STYLE_ALIGN_CENTRE: Self = Self(2);
    pub const STYLE_ALIGN_RIGHT: Self = Self(3);
    pub const STYLE_ALIGN_ABSOLUTE_CENTRE: Self = Self(4);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct style_line_entry {
    pub expanded: *mut ::core::ffi::c_char,
    pub ranges: style_ranges,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct style_ranges {
    pub tqh_first: *mut style_range,
    pub tqh_last: *mut *mut style_range,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct style_range {
    pub r#type: style_range_type,
    pub argument: u_int,
    pub string: [::core::ffi::c_char; 16],
    pub start: u_int,
    pub end: u_int,
    pub entry: C2Rust_Unnamed_29,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_29 {
    pub tqe_next: *mut style_range,
    pub tqe_prev: *mut *mut style_range,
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
pub struct options_table_type(pub ::core::ffi::c_uint);
impl options_table_type {
    pub const OPTIONS_TABLE_STRING: Self = Self(0);
    pub const OPTIONS_TABLE_NUMBER: Self = Self(1);
    pub const OPTIONS_TABLE_KEY: Self = Self(2);
    pub const OPTIONS_TABLE_COLOUR: Self = Self(3);
    pub const OPTIONS_TABLE_FLAG: Self = Self(4);
    pub const OPTIONS_TABLE_CHOICE: Self = Self(5);
    pub const OPTIONS_TABLE_COMMAND: Self = Self(6);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct options_table_entry {
    pub name: *const ::core::ffi::c_char,
    pub alternative_name: *const ::core::ffi::c_char,
    pub r#type: options_table_type,
    pub scope: ::core::ffi::c_int,
    pub flags: ::core::ffi::c_int,
    pub minimum: u_int,
    pub maximum: u_int,
    pub choices: *mut *const ::core::ffi::c_char,
    pub default_str: *const ::core::ffi::c_char,
    pub default_num: ::core::ffi::c_longlong,
    pub default_arr: *mut *const ::core::ffi::c_char,
    pub separator: *const ::core::ffi::c_char,
    pub pattern: *const ::core::ffi::c_char,
    pub text: *const ::core::ffi::c_char,
    pub unit: *const ::core::ffi::c_char,
}
pub use crate::src::platform::libc_bindings::{UINT_MAX, __INT_MAX__};
pub use crate::src::platform::libc_bindings::NULL;
pub const GRID_ATTR_NOATTR: ::core::ffi::c_int = 0x4000 as ::core::ffi::c_int;
pub const STYLE_WIDTH_DEFAULT: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
pub const STYLE_PAD_DEFAULT: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
pub const PANE_SCROLLBARS_DEFAULT_PADDING: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const PANE_SCROLLBARS_DEFAULT_WIDTH: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const PANE_SCROLLBARS_CHARACTER: ::core::ffi::c_int = ' ' as ::core::ffi::c_int;
pub const FORMAT_NOJOBS: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
static mut style_default: style = unsafe {
    style {
        gc: grid_cell {
            data: utf8_data {
                data: [
                    ' ' as u_char,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                ],
                have: 0 as u_char,
                size: 1 as u_char,
                width: 1 as u_char,
            },
            attr: 0 as u_short,
            flags: 0 as u_char,
            fg: 8 as ::core::ffi::c_int,
            bg: 8 as ::core::ffi::c_int,
            us: 0 as ::core::ffi::c_int,
            link: 0 as u_int,
        },
        ignore: 0 as ::core::ffi::c_int,
        dim: 0 as ::core::ffi::c_int,
        fill: 8 as ::core::ffi::c_int,
        align: style_align::STYLE_ALIGN_DEFAULT,
        list: style_list::STYLE_LIST_OFF,
        range_type: style_range_type::STYLE_RANGE_NONE,
        range_argument: 0 as u_int,
        range_string: ::core::mem::transmute::<
            [u8; 16],
            [::core::ffi::c_char; 16],
        >(*b"\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0"),
        width: STYLE_WIDTH_DEFAULT,
        width_percentage: 0 as ::core::ffi::c_int,
        pad: STYLE_PAD_DEFAULT,
        default_type: style_default_type::STYLE_DEFAULT_BASE,
        link: 0 as u_int,
    }
};
static mut style_hyperlinks: *mut hyperlinks = ::core::ptr::null_mut::<hyperlinks>();
unsafe extern "C" fn style_set_range_string(
    mut sy: *mut style,
    mut s: *const ::core::ffi::c_char,
) {
    strlcpy(
        &raw mut (*sy).range_string as *mut ::core::ffi::c_char,
        s,
        ::core::mem::size_of::<[::core::ffi::c_char; 16]>(),
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn style_parse(
    mut sy: *mut style,
    mut base: *const grid_cell,
    mut r#in: *const ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut saved: style = style {
        gc: grid_cell {
            data: utf8_data {
                data: [0; 32],
                have: 0,
                size: 0,
                width: 0,
            },
            attr: 0,
            flags: 0,
            fg: 0,
            bg: 0,
            us: 0,
            link: 0,
        },
        ignore: 0,
        dim: 0,
        fill: 0,
        align: style_align::STYLE_ALIGN_DEFAULT,
        list: style_list::STYLE_LIST_OFF,
        range_type: style_range_type::STYLE_RANGE_NONE,
        range_argument: 0,
        range_string: [0; 16],
        width: 0,
        width_percentage: 0,
        pad: 0,
        default_type: style_default_type::STYLE_DEFAULT_BASE,
        link: 0,
    };
    let delimiters: [::core::ffi::c_char; 4] = ::core::mem::transmute::<
        [u8; 4],
        [::core::ffi::c_char; 4],
    >(*b" ,\n\0");
    let mut errstr: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut tmp: [::core::ffi::c_char; 256] = [0; 256];
    let mut found: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut value: ::core::ffi::c_int = 0;
    let mut end: size_t = 0;
    let mut n: u_int = 0;
    if *r#in as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        return 0 as ::core::ffi::c_int;
    }
    style_copy(&raw mut saved, sy);
    log_debug(
        b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"style_parse\0".as_ptr() as *const ::core::ffi::c_char,
        r#in,
    );
    '_error: {
        loop {
            while *r#in as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
                && !(strchr(
                    &raw const delimiters as *const ::core::ffi::c_char,
                    *r#in as ::core::ffi::c_int,
                ) as *const ::core::ffi::c_char)
                    .is_null()
            {
                r#in = r#in.offset(1);
            }
            if *r#in as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
                break;
            }
            end = strcspn(r#in, &raw const delimiters as *const ::core::ffi::c_char)
                as size_t;
            if end
                > ::core::mem::size_of::<[::core::ffi::c_char; 256]>()
                    .wrapping_sub(1usize)
            {
                break '_error;
            }
            memcpy(
                &raw mut tmp as *mut ::core::ffi::c_char as *mut ::core::ffi::c_void,
                r#in as *const ::core::ffi::c_void,
                end,
            );
            tmp[end] = '\0' as ::core::ffi::c_char;
            log_debug(
                b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
                b"style_parse\0".as_ptr() as *const ::core::ffi::c_char,
                &raw mut tmp as *mut ::core::ffi::c_char,
            );
            if strcasecmp(
                &raw mut tmp as *mut ::core::ffi::c_char,
                b"default\0".as_ptr() as *const ::core::ffi::c_char,
            ) == 0 as ::core::ffi::c_int
            {
                (*sy).gc.fg = (*base).fg;
                (*sy).gc.bg = (*base).bg;
                (*sy).gc.us = (*base).us;
                (*sy).gc.attr = (*base).attr;
                (*sy).gc.flags = (*base).flags;
                (*sy).link = 0 as u_int;
            } else if strcasecmp(
                &raw mut tmp as *mut ::core::ffi::c_char,
                b"ignore\0".as_ptr() as *const ::core::ffi::c_char,
            ) == 0 as ::core::ffi::c_int
            {
                (*sy).ignore = 1 as ::core::ffi::c_int;
            } else if strcasecmp(
                &raw mut tmp as *mut ::core::ffi::c_char,
                b"noignore\0".as_ptr() as *const ::core::ffi::c_char,
            ) == 0 as ::core::ffi::c_int
            {
                (*sy).ignore = 0 as ::core::ffi::c_int;
            } else if strcasecmp(
                &raw mut tmp as *mut ::core::ffi::c_char,
                b"push-default\0".as_ptr() as *const ::core::ffi::c_char,
            ) == 0 as ::core::ffi::c_int
            {
                (*sy).default_type = style_default_type::STYLE_DEFAULT_PUSH;
            } else if strcasecmp(
                &raw mut tmp as *mut ::core::ffi::c_char,
                b"pop-default\0".as_ptr() as *const ::core::ffi::c_char,
            ) == 0 as ::core::ffi::c_int
            {
                (*sy).default_type = style_default_type::STYLE_DEFAULT_POP;
            } else if strcasecmp(
                &raw mut tmp as *mut ::core::ffi::c_char,
                b"set-default\0".as_ptr() as *const ::core::ffi::c_char,
            ) == 0 as ::core::ffi::c_int
            {
                (*sy).default_type = style_default_type::STYLE_DEFAULT_SET;
            } else if strcasecmp(
                &raw mut tmp as *mut ::core::ffi::c_char,
                b"nolist\0".as_ptr() as *const ::core::ffi::c_char,
            ) == 0 as ::core::ffi::c_int
            {
                (*sy).list = style_list::STYLE_LIST_OFF;
            } else if strncasecmp(
                &raw mut tmp as *mut ::core::ffi::c_char,
                b"list=\0".as_ptr() as *const ::core::ffi::c_char,
                5 as size_t,
            ) == 0 as ::core::ffi::c_int
            {
                if strcasecmp(
                    (&raw mut tmp as *mut ::core::ffi::c_char)
                        .offset(5 as ::core::ffi::c_int as isize),
                    b"on\0".as_ptr() as *const ::core::ffi::c_char,
                ) == 0 as ::core::ffi::c_int
                {
                    (*sy).list = style_list::STYLE_LIST_ON;
                } else if strcasecmp(
                    (&raw mut tmp as *mut ::core::ffi::c_char)
                        .offset(5 as ::core::ffi::c_int as isize),
                    b"focus\0".as_ptr() as *const ::core::ffi::c_char,
                ) == 0 as ::core::ffi::c_int
                {
                    (*sy).list = style_list::STYLE_LIST_FOCUS;
                } else if strcasecmp(
                    (&raw mut tmp as *mut ::core::ffi::c_char)
                        .offset(5 as ::core::ffi::c_int as isize),
                    b"left-marker\0".as_ptr() as *const ::core::ffi::c_char,
                ) == 0 as ::core::ffi::c_int
                {
                    (*sy).list = style_list::STYLE_LIST_LEFT_MARKER;
                } else {
                    if strcasecmp(
                        (&raw mut tmp as *mut ::core::ffi::c_char)
                            .offset(5 as ::core::ffi::c_int as isize),
                        b"right-marker\0".as_ptr() as *const ::core::ffi::c_char,
                    ) != 0 as ::core::ffi::c_int
                    {
                        break '_error;
                    }
                    (*sy).list = style_list::STYLE_LIST_RIGHT_MARKER;
                }
            } else if strcasecmp(
                &raw mut tmp as *mut ::core::ffi::c_char,
                b"norange\0".as_ptr() as *const ::core::ffi::c_char,
            ) == 0 as ::core::ffi::c_int
            {
                (*sy).range_type = style_default.range_type;
                (*sy).range_argument = style_default.range_type.0;
                strlcpy(
                    &raw mut (*sy).range_string as *mut ::core::ffi::c_char,
                    &raw mut style_default.range_string as *mut ::core::ffi::c_char,
                    ::core::mem::size_of::<[::core::ffi::c_char; 16]>(),
                );
            } else if end > 6 as size_t
                && strncasecmp(
                    &raw mut tmp as *mut ::core::ffi::c_char,
                    b"range=\0".as_ptr() as *const ::core::ffi::c_char,
                    6 as size_t,
                ) == 0 as ::core::ffi::c_int
            {
                found = strchr(
                    (&raw mut tmp as *mut ::core::ffi::c_char)
                        .offset(6 as ::core::ffi::c_int as isize),
                    '|' as ::core::ffi::c_int,
                );
                if !found.is_null() {
                    let c2rust_fresh0 = found;
                    found = found.offset(1);
                    *c2rust_fresh0 = '\0' as ::core::ffi::c_char;
                    if *found as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
                        break '_error;
                    }
                }
                if strcasecmp(
                    (&raw mut tmp as *mut ::core::ffi::c_char)
                        .offset(6 as ::core::ffi::c_int as isize),
                    b"left\0".as_ptr() as *const ::core::ffi::c_char,
                ) == 0 as ::core::ffi::c_int
                {
                    if !found.is_null() {
                        break '_error;
                    }
                    (*sy).range_type = style_range_type::STYLE_RANGE_LEFT;
                    (*sy).range_argument = 0 as u_int;
                    style_set_range_string(
                        sy,
                        b"\0".as_ptr() as *const ::core::ffi::c_char,
                    );
                } else if strcasecmp(
                    (&raw mut tmp as *mut ::core::ffi::c_char)
                        .offset(6 as ::core::ffi::c_int as isize),
                    b"right\0".as_ptr() as *const ::core::ffi::c_char,
                ) == 0 as ::core::ffi::c_int
                {
                    if !found.is_null() {
                        break '_error;
                    }
                    (*sy).range_type = style_range_type::STYLE_RANGE_RIGHT;
                    (*sy).range_argument = 0 as u_int;
                    style_set_range_string(
                        sy,
                        b"\0".as_ptr() as *const ::core::ffi::c_char,
                    );
                } else if strcasecmp(
                    (&raw mut tmp as *mut ::core::ffi::c_char)
                        .offset(6 as ::core::ffi::c_int as isize),
                    b"control\0".as_ptr() as *const ::core::ffi::c_char,
                ) == 0 as ::core::ffi::c_int
                {
                    if found.is_null() {
                        break '_error;
                    }
                    n = strtonum(
                        found,
                        0 as ::core::ffi::c_longlong,
                        9 as ::core::ffi::c_longlong,
                        &raw mut errstr,
                    ) as u_int;
                    if !errstr.is_null() {
                        break '_error;
                    }
                    (*sy).range_type = style_range_type::STYLE_RANGE_CONTROL;
                    (*sy).range_argument = n;
                    style_set_range_string(
                        sy,
                        b"\0".as_ptr() as *const ::core::ffi::c_char,
                    );
                } else if strcasecmp(
                    (&raw mut tmp as *mut ::core::ffi::c_char)
                        .offset(6 as ::core::ffi::c_int as isize),
                    b"pane\0".as_ptr() as *const ::core::ffi::c_char,
                ) == 0 as ::core::ffi::c_int
                {
                    if found.is_null() {
                        break '_error;
                    }
                    if *found as ::core::ffi::c_int != '%' as ::core::ffi::c_int
                        || *found.offset(1isize) as ::core::ffi::c_int
                            == '\0' as ::core::ffi::c_int
                    {
                        break '_error;
                    }
                    n = strtonum(
                        found.offset(1 as ::core::ffi::c_int as isize),
                        0 as ::core::ffi::c_longlong,
                        UINT_MAX as ::core::ffi::c_longlong,
                        &raw mut errstr,
                    ) as u_int;
                    if !errstr.is_null() {
                        break '_error;
                    }
                    (*sy).range_type = style_range_type::STYLE_RANGE_PANE;
                    (*sy).range_argument = n;
                    style_set_range_string(
                        sy,
                        b"\0".as_ptr() as *const ::core::ffi::c_char,
                    );
                } else if strcasecmp(
                    (&raw mut tmp as *mut ::core::ffi::c_char)
                        .offset(6 as ::core::ffi::c_int as isize),
                    b"window\0".as_ptr() as *const ::core::ffi::c_char,
                ) == 0 as ::core::ffi::c_int
                {
                    if found.is_null() {
                        break '_error;
                    }
                    n = strtonum(
                        found,
                        0 as ::core::ffi::c_longlong,
                        UINT_MAX as ::core::ffi::c_longlong,
                        &raw mut errstr,
                    ) as u_int;
                    if !errstr.is_null() {
                        break '_error;
                    }
                    (*sy).range_type = style_range_type::STYLE_RANGE_WINDOW;
                    (*sy).range_argument = n;
                    style_set_range_string(
                        sy,
                        b"\0".as_ptr() as *const ::core::ffi::c_char,
                    );
                } else if strcasecmp(
                    (&raw mut tmp as *mut ::core::ffi::c_char)
                        .offset(6 as ::core::ffi::c_int as isize),
                    b"session\0".as_ptr() as *const ::core::ffi::c_char,
                ) == 0 as ::core::ffi::c_int
                {
                    if found.is_null() {
                        break '_error;
                    }
                    if *found as ::core::ffi::c_int != '$' as ::core::ffi::c_int
                        || *found.offset(1isize) as ::core::ffi::c_int
                            == '\0' as ::core::ffi::c_int
                    {
                        break '_error;
                    }
                    n = strtonum(
                        found.offset(1 as ::core::ffi::c_int as isize),
                        0 as ::core::ffi::c_longlong,
                        UINT_MAX as ::core::ffi::c_longlong,
                        &raw mut errstr,
                    ) as u_int;
                    if !errstr.is_null() {
                        break '_error;
                    }
                    (*sy).range_type = style_range_type::STYLE_RANGE_SESSION;
                    (*sy).range_argument = n;
                    style_set_range_string(
                        sy,
                        b"\0".as_ptr() as *const ::core::ffi::c_char,
                    );
                } else if strcasecmp(
                    (&raw mut tmp as *mut ::core::ffi::c_char)
                        .offset(6 as ::core::ffi::c_int as isize),
                    b"user\0".as_ptr() as *const ::core::ffi::c_char,
                ) == 0 as ::core::ffi::c_int
                {
                    if found.is_null() {
                        break '_error;
                    }
                    (*sy).range_type = style_range_type::STYLE_RANGE_USER;
                    (*sy).range_argument = 0 as u_int;
                    style_set_range_string(sy, found);
                }
            } else if strcasecmp(
                &raw mut tmp as *mut ::core::ffi::c_char,
                b"noalign\0".as_ptr() as *const ::core::ffi::c_char,
            ) == 0 as ::core::ffi::c_int
            {
                (*sy).align = style_default.align;
            } else if end > 6 as size_t
                && strncasecmp(
                    &raw mut tmp as *mut ::core::ffi::c_char,
                    b"align=\0".as_ptr() as *const ::core::ffi::c_char,
                    6 as size_t,
                ) == 0 as ::core::ffi::c_int
            {
                if strcasecmp(
                    (&raw mut tmp as *mut ::core::ffi::c_char)
                        .offset(6 as ::core::ffi::c_int as isize),
                    b"left\0".as_ptr() as *const ::core::ffi::c_char,
                ) == 0 as ::core::ffi::c_int
                {
                    (*sy).align = style_align::STYLE_ALIGN_LEFT;
                } else if strcasecmp(
                    (&raw mut tmp as *mut ::core::ffi::c_char)
                        .offset(6 as ::core::ffi::c_int as isize),
                    b"centre\0".as_ptr() as *const ::core::ffi::c_char,
                ) == 0 as ::core::ffi::c_int
                {
                    (*sy).align = style_align::STYLE_ALIGN_CENTRE;
                } else if strcasecmp(
                    (&raw mut tmp as *mut ::core::ffi::c_char)
                        .offset(6 as ::core::ffi::c_int as isize),
                    b"right\0".as_ptr() as *const ::core::ffi::c_char,
                ) == 0 as ::core::ffi::c_int
                {
                    (*sy).align = style_align::STYLE_ALIGN_RIGHT;
                } else {
                    if strcasecmp(
                        (&raw mut tmp as *mut ::core::ffi::c_char)
                            .offset(6 as ::core::ffi::c_int as isize),
                        b"absolute-centre\0".as_ptr() as *const ::core::ffi::c_char,
                    ) != 0 as ::core::ffi::c_int
                    {
                        break '_error;
                    }
                    (*sy).align = style_align::STYLE_ALIGN_ABSOLUTE_CENTRE;
                }
            } else if end > 5 as size_t
                && strncasecmp(
                    &raw mut tmp as *mut ::core::ffi::c_char,
                    b"fill=\0".as_ptr() as *const ::core::ffi::c_char,
                    5 as size_t,
                ) == 0 as ::core::ffi::c_int
            {
                value = colour_fromstring(
                    (&raw mut tmp as *mut ::core::ffi::c_char)
                        .offset(5 as ::core::ffi::c_int as isize),
                );
                if value == -1 as ::core::ffi::c_int {
                    break '_error;
                }
                (*sy).fill = value;
            } else if end > 4 as size_t
                && strncasecmp(
                    &raw mut tmp as *mut ::core::ffi::c_char,
                    b"dim=\0".as_ptr() as *const ::core::ffi::c_char,
                    4 as size_t,
                ) == 0 as ::core::ffi::c_int
            {
                if tmp[end.wrapping_sub(1 as size_t)] as ::core::ffi::c_int
                    == '%' as ::core::ffi::c_int
                {
                    tmp[end.wrapping_sub(1 as size_t)] = '\0' as ::core::ffi::c_char;
                }
                n = strtonum(
                    (&raw mut tmp as *mut ::core::ffi::c_char)
                        .offset(4 as ::core::ffi::c_int as isize),
                    0 as ::core::ffi::c_longlong,
                    100 as ::core::ffi::c_longlong,
                    &raw mut errstr,
                ) as u_int;
                if !errstr.is_null() {
                    break '_error;
                }
                (*sy).dim = n as ::core::ffi::c_int;
            } else if end > 3 as size_t
                && strncasecmp(
                    (&raw mut tmp as *mut ::core::ffi::c_char)
                        .offset(1 as ::core::ffi::c_int as isize),
                    b"g=\0".as_ptr() as *const ::core::ffi::c_char,
                    2 as size_t,
                ) == 0 as ::core::ffi::c_int
            {
                value = colour_fromstring(
                    (&raw mut tmp as *mut ::core::ffi::c_char)
                        .offset(3 as ::core::ffi::c_int as isize),
                );
                if value == -1 as ::core::ffi::c_int {
                    break '_error;
                }
                if *r#in as ::core::ffi::c_int == 'f' as ::core::ffi::c_int
                    || *r#in as ::core::ffi::c_int == 'F' as ::core::ffi::c_int
                {
                    if value != 8 as ::core::ffi::c_int {
                        (*sy).gc.fg = value;
                    } else {
                        (*sy).gc.fg = (*base).fg;
                    }
                } else {
                    if !(*r#in as ::core::ffi::c_int == 'b' as ::core::ffi::c_int
                        || *r#in as ::core::ffi::c_int == 'B' as ::core::ffi::c_int)
                    {
                        break '_error;
                    }
                    if value != 8 as ::core::ffi::c_int {
                        (*sy).gc.bg = value;
                    } else {
                        (*sy).gc.bg = (*base).bg;
                    }
                }
            } else if end > 3 as size_t
                && strncasecmp(
                    &raw mut tmp as *mut ::core::ffi::c_char,
                    b"us=\0".as_ptr() as *const ::core::ffi::c_char,
                    3 as size_t,
                ) == 0 as ::core::ffi::c_int
            {
                value = colour_fromstring(
                    (&raw mut tmp as *mut ::core::ffi::c_char)
                        .offset(3 as ::core::ffi::c_int as isize),
                );
                if value == -1 as ::core::ffi::c_int {
                    break '_error;
                }
                if value != 8 as ::core::ffi::c_int {
                    (*sy).gc.us = value;
                } else {
                    (*sy).gc.us = (*base).us;
                }
            } else if strcasecmp(
                &raw mut tmp as *mut ::core::ffi::c_char,
                b"none\0".as_ptr() as *const ::core::ffi::c_char,
            ) == 0 as ::core::ffi::c_int
            {
                (*sy).gc.attr = 0 as u_short;
            } else if end > 2 as size_t
                && strncasecmp(
                    &raw mut tmp as *mut ::core::ffi::c_char,
                    b"no\0".as_ptr() as *const ::core::ffi::c_char,
                    2 as size_t,
                ) == 0 as ::core::ffi::c_int
            {
                if strcmp(
                    (&raw mut tmp as *mut ::core::ffi::c_char)
                        .offset(2 as ::core::ffi::c_int as isize),
                    b"link\0".as_ptr() as *const ::core::ffi::c_char,
                ) == 0 as ::core::ffi::c_int
                {
                    (*sy).link = 0 as u_int;
                } else if strcmp(
                    (&raw mut tmp as *mut ::core::ffi::c_char)
                        .offset(2 as ::core::ffi::c_int as isize),
                    b"attr\0".as_ptr() as *const ::core::ffi::c_char,
                ) == 0 as ::core::ffi::c_int
                {
                    (*sy).gc.attr = ((*sy).gc.attr as ::core::ffi::c_int
                        | GRID_ATTR_NOATTR) as u_short;
                } else {
                    value = attributes_fromstring(
                        (&raw mut tmp as *mut ::core::ffi::c_char)
                            .offset(2 as ::core::ffi::c_int as isize),
                    );
                    if value == -1 as ::core::ffi::c_int {
                        break '_error;
                    }
                    (*sy).gc.attr = ((*sy).gc.attr as ::core::ffi::c_int & !value)
                        as u_short;
                }
            } else if end > 6 as size_t
                && strncasecmp(
                    &raw mut tmp as *mut ::core::ffi::c_char,
                    b"width=\0".as_ptr() as *const ::core::ffi::c_char,
                    6 as size_t,
                ) == 0 as ::core::ffi::c_int
            {
                if end > 7 as size_t
                    && tmp[end.wrapping_sub(1 as size_t)] as ::core::ffi::c_int
                        == '%' as ::core::ffi::c_int
                {
                    tmp[end.wrapping_sub(1 as size_t)] = '\0' as ::core::ffi::c_char;
                    n = strtonum(
                        (&raw mut tmp as *mut ::core::ffi::c_char)
                            .offset(6 as ::core::ffi::c_int as isize),
                        0 as ::core::ffi::c_longlong,
                        100 as ::core::ffi::c_longlong,
                        &raw mut errstr,
                    ) as u_int;
                    if !errstr.is_null() {
                        break '_error;
                    }
                    (*sy).width = n as ::core::ffi::c_int;
                    (*sy).width_percentage = 1 as ::core::ffi::c_int;
                } else {
                    n = strtonum(
                        (&raw mut tmp as *mut ::core::ffi::c_char)
                            .offset(6 as ::core::ffi::c_int as isize),
                        0 as ::core::ffi::c_longlong,
                        UINT_MAX as ::core::ffi::c_longlong,
                        &raw mut errstr,
                    ) as u_int;
                    if !errstr.is_null() {
                        break '_error;
                    }
                    (*sy).width = n as ::core::ffi::c_int;
                    (*sy).width_percentage = 0 as ::core::ffi::c_int;
                }
            } else if end > 4 as size_t
                && strncasecmp(
                    &raw mut tmp as *mut ::core::ffi::c_char,
                    b"pad=\0".as_ptr() as *const ::core::ffi::c_char,
                    4 as size_t,
                ) == 0 as ::core::ffi::c_int
            {
                n = strtonum(
                    (&raw mut tmp as *mut ::core::ffi::c_char)
                        .offset(4 as ::core::ffi::c_int as isize),
                    0 as ::core::ffi::c_longlong,
                    UINT_MAX as ::core::ffi::c_longlong,
                    &raw mut errstr,
                ) as u_int;
                if !errstr.is_null() {
                    break '_error;
                }
                (*sy).pad = n as ::core::ffi::c_int;
            } else if strncasecmp(
                &raw mut tmp as *mut ::core::ffi::c_char,
                b"link=\0".as_ptr() as *const ::core::ffi::c_char,
                5 as size_t,
            ) == 0 as ::core::ffi::c_int
            {
                if tmp[5usize] as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
                    (*sy).link = 0 as u_int;
                } else {
                    if style_hyperlinks.is_null() {
                        style_hyperlinks = hyperlinks_init();
                    }
                    (*sy).link = hyperlinks_put(
                        style_hyperlinks,
                        (&raw mut tmp as *mut ::core::ffi::c_char)
                            .offset(5 as ::core::ffi::c_int as isize),
                        (&raw mut tmp as *mut ::core::ffi::c_char)
                            .offset(5 as ::core::ffi::c_int as isize),
                    );
                }
            } else {
                value = attributes_fromstring(&raw mut tmp as *mut ::core::ffi::c_char);
                if value == -1 as ::core::ffi::c_int {
                    break '_error;
                }
                (*sy).gc.attr = ((*sy).gc.attr as ::core::ffi::c_int | value) as u_short;
            }
            r#in = r#in
                .offset(
                    end
                        .wrapping_add(
                            strspn(
                                r#in.offset(end as isize),
                                &raw const delimiters as *const ::core::ffi::c_char,
                            ),
                        ) as isize,
                );
            if *r#in as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
                break;
            }
        }
        return 0 as ::core::ffi::c_int;
    }
    style_copy(sy, &raw mut saved);
    return -1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn style_tostring(
    mut sy: *mut style,
) -> *const ::core::ffi::c_char {
    let mut gc: *mut grid_cell = &raw mut (*sy).gc;
    let mut off: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut comma: *const ::core::ffi::c_char = b"\0".as_ptr()
        as *const ::core::ffi::c_char;
    let mut tmp: *const ::core::ffi::c_char = b"\0".as_ptr()
        as *const ::core::ffi::c_char;
    let mut uri: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    static mut s: [::core::ffi::c_char; 2048] = [0; 2048];
    let mut b: [::core::ffi::c_char; 21] = [0; 21];
    *(&raw mut s as *mut ::core::ffi::c_char) = '\0' as ::core::ffi::c_char;
    if (*sy).list.0 != style_list::STYLE_LIST_OFF.0 {
        if (*sy).list.0 == style_list::STYLE_LIST_ON.0 {
            tmp = b"on\0".as_ptr() as *const ::core::ffi::c_char;
        } else if (*sy).list.0 == style_list::STYLE_LIST_FOCUS.0 {
            tmp = b"focus\0".as_ptr() as *const ::core::ffi::c_char;
        } else if (*sy).list.0 == style_list::STYLE_LIST_LEFT_MARKER.0 {
            tmp = b"left-marker\0".as_ptr() as *const ::core::ffi::c_char;
        } else if (*sy).list.0 == style_list::STYLE_LIST_RIGHT_MARKER.0 {
            tmp = b"right-marker\0".as_ptr() as *const ::core::ffi::c_char;
        }
        off
            += xsnprintf(
                (&raw mut s as *mut ::core::ffi::c_char).offset(off as isize),
                ::core::mem::size_of::<[::core::ffi::c_char; 2048]>()
                    .wrapping_sub(off as size_t),
                b"%slist=%s\0".as_ptr() as *const ::core::ffi::c_char,
                comma,
                tmp,
            );
        comma = b",\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if (*sy).range_type.0 != style_range_type::STYLE_RANGE_NONE.0 {
        if (*sy).range_type.0 == style_range_type::STYLE_RANGE_LEFT.0 {
            tmp = b"left\0".as_ptr() as *const ::core::ffi::c_char;
        } else if (*sy).range_type.0 == style_range_type::STYLE_RANGE_RIGHT.0 {
            tmp = b"right\0".as_ptr() as *const ::core::ffi::c_char;
        } else if (*sy).range_type.0 == style_range_type::STYLE_RANGE_PANE.0 {
            snprintf(
                &raw mut b as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 21]>(),
                b"pane|%%%u\0".as_ptr() as *const ::core::ffi::c_char,
                (*sy).range_argument,
            );
            tmp = &raw mut b as *mut ::core::ffi::c_char;
        } else if (*sy).range_type.0 == style_range_type::STYLE_RANGE_WINDOW.0 {
            snprintf(
                &raw mut b as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 21]>(),
                b"window|%u\0".as_ptr() as *const ::core::ffi::c_char,
                (*sy).range_argument,
            );
            tmp = &raw mut b as *mut ::core::ffi::c_char;
        } else if (*sy).range_type.0 == style_range_type::STYLE_RANGE_SESSION.0 {
            snprintf(
                &raw mut b as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 21]>(),
                b"session|$%u\0".as_ptr() as *const ::core::ffi::c_char,
                (*sy).range_argument,
            );
            tmp = &raw mut b as *mut ::core::ffi::c_char;
        } else if (*sy).range_type.0 == style_range_type::STYLE_RANGE_USER.0 {
            snprintf(
                &raw mut b as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 21]>(),
                b"user|%s\0".as_ptr() as *const ::core::ffi::c_char,
                &raw mut (*sy).range_string as *mut ::core::ffi::c_char,
            );
            tmp = &raw mut b as *mut ::core::ffi::c_char;
        }
        off
            += xsnprintf(
                (&raw mut s as *mut ::core::ffi::c_char).offset(off as isize),
                ::core::mem::size_of::<[::core::ffi::c_char; 2048]>()
                    .wrapping_sub(off as size_t),
                b"%srange=%s\0".as_ptr() as *const ::core::ffi::c_char,
                comma,
                tmp,
            );
        comma = b",\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if (*sy).align.0 != style_align::STYLE_ALIGN_DEFAULT.0 {
        if (*sy).align.0 == style_align::STYLE_ALIGN_LEFT.0 {
            tmp = b"left\0".as_ptr() as *const ::core::ffi::c_char;
        } else if (*sy).align.0 == style_align::STYLE_ALIGN_CENTRE.0 {
            tmp = b"centre\0".as_ptr() as *const ::core::ffi::c_char;
        } else if (*sy).align.0 == style_align::STYLE_ALIGN_RIGHT.0 {
            tmp = b"right\0".as_ptr() as *const ::core::ffi::c_char;
        } else if (*sy).align.0 == style_align::STYLE_ALIGN_ABSOLUTE_CENTRE.0 {
            tmp = b"absolute-centre\0".as_ptr() as *const ::core::ffi::c_char;
        }
        off
            += xsnprintf(
                (&raw mut s as *mut ::core::ffi::c_char).offset(off as isize),
                ::core::mem::size_of::<[::core::ffi::c_char; 2048]>()
                    .wrapping_sub(off as size_t),
                b"%salign=%s\0".as_ptr() as *const ::core::ffi::c_char,
                comma,
                tmp,
            );
        comma = b",\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if (*sy).default_type.0 != style_default_type::STYLE_DEFAULT_BASE.0 {
        if (*sy).default_type.0 == style_default_type::STYLE_DEFAULT_PUSH.0 {
            tmp = b"push-default\0".as_ptr() as *const ::core::ffi::c_char;
        } else if (*sy).default_type.0 == style_default_type::STYLE_DEFAULT_POP.0 {
            tmp = b"pop-default\0".as_ptr() as *const ::core::ffi::c_char;
        } else if (*sy).default_type.0 == style_default_type::STYLE_DEFAULT_SET.0 {
            tmp = b"set-default\0".as_ptr() as *const ::core::ffi::c_char;
        }
        off
            += xsnprintf(
                (&raw mut s as *mut ::core::ffi::c_char).offset(off as isize),
                ::core::mem::size_of::<[::core::ffi::c_char; 2048]>()
                    .wrapping_sub(off as size_t),
                b"%s%s\0".as_ptr() as *const ::core::ffi::c_char,
                comma,
                tmp,
            );
        comma = b",\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if (*sy).fill != 8 as ::core::ffi::c_int {
        off
            += xsnprintf(
                (&raw mut s as *mut ::core::ffi::c_char).offset(off as isize),
                ::core::mem::size_of::<[::core::ffi::c_char; 2048]>()
                    .wrapping_sub(off as size_t),
                b"%sfill=%s\0".as_ptr() as *const ::core::ffi::c_char,
                comma,
                colour_tostring((*sy).fill),
            );
        comma = b",\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if (*sy).dim != 0 as ::core::ffi::c_int {
        off
            += xsnprintf(
                (&raw mut s as *mut ::core::ffi::c_char).offset(off as isize),
                ::core::mem::size_of::<[::core::ffi::c_char; 2048]>()
                    .wrapping_sub(off as size_t),
                b"%sdim=%d%%\0".as_ptr() as *const ::core::ffi::c_char,
                comma,
                (*sy).dim,
            );
        comma = b",\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if (*gc).fg != 8 as ::core::ffi::c_int {
        off
            += xsnprintf(
                (&raw mut s as *mut ::core::ffi::c_char).offset(off as isize),
                ::core::mem::size_of::<[::core::ffi::c_char; 2048]>()
                    .wrapping_sub(off as size_t),
                b"%sfg=%s\0".as_ptr() as *const ::core::ffi::c_char,
                comma,
                colour_tostring((*gc).fg),
            );
        comma = b",\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if (*gc).bg != 8 as ::core::ffi::c_int {
        off
            += xsnprintf(
                (&raw mut s as *mut ::core::ffi::c_char).offset(off as isize),
                ::core::mem::size_of::<[::core::ffi::c_char; 2048]>()
                    .wrapping_sub(off as size_t),
                b"%sbg=%s\0".as_ptr() as *const ::core::ffi::c_char,
                comma,
                colour_tostring((*gc).bg),
            );
        comma = b",\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if (*gc).us != 8 as ::core::ffi::c_int {
        off
            += xsnprintf(
                (&raw mut s as *mut ::core::ffi::c_char).offset(off as isize),
                ::core::mem::size_of::<[::core::ffi::c_char; 2048]>()
                    .wrapping_sub(off as size_t),
                b"%sus=%s\0".as_ptr() as *const ::core::ffi::c_char,
                comma,
                colour_tostring((*gc).us),
            );
        comma = b",\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if (*gc).attr as ::core::ffi::c_int != 0 as ::core::ffi::c_int {
        off
            += xsnprintf(
                (&raw mut s as *mut ::core::ffi::c_char).offset(off as isize),
                ::core::mem::size_of::<[::core::ffi::c_char; 2048]>()
                    .wrapping_sub(off as size_t),
                b"%s%s\0".as_ptr() as *const ::core::ffi::c_char,
                comma,
                attributes_tostring((*gc).attr as ::core::ffi::c_int),
            );
        comma = b",\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if (*sy).width >= 0 as ::core::ffi::c_int {
        if (*sy).width_percentage != 0 {
            off
                += xsnprintf(
                    (&raw mut s as *mut ::core::ffi::c_char).offset(off as isize),
                    ::core::mem::size_of::<[::core::ffi::c_char; 2048]>()
                        .wrapping_sub(off as size_t),
                    b"%swidth=%u%%\0".as_ptr() as *const ::core::ffi::c_char,
                    comma,
                    (*sy).width,
                );
        } else {
            off
                += xsnprintf(
                    (&raw mut s as *mut ::core::ffi::c_char).offset(off as isize),
                    ::core::mem::size_of::<[::core::ffi::c_char; 2048]>()
                        .wrapping_sub(off as size_t),
                    b"%swidth=%u\0".as_ptr() as *const ::core::ffi::c_char,
                    comma,
                    (*sy).width,
                );
        }
        comma = b",\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if (*sy).pad >= 0 as ::core::ffi::c_int {
        off
            += xsnprintf(
                (&raw mut s as *mut ::core::ffi::c_char).offset(off as isize),
                ::core::mem::size_of::<[::core::ffi::c_char; 2048]>()
                    .wrapping_sub(off as size_t),
                b"%spad=%u\0".as_ptr() as *const ::core::ffi::c_char,
                comma,
                (*sy).pad,
            );
        comma = b",\0".as_ptr() as *const ::core::ffi::c_char;
    }
    uri = style_link(sy);
    if !uri.is_null() {
        xsnprintf(
            (&raw mut s as *mut ::core::ffi::c_char).offset(off as isize),
            ::core::mem::size_of::<[::core::ffi::c_char; 2048]>()
                .wrapping_sub(off as size_t),
            b"%slink=%s\0".as_ptr() as *const ::core::ffi::c_char,
            comma,
            uri,
        );
        comma = b",\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if *(&raw mut s as *mut ::core::ffi::c_char) as ::core::ffi::c_int
        == '\0' as ::core::ffi::c_int
    {
        return b"default\0".as_ptr() as *const ::core::ffi::c_char;
    }
    return &raw mut s as *mut ::core::ffi::c_char;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn style_link(mut sy: *mut style) -> *const ::core::ffi::c_char {
    let mut uri: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    if (*sy).link == 0 as u_int || style_hyperlinks.is_null() {
        return ::core::ptr::null::<::core::ffi::c_char>();
    }
    if hyperlinks_get(
        style_hyperlinks,
        (*sy).link,
        &raw mut uri,
        ::core::ptr::null_mut::<*const ::core::ffi::c_char>(),
        ::core::ptr::null_mut::<*const ::core::ffi::c_char>(),
    ) == 0
    {
        return ::core::ptr::null::<::core::ffi::c_char>();
    }
    return uri;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn style_add(
    mut gc: *mut grid_cell,
    mut oo: *mut options,
    mut name: *const ::core::ffi::c_char,
    mut ft: *mut format_tree,
) -> *mut style {
    let mut sy: *mut style = ::core::ptr::null_mut::<style>();
    let mut ft0: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    if ft.is_null() {
        ft0 = format_create(
            ::core::ptr::null_mut::<client>(),
            ::core::ptr::null_mut::<cmdq_item>(),
            0 as ::core::ffi::c_int,
            FORMAT_NOJOBS,
        );
        ft = ft0;
    }
    sy = options_string_to_style(oo, name, ft);
    if sy.is_null() {
        sy = &raw mut style_default;
    }
    if (*sy).gc.fg != 8 as ::core::ffi::c_int {
        (*gc).fg = (*sy).gc.fg;
    }
    if (*sy).gc.bg != 8 as ::core::ffi::c_int {
        (*gc).bg = (*sy).gc.bg;
    }
    if (*sy).gc.us != 8 as ::core::ffi::c_int {
        (*gc).us = (*sy).gc.us;
    }
    (*gc).attr = ((*gc).attr as ::core::ffi::c_int | (*sy).gc.attr as ::core::ffi::c_int)
        as u_short;
    if !ft0.is_null() {
        format_free(ft0);
    }
    return sy;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn style_apply(
    mut gc: *mut grid_cell,
    mut oo: *mut options,
    mut name: *const ::core::ffi::c_char,
    mut ft: *mut format_tree,
) {
    memcpy(
        gc as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    style_add(gc, oo, name, ft);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn style_parse_colour(
    mut sy: *mut style,
    mut base: *const grid_cell,
    mut s: *const ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut c: ::core::ffi::c_int = 0;
    style_set(sy, base);
    if *s as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        (*sy).gc.fg = -1 as ::core::ffi::c_int;
        return 0 as ::core::ffi::c_int;
    }
    c = colour_fromstring(s);
    if c == -1 as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    if c == 8 as ::core::ffi::c_int {
        (*sy).gc.fg = (*base).fg;
    } else {
        (*sy).gc.fg = c;
    }
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn style_set(mut sy: *mut style, mut gc: *const grid_cell) {
    memcpy(
        sy as *mut ::core::ffi::c_void,
        &raw mut style_default as *const ::core::ffi::c_void,
        ::core::mem::size_of::<style>(),
    );
    memcpy(
        &raw mut (*sy).gc as *mut ::core::ffi::c_void,
        gc as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn style_copy(mut dst: *mut style, mut src: *mut style) {
    memcpy(
        dst as *mut ::core::ffi::c_void,
        src as *const ::core::ffi::c_void,
        ::core::mem::size_of::<style>(),
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn style_set_scrollbar_style_from_option(
    mut sb_style: *mut style,
    mut oo: *mut options,
) {
    let mut oe: *const options_table_entry = ::core::ptr::null::<options_table_entry>();
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut s: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut style: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    style_set(sb_style, &raw const grid_default_cell);
    o = options_get(
        oo,
        b"pane-scrollbars-style\0".as_ptr() as *const ::core::ffi::c_char,
    );
    if o.is_null() {
        fatalx(
            b"missing pane-scrollbars-style\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    oe = options_table_entry(o);
    style = format_single(
        ::core::ptr::null_mut::<cmdq_item>(),
        (*oe).default_str,
        ::core::ptr::null_mut::<client>(),
        ::core::ptr::null_mut::<session>(),
        ::core::ptr::null_mut::<winlink>(),
        ::core::ptr::null_mut::<window_pane>(),
    );
    if style_parse(sb_style, &raw const grid_default_cell, style)
        != 0 as ::core::ffi::c_int
    {
        fatalx(
            b"bad pane-scrollbars-style default\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    s = options_get_string(
        oo,
        b"pane-scrollbars-style\0".as_ptr() as *const ::core::ffi::c_char,
    );
    if !s.is_null() {
        expanded = format_single(
            ::core::ptr::null_mut::<cmdq_item>(),
            s,
            ::core::ptr::null_mut::<client>(),
            ::core::ptr::null_mut::<session>(),
            ::core::ptr::null_mut::<winlink>(),
            ::core::ptr::null_mut::<window_pane>(),
        );
        if style_parse(sb_style, &raw const grid_default_cell, expanded)
            != 0 as ::core::ffi::c_int
        {
            style_parse(sb_style, &raw const grid_default_cell, style);
        }
        free(expanded as *mut ::core::ffi::c_void);
    }
    free(style as *mut ::core::ffi::c_void);
    if (*sb_style).width < 1 as ::core::ffi::c_int {
        (*sb_style).width = PANE_SCROLLBARS_DEFAULT_WIDTH;
    }
    if (*sb_style).pad < 0 as ::core::ffi::c_int {
        (*sb_style).pad = PANE_SCROLLBARS_DEFAULT_PADDING;
    }
    utf8_set(&raw mut (*sb_style).gc.data, PANE_SCROLLBARS_CHARACTER as u_char);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn style_ranges_init(mut srs: *mut style_ranges) {
    (*srs).tqh_first = ::core::ptr::null_mut::<style_range>();
    (*srs).tqh_last = &raw mut (*srs).tqh_first;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn style_ranges_free(mut srs: *mut style_ranges) {
    let mut sr: *mut style_range = ::core::ptr::null_mut::<style_range>();
    let mut sr1: *mut style_range = ::core::ptr::null_mut::<style_range>();
    sr = (*srs).tqh_first;
    while !sr.is_null()
        && {
            sr1 = (*sr).entry.tqe_next;
            1 as ::core::ffi::c_int != 0
        }
    {
        if !(*sr).entry.tqe_next.is_null() {
            (*(*sr).entry.tqe_next).entry.tqe_prev = (*sr).entry.tqe_prev;
        } else {
            (*srs).tqh_last = (*sr).entry.tqe_prev;
        }
        *(*sr).entry.tqe_prev = (*sr).entry.tqe_next;
        free(sr as *mut ::core::ffi::c_void);
        sr = sr1;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn style_ranges_get_range(
    mut srs: *mut style_ranges,
    mut x: u_int,
) -> *mut style_range {
    let mut sr: *mut style_range = ::core::ptr::null_mut::<style_range>();
    if srs.is_null() {
        return ::core::ptr::null_mut::<style_range>();
    }
    sr = (*srs).tqh_first;
    while !sr.is_null() {
        if x >= (*sr).start && x < (*sr).end {
            return sr;
        }
        sr = (*sr).entry.tqe_next;
    }
    return ::core::ptr::null_mut::<style_range>();
}
