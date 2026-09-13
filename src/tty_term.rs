unsafe extern "C" {
    pub type hyperlinks;
    pub type screen_write_cline;
    pub type screen_sel;
    pub type screen_titles;
    pub type event_base;
    pub type evbuffer;
    pub type bufferevent_ops;
    pub type args;
    pub type tmuxpeer;
    pub type environ;
    pub type options;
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
    pub type format_job_tree;
    pub type control_state;
    pub type cmdq_list;
    pub type options_array_item;
    pub type options_entry;
    unsafe fn tigetflag(_: *const ::core::ffi::c_char) -> ::core::ffi::c_int;
    unsafe fn tigetnum(_: *const ::core::ffi::c_char) -> ::core::ffi::c_int;
    unsafe fn tigetstr(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn tiparm_s(
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
        _: *const ::core::ffi::c_char,
        ...
    ) -> *mut ::core::ffi::c_char;
    unsafe fn fnmatch(
        __pattern: *const ::core::ffi::c_char,
        __name: *const ::core::ffi::c_char,
        __flags: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn memset(
        __s: *mut ::core::ffi::c_void,
        __c: ::core::ffi::c_int,
        __n: size_t,
    ) -> *mut ::core::ffi::c_void;
    unsafe fn strcmp(
        __s1: *const ::core::ffi::c_char,
        __s2: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
    unsafe fn strncmp(
        __s1: *const ::core::ffi::c_char,
        __s2: *const ::core::ffi::c_char,
        __n: size_t,
    ) -> ::core::ffi::c_int;
    unsafe fn strchr(
        __s: *const ::core::ffi::c_char,
        __c: ::core::ffi::c_int,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn strcspn(
        __s: *const ::core::ffi::c_char,
        __reject: *const ::core::ffi::c_char,
    ) -> usize;
    unsafe fn strstr(
        __haystack: *const ::core::ffi::c_char,
        __needle: *const ::core::ffi::c_char,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn strlen(__s: *const ::core::ffi::c_char) -> size_t;
    unsafe fn strcasecmp(
        __s1: *const ::core::ffi::c_char,
        __s2: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
    static mut cur_term: *mut TERMINAL;
    unsafe fn del_curterm(_: *mut TERMINAL) -> ::core::ffi::c_int;
    unsafe fn setupterm(
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
        _: *mut ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn free(__ptr: *mut ::core::ffi::c_void);
    unsafe fn strnvis(
        _: *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        _: size_t,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn strunvis(
        _: *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
    unsafe fn strtonum(
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_longlong,
        _: ::core::ffi::c_longlong,
        _: *mut *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_longlong;
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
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
    unsafe fn xsnprintf(
        _: *mut ::core::ffi::c_char,
        _: size_t,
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
    unsafe fn options_array_item_value(_: *mut options_array_item) -> *mut options_value;
    unsafe fn environ_find(
        _: *mut environ,
        _: *const ::core::ffi::c_char,
    ) -> *mut environ_entry;
    unsafe fn tty_parse_client_features(
        _: *mut client,
        _: *const ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
    );
    unsafe fn tty_apply_features(_: *mut tty_term) -> ::core::ffi::c_int;
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
    unsafe fn fatalx(_: *const ::core::ffi::c_char, ...) -> !;
}
pub type __u_char = ::core::ffi::c_uchar;
pub type __u_short = ::core::ffi::c_ushort;
pub type __u_int = ::core::ffi::c_uint;
pub type __pid_t = ::core::ffi::c_int;
pub type __time_t = ::core::ffi::c_long;
pub type __suseconds_t = ::core::ffi::c_long;
pub type u_char = __u_char;
pub type u_short = __u_short;
pub type u_int = __u_int;
pub type pid_t = __pid_t;
pub type time_t = __time_t;
pub type size_t = usize;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct timeval {
    pub tv_sec: __time_t,
    pub tv_usec: __suseconds_t,
}
pub type uint8_t = u8;
pub type uint64_t = u64;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct screen {
    pub title: *mut ::core::ffi::c_char,
    pub path: *mut ::core::ffi::c_char,
    pub titles: *mut screen_titles,
    pub ntitles: u_int,
    pub grid: *mut grid,
    pub cx: u_int,
    pub cy: u_int,
    pub cstyle: screen_cursor_style,
    pub default_cstyle: screen_cursor_style,
    pub ccolour: ::core::ffi::c_int,
    pub default_ccolour: ::core::ffi::c_int,
    pub rupper: u_int,
    pub rlower: u_int,
    pub mode: ::core::ffi::c_int,
    pub default_mode: ::core::ffi::c_int,
    pub saved_cx: u_int,
    pub saved_cy: u_int,
    pub saved_grid: *mut grid,
    pub saved_cell: grid_cell,
    pub saved_flags: ::core::ffi::c_int,
    pub tabs: *mut bitstr_t,
    pub sel: *mut screen_sel,
    pub write_list: *mut screen_write_cline,
    pub hyperlinks: *mut hyperlinks,
    pub progress_bar: progress_bar,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct progress_bar {
    pub state: progress_bar_state,
    pub progress: ::core::ffi::c_int,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct progress_bar_state(pub ::core::ffi::c_uint);
impl progress_bar_state {
    pub const PROGRESS_BAR_HIDDEN: Self = Self(0);
    pub const PROGRESS_BAR_NORMAL: Self = Self(1);
    pub const PROGRESS_BAR_ERROR: Self = Self(2);
    pub const PROGRESS_BAR_INDETERMINATE: Self = Self(3);
    pub const PROGRESS_BAR_PAUSED: Self = Self(4);
}
pub type bitstr_t = ::core::ffi::c_uchar;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct grid_cell {
    pub data: utf8_data,
    pub attr: u_short,
    pub flags: u_char,
    pub fg: ::core::ffi::c_int,
    pub bg: ::core::ffi::c_int,
    pub us: ::core::ffi::c_int,
    pub link: u_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct utf8_data {
    pub data: [u_char; 32],
    pub have: u_char,
    pub size: u_char,
    pub width: u_char,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct grid {
    pub flags: ::core::ffi::c_int,
    pub sx: u_int,
    pub sy: u_int,
    pub hscrolled: u_int,
    pub hsize: u_int,
    pub hlimit: u_int,
    pub scroll_added: u_int,
    pub scroll_collected: u_int,
    pub scroll_generation: u_int,
    pub linedata: *mut grid_line,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct grid_line {
    pub celldata: *mut grid_cell_entry,
    pub extddata: *mut grid_extd_entry,
    pub cellused: u_short,
    pub cellsize: u_short,
    pub extdsize: u_int,
    pub time: u_int,
    pub osc133_data: osc133_data,
    pub flags: u_short,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct osc133_data {
    pub prompt_col: u_short,
    pub cmd_col: u_short,
    pub out_start_col: u_short,
    pub out_end_col: u_short,
    pub exit_status: u_char,
}
#[derive(Copy, Clone)]
#[repr(C, packed)]
pub struct grid_extd_entry {
    pub data: utf8_char,
    pub attr: u_short,
    pub flags: u_char,
    pub fg: ::core::ffi::c_int,
    pub bg: ::core::ffi::c_int,
    pub us: ::core::ffi::c_int,
    pub link: u_int,
}
pub type utf8_char = u_int;
#[derive(Copy, Clone)]
#[repr(C, packed)]
pub struct grid_cell_entry {
    pub c2rust_unnamed: C2Rust_Unnamed,
    pub flags: u_char,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed {
    pub offset: u_int,
    pub data: C2Rust_Unnamed_0,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_0 {
    pub attr: u_char,
    pub fg: u_char,
    pub bg: u_char,
    pub data: u_char,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct screen_cursor_style(pub ::core::ffi::c_uint);
impl screen_cursor_style {
    pub const SCREEN_CURSOR_DEFAULT: Self = Self(0);
    pub const SCREEN_CURSOR_BLOCK: Self = Self(1);
    pub const SCREEN_CURSOR_UNDERLINE: Self = Self(2);
    pub const SCREEN_CURSOR_BAR: Self = Self(3);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct termtype {
    pub term_names: *mut ::core::ffi::c_char,
    pub str_table: *mut ::core::ffi::c_char,
    pub Booleans: *mut ::core::ffi::c_char,
    pub Numbers: *mut ::core::ffi::c_short,
    pub Strings: *mut *mut ::core::ffi::c_char,
    pub ext_str_table: *mut ::core::ffi::c_char,
    pub ext_Names: *mut *mut ::core::ffi::c_char,
    pub num_Booleans: ::core::ffi::c_ushort,
    pub num_Numbers: ::core::ffi::c_ushort,
    pub num_Strings: ::core::ffi::c_ushort,
    pub ext_Booleans: ::core::ffi::c_ushort,
    pub ext_Numbers: ::core::ffi::c_ushort,
    pub ext_Strings: ::core::ffi::c_ushort,
}
pub type TERMTYPE = termtype;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct term {
    pub r#type: TERMTYPE,
}
pub type TERMINAL = term;
pub type cc_t = ::core::ffi::c_uchar;
pub type speed_t = ::core::ffi::c_uint;
pub type tcflag_t = ::core::ffi::c_uint;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct termios {
    pub c_iflag: tcflag_t,
    pub c_oflag: tcflag_t,
    pub c_cflag: tcflag_t,
    pub c_lflag: tcflag_t,
    pub c_line: cc_t,
    pub c_cc: [cc_t; 32],
    pub c2rust_unnamed: C2Rust_Unnamed_2,
    pub c2rust_unnamed_0: C2Rust_Unnamed_1,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed_1 {
    pub __ospeed: speed_t,
    pub c_ospeed: speed_t,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed_2 {
    pub __ispeed: speed_t,
    pub c_ispeed: speed_t,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct event {
    pub ev_evcallback: event_callback,
    pub ev_timeout_pos: C2Rust_Unnamed_8,
    pub ev_fd: ::core::ffi::c_int,
    pub ev_base: *mut event_base,
    pub ev_: C2Rust_Unnamed_3,
    pub ev_events: ::core::ffi::c_short,
    pub ev_res: ::core::ffi::c_short,
    pub ev_timeout: timeval,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed_3 {
    pub ev_io: C2Rust_Unnamed_6,
    pub ev_signal: C2Rust_Unnamed_4,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_4 {
    pub ev_signal_next: C2Rust_Unnamed_5,
    pub ev_ncalls: ::core::ffi::c_short,
    pub ev_pncalls: *mut ::core::ffi::c_short,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_5 {
    pub le_next: *mut event,
    pub le_prev: *mut *mut event,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_6 {
    pub ev_io_next: C2Rust_Unnamed_7,
    pub ev_timeout: timeval,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_7 {
    pub le_next: *mut event,
    pub le_prev: *mut *mut event,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed_8 {
    pub ev_next_with_common_timeout: C2Rust_Unnamed_9,
    pub min_heap_idx: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_9 {
    pub tqe_next: *mut event,
    pub tqe_prev: *mut *mut event,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct event_callback {
    pub evcb_active_next: C2Rust_Unnamed_11,
    pub evcb_flags: ::core::ffi::c_short,
    pub evcb_pri: uint8_t,
    pub evcb_closure: uint8_t,
    pub evcb_cb_union: C2Rust_Unnamed_10,
    pub evcb_arg: *mut ::core::ffi::c_void,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed_10 {
    pub evcb_callback: Option<
        unsafe extern "C" fn(
            ::core::ffi::c_int,
            ::core::ffi::c_short,
            *mut ::core::ffi::c_void,
        ) -> (),
    >,
    pub evcb_selfcb: Option<
        unsafe extern "C" fn(*mut event_callback, *mut ::core::ffi::c_void) -> (),
    >,
    pub evcb_evfinalize: Option<
        unsafe extern "C" fn(*mut event, *mut ::core::ffi::c_void) -> (),
    >,
    pub evcb_cbfinalize: Option<
        unsafe extern "C" fn(*mut event_callback, *mut ::core::ffi::c_void) -> (),
    >,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_11 {
    pub tqe_next: *mut event_callback,
    pub tqe_prev: *mut *mut event_callback,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct bufferevent {
    pub ev_base: *mut event_base,
    pub be_ops: *const bufferevent_ops,
    pub ev_read: event,
    pub ev_write: event,
    pub input: *mut evbuffer,
    pub output: *mut evbuffer,
    pub wm_read: event_watermark,
    pub wm_write: event_watermark,
    pub readcb: bufferevent_data_cb,
    pub writecb: bufferevent_data_cb,
    pub errorcb: bufferevent_event_cb,
    pub cbarg: *mut ::core::ffi::c_void,
    pub timeout_read: timeval,
    pub timeout_write: timeval,
    pub enabled: ::core::ffi::c_short,
}
pub type bufferevent_event_cb = Option<
    unsafe extern "C" fn(
        *mut bufferevent,
        ::core::ffi::c_short,
        *mut ::core::ffi::c_void,
    ) -> (),
>;
pub type bufferevent_data_cb = Option<
    unsafe extern "C" fn(*mut bufferevent, *mut ::core::ffi::c_void) -> (),
>;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct event_watermark {
    pub low: size_t,
    pub high: size_t,
}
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
pub struct client {
    pub name: *const ::core::ffi::c_char,
    pub peer: *mut tmuxpeer,
    pub user: *const ::core::ffi::c_char,
    pub queue: *mut cmdq_list,
    pub control_state: *mut control_state,
    pub pause_age: u_int,
    pub pid: pid_t,
    pub fd: ::core::ffi::c_int,
    pub out_fd: ::core::ffi::c_int,
    pub event: event,
    pub retval: ::core::ffi::c_int,
    pub creation_time: timeval,
    pub activity_time: timeval,
    pub last_activity_time: timeval,
    pub environ: *mut environ,
    pub jobs: *mut format_job_tree,
    pub title: *mut ::core::ffi::c_char,
    pub path: *mut ::core::ffi::c_char,
    pub cwd: *const ::core::ffi::c_char,
    pub progress_bar: progress_bar,
    pub term_name: *mut ::core::ffi::c_char,
    pub term_features: ::core::ffi::c_int,
    pub term_nofeatures: ::core::ffi::c_int,
    pub term_type: *mut ::core::ffi::c_char,
    pub term_caps: *mut *mut ::core::ffi::c_char,
    pub term_ncaps: u_int,
    pub ttyname: *mut ::core::ffi::c_char,
    pub tty: tty,
    pub written: size_t,
    pub discarded: size_t,
    pub redraw: size_t,
    pub redraw_scene: *mut redraw_scene,
    pub repeat_timer: event,
    pub click_timer: event,
    pub click_loc: ::core::ffi::c_int,
    pub click_wp: ::core::ffi::c_int,
    pub exit_timer: event,
    pub click_button: u_int,
    pub click_event: mouse_event,
    pub status: status_line,
    pub cycle_timer: event,
    pub theme: client_theme,
    pub input_requests: input_requests,
    pub flags: uint64_t,
    pub exit_type: C2Rust_Unnamed_33,
    pub exit_msgtype: msgtype,
    pub exit_session: *mut ::core::ffi::c_char,
    pub exit_message: *mut ::core::ffi::c_char,
    pub keytable: *mut key_table,
    pub last_key: key_code,
    pub paste_time: time_t,
    pub message_ignore_keys: ::core::ffi::c_int,
    pub message_ignore_styles: ::core::ffi::c_int,
    pub message_string: *mut ::core::ffi::c_char,
    pub message_timer: event,
    pub prompt: *mut prompt,
    pub session: *mut session,
    pub last_session: *mut session,
    pub references: ::core::ffi::c_int,
    pub theme_colours: [::core::ffi::c_int; 10],
    pub pan_window: *mut ::core::ffi::c_void,
    pub pan_ox: u_int,
    pub pan_oy: u_int,
    pub overlay_check: overlay_check_cb,
    pub overlay_mode: overlay_mode_cb,
    pub overlay_draw: overlay_draw_cb,
    pub overlay_key: overlay_key_cb,
    pub overlay_free: overlay_free_cb,
    pub overlay_resize: overlay_resize_cb,
    pub overlay_data: *mut ::core::ffi::c_void,
    pub overlay_timer: event,
    pub files: client_files,
    pub source_file_depth: u_int,
    pub clipboard_panes: *mut u_int,
    pub clipboard_npanes: u_int,
    pub entry: C2Rust_Unnamed_12,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_12 {
    pub tqe_next: *mut client,
    pub tqe_prev: *mut *mut client,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct client_files {
    pub rbh_root: *mut client_file,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct client_file {
    pub c: *mut client,
    pub peer: *mut tmuxpeer,
    pub tree: *mut client_files,
    pub references: ::core::ffi::c_int,
    pub stream: ::core::ffi::c_int,
    pub path: *mut ::core::ffi::c_char,
    pub buffer: *mut evbuffer,
    pub event: *mut bufferevent,
    pub fd: ::core::ffi::c_int,
    pub error: ::core::ffi::c_int,
    pub closed: ::core::ffi::c_int,
    pub cb: client_file_cb,
    pub data: *mut ::core::ffi::c_void,
    pub entry: C2Rust_Unnamed_13,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_13 {
    pub rbe_left: *mut client_file,
    pub rbe_right: *mut client_file,
    pub rbe_parent: *mut client_file,
    pub rbe_color: ::core::ffi::c_int,
}
pub type client_file_cb = Option<
    unsafe extern "C" fn(
        *mut client,
        *const ::core::ffi::c_char,
        ::core::ffi::c_int,
        ::core::ffi::c_int,
        *mut evbuffer,
        *mut ::core::ffi::c_void,
    ) -> (),
>;
pub type overlay_resize_cb = Option<
    unsafe extern "C" fn(*mut client, *mut ::core::ffi::c_void) -> (),
>;
pub type overlay_free_cb = Option<
    unsafe extern "C" fn(*mut client, *mut ::core::ffi::c_void) -> (),
>;
pub type overlay_key_cb = Option<
    unsafe extern "C" fn(
        *mut client,
        *mut ::core::ffi::c_void,
        *mut key_event,
    ) -> ::core::ffi::c_int,
>;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct key_event {
    pub client: *mut client,
    pub key: key_code,
    pub m: mouse_event,
    pub buf: *mut ::core::ffi::c_char,
    pub len: size_t,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct mouse_event {
    pub valid: ::core::ffi::c_int,
    pub ignore: ::core::ffi::c_int,
    pub key: key_code,
    pub statusat: ::core::ffi::c_int,
    pub statuslines: u_int,
    pub x: u_int,
    pub y: u_int,
    pub b: u_int,
    pub lx: u_int,
    pub ly: u_int,
    pub lb: u_int,
    pub ox: u_int,
    pub oy: u_int,
    pub s: ::core::ffi::c_int,
    pub w: ::core::ffi::c_int,
    pub wp: ::core::ffi::c_int,
    pub sgr_type: u_int,
    pub sgr_b: u_int,
}
pub type key_code = ::core::ffi::c_ulonglong;
pub type overlay_draw_cb = Option<
    unsafe extern "C" fn(*mut client, *mut ::core::ffi::c_void) -> (),
>;
pub type overlay_mode_cb = Option<
    unsafe extern "C" fn(
        *mut client,
        *mut ::core::ffi::c_void,
        *mut u_int,
        *mut u_int,
    ) -> *mut screen,
>;
pub type overlay_check_cb = Option<
    unsafe extern "C" fn(
        *mut client,
        *mut ::core::ffi::c_void,
        u_int,
        u_int,
        u_int,
    ) -> *mut visible_ranges,
>;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct visible_ranges {
    pub ranges: *mut visible_range,
    pub used: u_int,
    pub size: u_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct visible_range {
    pub px: u_int,
    pub nx: u_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct session {
    pub id: u_int,
    pub name: *mut ::core::ffi::c_char,
    pub cwd: *const ::core::ffi::c_char,
    pub creation_time: timeval,
    pub last_attached_time: timeval,
    pub activity_time: timeval,
    pub last_activity_time: timeval,
    pub lock_timer: event,
    pub curw: *mut winlink,
    pub lastw: winlink_stack,
    pub windows: winlinks,
    pub statusat: ::core::ffi::c_int,
    pub statuslines: u_int,
    pub options: *mut options,
    pub flags: ::core::ffi::c_int,
    pub attached: u_int,
    pub tio: *mut termios,
    pub environ: *mut environ,
    pub references: ::core::ffi::c_int,
    pub gentry: C2Rust_Unnamed_15,
    pub entry: C2Rust_Unnamed_14,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_14 {
    pub rbe_left: *mut session,
    pub rbe_right: *mut session,
    pub rbe_parent: *mut session,
    pub rbe_color: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_15 {
    pub tqe_next: *mut session,
    pub tqe_prev: *mut *mut session,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct winlinks {
    pub rbh_root: *mut winlink,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct winlink {
    pub idx: ::core::ffi::c_int,
    pub session: *mut session,
    pub window: *mut window,
    pub flags: ::core::ffi::c_int,
    pub entry: C2Rust_Unnamed_18,
    pub wentry: C2Rust_Unnamed_17,
    pub sentry: C2Rust_Unnamed_16,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_16 {
    pub tqe_next: *mut winlink,
    pub tqe_prev: *mut *mut winlink,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_17 {
    pub tqe_next: *mut winlink,
    pub tqe_prev: *mut *mut winlink,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_18 {
    pub rbe_left: *mut winlink,
    pub rbe_right: *mut winlink,
    pub rbe_parent: *mut winlink,
    pub rbe_color: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window {
    pub id: u_int,
    pub latest: *mut ::core::ffi::c_void,
    pub name: *mut ::core::ffi::c_char,
    pub name_event: event,
    pub name_time: timeval,
    pub alerts_timer: event,
    pub offset_timer: event,
    pub activity_time: timeval,
    pub creation_time: timeval,
    pub active: *mut window_pane,
    pub modal: *mut window_pane,
    pub modal_last: *mut window_pane,
    pub was_zoomed: *mut window_pane,
    pub last_panes: window_panes,
    pub z_index: window_panes,
    pub panes: window_panes,
    pub lastlayout: ::core::ffi::c_int,
    pub layout_root: *mut layout_cell,
    pub saved_layout_root: *mut layout_cell,
    pub old_layout: *mut ::core::ffi::c_char,
    pub sx: u_int,
    pub sy: u_int,
    pub manual_sx: u_int,
    pub manual_sy: u_int,
    pub xpixel: u_int,
    pub ypixel: u_int,
    pub new_sx: u_int,
    pub new_sy: u_int,
    pub new_xpixel: u_int,
    pub new_ypixel: u_int,
    pub redraw_scene_generation: uint64_t,
    pub menu: *mut menu_data,
    pub menu_last_px: u_int,
    pub menu_last_py: u_int,
    pub last_new_pane_x: u_int,
    pub last_new_pane_y: u_int,
    pub sb: ::core::ffi::c_int,
    pub sb_pos: ::core::ffi::c_int,
    pub inside_cell: grid_cell,
    pub outside_cell: grid_cell,
    pub flags: ::core::ffi::c_int,
    pub alerts_queued: ::core::ffi::c_int,
    pub alerts_entry: C2Rust_Unnamed_21,
    pub options: *mut options,
    pub references: u_int,
    pub winlinks: C2Rust_Unnamed_20,
    pub entry: C2Rust_Unnamed_19,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_19 {
    pub rbe_left: *mut window,
    pub rbe_right: *mut window,
    pub rbe_parent: *mut window,
    pub rbe_color: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_20 {
    pub tqh_first: *mut winlink,
    pub tqh_last: *mut *mut winlink,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_21 {
    pub tqe_next: *mut window,
    pub tqe_prev: *mut *mut window,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct layout_cell {
    pub r#type: layout_type,
    pub flags: ::core::ffi::c_int,
    pub parent: *mut layout_cell,
    pub g: layout_geometry,
    pub fg: layout_geometry,
    pub wp: *mut window_pane,
    pub cells: layout_cells,
    pub entry: C2Rust_Unnamed_22,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_22 {
    pub tqe_next: *mut layout_cell,
    pub tqe_prev: *mut *mut layout_cell,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct layout_cells {
    pub tqh_first: *mut layout_cell,
    pub tqh_last: *mut *mut layout_cell,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_pane {
    pub id: u_int,
    pub references: ::core::ffi::c_int,
    pub active_point: u_int,
    pub window: *mut window,
    pub options: *mut options,
    pub layout_cell: *mut layout_cell,
    pub saved_layout_cell: *mut layout_cell,
    pub sx: u_int,
    pub sy: u_int,
    pub xoff: ::core::ffi::c_int,
    pub yoff: ::core::ffi::c_int,
    pub flags: ::core::ffi::c_int,
    pub sync_dirty: *mut bitstr_t,
    pub sync_dirty_size: u_int,
    pub sb_slider_y: u_int,
    pub sb_slider_h: u_int,
    pub sb_auto_visible: ::core::ffi::c_int,
    pub sb_auto_hover: ::core::ffi::c_int,
    pub sb_auto_timer: event,
    pub argc: ::core::ffi::c_int,
    pub argv: *mut *mut ::core::ffi::c_char,
    pub shell: *mut ::core::ffi::c_char,
    pub cwd: *mut ::core::ffi::c_char,
    pub pid: pid_t,
    pub tty: [::core::ffi::c_char; 32],
    pub status: ::core::ffi::c_int,
    pub dead_time: timeval,
    pub wait_item: *mut cmdq_item,
    pub editor: *mut spawn_editor_state,
    pub output_generation: uint64_t,
    pub last_output_time: time_t,
    pub last_prompt_time: time_t,
    pub cmd_start_time: time_t,
    pub cmd_end_time: time_t,
    pub cmd_status: ::core::ffi::c_int,
    pub fd: ::core::ffi::c_int,
    pub event: *mut bufferevent,
    pub offset: window_pane_offset,
    pub base_offset: size_t,
    pub resize_queue: window_pane_resizes,
    pub resize_timer: event,
    pub sync_timer: event,
    pub ictx: *mut input_ctx,
    pub cached_gc: grid_cell,
    pub cached_active_gc: grid_cell,
    pub cached_dim: u_int,
    pub cached_active_dim: u_int,
    pub palette: colour_palette,
    pub last_theme: client_theme,
    pub border_status_line: style_line_entry,
    pub pipe_fd: ::core::ffi::c_int,
    pub pipe_pid: pid_t,
    pub pipe_event: *mut bufferevent,
    pub pipe_offset: window_pane_offset,
    pub screen: *mut screen,
    pub base: screen,
    pub status_screen: screen,
    pub modes: C2Rust_Unnamed_27,
    pub searchstr: *mut ::core::ffi::c_char,
    pub searchregex: ::core::ffi::c_int,
    pub prompt: *mut prompt,
    pub prompt_data: *mut window_pane_prompt,
    pub prompt_cx: u_int,
    pub border_gc_set: ::core::ffi::c_int,
    pub border_gc: grid_cell,
    pub active_border_gc_set: ::core::ffi::c_int,
    pub active_border_gc: grid_cell,
    pub control_bg: ::core::ffi::c_int,
    pub control_fg: ::core::ffi::c_int,
    pub scrollbar_style: style,
    pub r: visible_ranges,
    pub entry: C2Rust_Unnamed_26,
    pub sentry: C2Rust_Unnamed_25,
    pub zentry: C2Rust_Unnamed_24,
    pub tree_entry: C2Rust_Unnamed_23,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_23 {
    pub rbe_left: *mut window_pane,
    pub rbe_right: *mut window_pane,
    pub rbe_parent: *mut window_pane,
    pub rbe_color: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_24 {
    pub tqe_next: *mut window_pane,
    pub tqe_prev: *mut *mut window_pane,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_25 {
    pub tqe_next: *mut window_pane,
    pub tqe_prev: *mut *mut window_pane,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_26 {
    pub tqe_next: *mut window_pane,
    pub tqe_prev: *mut *mut window_pane,
}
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
pub struct C2Rust_Unnamed_27 {
    pub tqh_first: *mut window_mode_entry,
    pub tqh_last: *mut *mut window_mode_entry,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_mode_entry {
    pub wp: *mut window_pane,
    pub swp: *mut window_pane,
    pub mode: *const window_mode,
    pub data: *mut ::core::ffi::c_void,
    pub screen: *mut screen,
    pub prefix: u_int,
    pub kill: ::core::ffi::c_int,
    pub entry: C2Rust_Unnamed_28,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_28 {
    pub tqe_next: *mut window_mode_entry,
    pub tqe_prev: *mut *mut window_mode_entry,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_mode {
    pub name: *const ::core::ffi::c_char,
    pub default_format: *const ::core::ffi::c_char,
    pub flags: ::core::ffi::c_int,
    pub init: Option<
        unsafe extern "C" fn(
            *mut window_mode_entry,
            *mut cmdq_item,
            *mut cmd_find_state,
            *mut args,
        ) -> *mut screen,
    >,
    pub free: Option<unsafe extern "C" fn(*mut window_mode_entry) -> ()>,
    pub resize: Option<unsafe extern "C" fn(*mut window_mode_entry, u_int, u_int) -> ()>,
    pub update: Option<unsafe extern "C" fn(*mut window_mode_entry) -> ()>,
    pub style_changed: Option<unsafe extern "C" fn(*mut window_mode_entry) -> ()>,
    pub key: Option<
        unsafe extern "C" fn(
            *mut window_mode_entry,
            *mut client,
            *mut session,
            *mut winlink,
            key_code,
            *mut mouse_event,
        ) -> (),
    >,
    pub key_table: Option<
        unsafe extern "C" fn(*mut window_mode_entry) -> *const ::core::ffi::c_char,
    >,
    pub command: Option<
        unsafe extern "C" fn(
            *mut window_mode_entry,
            *mut client,
            *mut session,
            *mut winlink,
            *mut args,
            *mut mouse_event,
        ) -> (),
    >,
    pub formats: Option<
        unsafe extern "C" fn(*mut window_mode_entry, *mut format_tree) -> (),
    >,
    pub get_screen: Option<unsafe extern "C" fn(*mut window_mode_entry) -> *mut screen>,
}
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
pub struct window_pane_offset {
    pub used: size_t,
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
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct client_theme(pub ::core::ffi::c_uint);
impl client_theme {
    pub const THEME_UNKNOWN: Self = Self(0);
    pub const THEME_LIGHT: Self = Self(1);
    pub const THEME_DARK: Self = Self(2);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct colour_palette {
    pub fg: ::core::ffi::c_int,
    pub bg: ::core::ffi::c_int,
    pub palette: *mut ::core::ffi::c_int,
    pub default_palette: *mut ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_pane_resizes {
    pub tqh_first: *mut window_pane_resize,
    pub tqh_last: *mut *mut window_pane_resize,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_pane_resize {
    pub sx: u_int,
    pub sy: u_int,
    pub osx: u_int,
    pub osy: u_int,
    pub entry: C2Rust_Unnamed_30,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_30 {
    pub tqe_next: *mut window_pane_resize,
    pub tqe_prev: *mut *mut window_pane_resize,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct layout_geometry {
    pub sx: u_int,
    pub sy: u_int,
    pub xoff: ::core::ffi::c_int,
    pub yoff: ::core::ffi::c_int,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct layout_type(pub ::core::ffi::c_uint);
impl layout_type {
    pub const LAYOUT_LEFTRIGHT: Self = Self(0);
    pub const LAYOUT_TOPBOTTOM: Self = Self(1);
    pub const LAYOUT_WINDOWPANE: Self = Self(2);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_panes {
    pub tqh_first: *mut window_pane,
    pub tqh_last: *mut *mut window_pane,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct winlink_stack {
    pub tqh_first: *mut winlink,
    pub tqh_last: *mut *mut winlink,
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
pub struct C2Rust_Unnamed_33(pub ::core::ffi::c_uint);
impl C2Rust_Unnamed_33 {
    pub const CLIENT_EXIT_RETURN: Self = Self(0);
    pub const CLIENT_EXIT_SHUTDOWN: Self = Self(1);
    pub const CLIENT_EXIT_DETACH: Self = Self(2);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct input_requests {
    pub tqh_first: *mut input_request,
    pub tqh_last: *mut *mut input_request,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct status_line {
    pub timer: event,
    pub screen: screen,
    pub active: *mut screen,
    pub references: ::core::ffi::c_int,
    pub prompt_cx: u_int,
    pub style: grid_cell,
    pub entries: [style_line_entry; 5],
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct tty {
    pub client: *mut client,
    pub start_timer: event,
    pub clipboard_timer: event,
    pub last_requests: time_t,
    pub sx: u_int,
    pub sy: u_int,
    pub xpixel: u_int,
    pub ypixel: u_int,
    pub cx: u_int,
    pub cy: u_int,
    pub cstyle: screen_cursor_style,
    pub ccolour: ::core::ffi::c_int,
    pub oflag: ::core::ffi::c_int,
    pub oox: u_int,
    pub ooy: u_int,
    pub osx: u_int,
    pub osy: u_int,
    pub mode: ::core::ffi::c_int,
    pub fg: ::core::ffi::c_int,
    pub bg: ::core::ffi::c_int,
    pub rlower: u_int,
    pub rupper: u_int,
    pub rleft: u_int,
    pub rright: u_int,
    pub event_in: event,
    pub r#in: *mut evbuffer,
    pub event_out: event,
    pub out: *mut evbuffer,
    pub timer: event,
    pub discarded: size_t,
    pub tio: termios,
    pub r: visible_ranges,
    pub cell: grid_cell,
    pub last_cell: grid_cell,
    pub flags: ::core::ffi::c_int,
    pub term: *mut tty_term,
    pub mouse_last_x: u_int,
    pub mouse_last_y: u_int,
    pub mouse_last_b: u_int,
    pub mouse_drag_flag: ::core::ffi::c_int,
    pub mouse_drag_x: u_int,
    pub mouse_drag_y: u_int,
    pub mouse_scrolling_flag: ::core::ffi::c_int,
    pub mouse_slider_mpos: ::core::ffi::c_int,
    pub mouse_last_pane: ::core::ffi::c_int,
    pub mouse_drag_update: Option<
        unsafe extern "C" fn(*mut client, *mut mouse_event) -> (),
    >,
    pub mouse_drag_release: Option<
        unsafe extern "C" fn(*mut client, *mut mouse_event) -> (),
    >,
    pub key_timer: event,
    pub key_tree: *mut tty_key,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct tty_term {
    pub name: *mut ::core::ffi::c_char,
    pub tty: *mut tty,
    pub applied_features: ::core::ffi::c_int,
    pub acs: [[::core::ffi::c_char; 2]; 256],
    pub codes: *mut tty_code,
    pub flags: ::core::ffi::c_int,
    pub entry: C2Rust_Unnamed_34,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_34 {
    pub le_next: *mut tty_term,
    pub le_prev: *mut *mut tty_term,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct tty_code {
    pub r#type: tty_code_type,
    pub value: C2Rust_Unnamed_35,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed_35 {
    pub string: *mut ::core::ffi::c_char,
    pub number: ::core::ffi::c_int,
    pub flag: ::core::ffi::c_int,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct tty_code_type(pub ::core::ffi::c_uint);
impl tty_code_type {
    pub const TTYCODE_NONE: Self = Self(0);
    pub const TTYCODE_STRING: Self = Self(1);
    pub const TTYCODE_NUMBER: Self = Self(2);
    pub const TTYCODE_FLAG: Self = Self(3);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct tty_code_code(pub ::core::ffi::c_uint);
impl tty_code_code {
    pub const TTYC_ACSC: Self = Self(0);
    pub const TTYC_AM: Self = Self(1);
    pub const TTYC_AX: Self = Self(2);
    pub const TTYC_BCE: Self = Self(3);
    pub const TTYC_BEL: Self = Self(4);
    pub const TTYC_BIDI: Self = Self(5);
    pub const TTYC_BLINK: Self = Self(6);
    pub const TTYC_BOLD: Self = Self(7);
    pub const TTYC_CIVIS: Self = Self(8);
    pub const TTYC_CLEAR: Self = Self(9);
    pub const TTYC_CLMG: Self = Self(10);
    pub const TTYC_CMG: Self = Self(11);
    pub const TTYC_CNORM: Self = Self(12);
    pub const TTYC_COLORS: Self = Self(13);
    pub const TTYC_CR: Self = Self(14);
    pub const TTYC_CS: Self = Self(15);
    pub const TTYC_CSR: Self = Self(16);
    pub const TTYC_CUB: Self = Self(17);
    pub const TTYC_CUB1: Self = Self(18);
    pub const TTYC_CUD: Self = Self(19);
    pub const TTYC_CUD1: Self = Self(20);
    pub const TTYC_CUF: Self = Self(21);
    pub const TTYC_CUF1: Self = Self(22);
    pub const TTYC_CUP: Self = Self(23);
    pub const TTYC_CUU: Self = Self(24);
    pub const TTYC_CUU1: Self = Self(25);
    pub const TTYC_CVVIS: Self = Self(26);
    pub const TTYC_DCH: Self = Self(27);
    pub const TTYC_DCH1: Self = Self(28);
    pub const TTYC_DIM: Self = Self(29);
    pub const TTYC_DL: Self = Self(30);
    pub const TTYC_DL1: Self = Self(31);
    pub const TTYC_DSBP: Self = Self(32);
    pub const TTYC_DSEKS: Self = Self(33);
    pub const TTYC_DSFCS: Self = Self(34);
    pub const TTYC_DSMG: Self = Self(35);
    pub const TTYC_E3: Self = Self(36);
    pub const TTYC_ECH: Self = Self(37);
    pub const TTYC_ED: Self = Self(38);
    pub const TTYC_EL: Self = Self(39);
    pub const TTYC_EL1: Self = Self(40);
    pub const TTYC_ENACS: Self = Self(41);
    pub const TTYC_ENBP: Self = Self(42);
    pub const TTYC_ENEKS: Self = Self(43);
    pub const TTYC_ENFCS: Self = Self(44);
    pub const TTYC_ENMG: Self = Self(45);
    pub const TTYC_FSL: Self = Self(46);
    pub const TTYC_HLS: Self = Self(47);
    pub const TTYC_HOME: Self = Self(48);
    pub const TTYC_HPA: Self = Self(49);
    pub const TTYC_ICH: Self = Self(50);
    pub const TTYC_ICH1: Self = Self(51);
    pub const TTYC_IL: Self = Self(52);
    pub const TTYC_IL1: Self = Self(53);
    pub const TTYC_IND: Self = Self(54);
    pub const TTYC_INDN: Self = Self(55);
    pub const TTYC_INVIS: Self = Self(56);
    pub const TTYC_KCBT: Self = Self(57);
    pub const TTYC_KCUB1: Self = Self(58);
    pub const TTYC_KCUD1: Self = Self(59);
    pub const TTYC_KCUF1: Self = Self(60);
    pub const TTYC_KCUU1: Self = Self(61);
    pub const TTYC_KDC2: Self = Self(62);
    pub const TTYC_KDC3: Self = Self(63);
    pub const TTYC_KDC4: Self = Self(64);
    pub const TTYC_KDC5: Self = Self(65);
    pub const TTYC_KDC6: Self = Self(66);
    pub const TTYC_KDC7: Self = Self(67);
    pub const TTYC_KDCH1: Self = Self(68);
    pub const TTYC_KDN2: Self = Self(69);
    pub const TTYC_KDN3: Self = Self(70);
    pub const TTYC_KDN4: Self = Self(71);
    pub const TTYC_KDN5: Self = Self(72);
    pub const TTYC_KDN6: Self = Self(73);
    pub const TTYC_KDN7: Self = Self(74);
    pub const TTYC_KEND: Self = Self(75);
    pub const TTYC_KEND2: Self = Self(76);
    pub const TTYC_KEND3: Self = Self(77);
    pub const TTYC_KEND4: Self = Self(78);
    pub const TTYC_KEND5: Self = Self(79);
    pub const TTYC_KEND6: Self = Self(80);
    pub const TTYC_KEND7: Self = Self(81);
    pub const TTYC_KF1: Self = Self(82);
    pub const TTYC_KF10: Self = Self(83);
    pub const TTYC_KF11: Self = Self(84);
    pub const TTYC_KF12: Self = Self(85);
    pub const TTYC_KF13: Self = Self(86);
    pub const TTYC_KF14: Self = Self(87);
    pub const TTYC_KF15: Self = Self(88);
    pub const TTYC_KF16: Self = Self(89);
    pub const TTYC_KF17: Self = Self(90);
    pub const TTYC_KF18: Self = Self(91);
    pub const TTYC_KF19: Self = Self(92);
    pub const TTYC_KF2: Self = Self(93);
    pub const TTYC_KF20: Self = Self(94);
    pub const TTYC_KF21: Self = Self(95);
    pub const TTYC_KF22: Self = Self(96);
    pub const TTYC_KF23: Self = Self(97);
    pub const TTYC_KF24: Self = Self(98);
    pub const TTYC_KF25: Self = Self(99);
    pub const TTYC_KF26: Self = Self(100);
    pub const TTYC_KF27: Self = Self(101);
    pub const TTYC_KF28: Self = Self(102);
    pub const TTYC_KF29: Self = Self(103);
    pub const TTYC_KF3: Self = Self(104);
    pub const TTYC_KF30: Self = Self(105);
    pub const TTYC_KF31: Self = Self(106);
    pub const TTYC_KF32: Self = Self(107);
    pub const TTYC_KF33: Self = Self(108);
    pub const TTYC_KF34: Self = Self(109);
    pub const TTYC_KF35: Self = Self(110);
    pub const TTYC_KF36: Self = Self(111);
    pub const TTYC_KF37: Self = Self(112);
    pub const TTYC_KF38: Self = Self(113);
    pub const TTYC_KF39: Self = Self(114);
    pub const TTYC_KF4: Self = Self(115);
    pub const TTYC_KF40: Self = Self(116);
    pub const TTYC_KF41: Self = Self(117);
    pub const TTYC_KF42: Self = Self(118);
    pub const TTYC_KF43: Self = Self(119);
    pub const TTYC_KF44: Self = Self(120);
    pub const TTYC_KF45: Self = Self(121);
    pub const TTYC_KF46: Self = Self(122);
    pub const TTYC_KF47: Self = Self(123);
    pub const TTYC_KF48: Self = Self(124);
    pub const TTYC_KF49: Self = Self(125);
    pub const TTYC_KF5: Self = Self(126);
    pub const TTYC_KF50: Self = Self(127);
    pub const TTYC_KF51: Self = Self(128);
    pub const TTYC_KF52: Self = Self(129);
    pub const TTYC_KF53: Self = Self(130);
    pub const TTYC_KF54: Self = Self(131);
    pub const TTYC_KF55: Self = Self(132);
    pub const TTYC_KF56: Self = Self(133);
    pub const TTYC_KF57: Self = Self(134);
    pub const TTYC_KF58: Self = Self(135);
    pub const TTYC_KF59: Self = Self(136);
    pub const TTYC_KF6: Self = Self(137);
    pub const TTYC_KF60: Self = Self(138);
    pub const TTYC_KF61: Self = Self(139);
    pub const TTYC_KF62: Self = Self(140);
    pub const TTYC_KF63: Self = Self(141);
    pub const TTYC_KF7: Self = Self(142);
    pub const TTYC_KF8: Self = Self(143);
    pub const TTYC_KF9: Self = Self(144);
    pub const TTYC_KHOM2: Self = Self(145);
    pub const TTYC_KHOM3: Self = Self(146);
    pub const TTYC_KHOM4: Self = Self(147);
    pub const TTYC_KHOM5: Self = Self(148);
    pub const TTYC_KHOM6: Self = Self(149);
    pub const TTYC_KHOM7: Self = Self(150);
    pub const TTYC_KHOME: Self = Self(151);
    pub const TTYC_KIC2: Self = Self(152);
    pub const TTYC_KIC3: Self = Self(153);
    pub const TTYC_KIC4: Self = Self(154);
    pub const TTYC_KIC5: Self = Self(155);
    pub const TTYC_KIC6: Self = Self(156);
    pub const TTYC_KIC7: Self = Self(157);
    pub const TTYC_KICH1: Self = Self(158);
    pub const TTYC_KIND: Self = Self(159);
    pub const TTYC_KLFT2: Self = Self(160);
    pub const TTYC_KLFT3: Self = Self(161);
    pub const TTYC_KLFT4: Self = Self(162);
    pub const TTYC_KLFT5: Self = Self(163);
    pub const TTYC_KLFT6: Self = Self(164);
    pub const TTYC_KLFT7: Self = Self(165);
    pub const TTYC_KMOUS: Self = Self(166);
    pub const TTYC_KNP: Self = Self(167);
    pub const TTYC_KNXT2: Self = Self(168);
    pub const TTYC_KNXT3: Self = Self(169);
    pub const TTYC_KNXT4: Self = Self(170);
    pub const TTYC_KNXT5: Self = Self(171);
    pub const TTYC_KNXT6: Self = Self(172);
    pub const TTYC_KNXT7: Self = Self(173);
    pub const TTYC_KPP: Self = Self(174);
    pub const TTYC_KPRV2: Self = Self(175);
    pub const TTYC_KPRV3: Self = Self(176);
    pub const TTYC_KPRV4: Self = Self(177);
    pub const TTYC_KPRV5: Self = Self(178);
    pub const TTYC_KPRV6: Self = Self(179);
    pub const TTYC_KPRV7: Self = Self(180);
    pub const TTYC_KRI: Self = Self(181);
    pub const TTYC_KRIT2: Self = Self(182);
    pub const TTYC_KRIT3: Self = Self(183);
    pub const TTYC_KRIT4: Self = Self(184);
    pub const TTYC_KRIT5: Self = Self(185);
    pub const TTYC_KRIT6: Self = Self(186);
    pub const TTYC_KRIT7: Self = Self(187);
    pub const TTYC_KUP2: Self = Self(188);
    pub const TTYC_KUP3: Self = Self(189);
    pub const TTYC_KUP4: Self = Self(190);
    pub const TTYC_KUP5: Self = Self(191);
    pub const TTYC_KUP6: Self = Self(192);
    pub const TTYC_KUP7: Self = Self(193);
    pub const TTYC_MS: Self = Self(194);
    pub const TTYC_NOBR: Self = Self(195);
    pub const TTYC_OL: Self = Self(196);
    pub const TTYC_OP: Self = Self(197);
    pub const TTYC_RECT: Self = Self(198);
    pub const TTYC_REV: Self = Self(199);
    pub const TTYC_RGB: Self = Self(200);
    pub const TTYC_RI: Self = Self(201);
    pub const TTYC_RIN: Self = Self(202);
    pub const TTYC_RMACS: Self = Self(203);
    pub const TTYC_RMCUP: Self = Self(204);
    pub const TTYC_RMKX: Self = Self(205);
    pub const TTYC_SE: Self = Self(206);
    pub const TTYC_SETAB: Self = Self(207);
    pub const TTYC_SETAF: Self = Self(208);
    pub const TTYC_SETAL: Self = Self(209);
    pub const TTYC_SETRGBB: Self = Self(210);
    pub const TTYC_SETRGBF: Self = Self(211);
    pub const TTYC_SETULC: Self = Self(212);
    pub const TTYC_SETULC1: Self = Self(213);
    pub const TTYC_SGR0: Self = Self(214);
    pub const TTYC_SITM: Self = Self(215);
    pub const TTYC_SMACS: Self = Self(216);
    pub const TTYC_SMCUP: Self = Self(217);
    pub const TTYC_SMKX: Self = Self(218);
    pub const TTYC_SMOL: Self = Self(219);
    pub const TTYC_SMSO: Self = Self(220);
    pub const TTYC_SMUL: Self = Self(221);
    pub const TTYC_SMULX: Self = Self(222);
    pub const TTYC_SMXX: Self = Self(223);
    pub const TTYC_SPB: Self = Self(224);
    pub const TTYC_SXL: Self = Self(225);
    pub const TTYC_SS: Self = Self(226);
    pub const TTYC_SWD: Self = Self(227);
    pub const TTYC_SYNC: Self = Self(228);
    pub const TTYC_TC: Self = Self(229);
    pub const TTYC_TSL: Self = Self(230);
    pub const TTYC_U8: Self = Self(231);
    pub const TTYC_VPA: Self = Self(232);
    pub const TTYC_XT: Self = Self(233);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct environ_entry {
    pub name: *mut ::core::ffi::c_char,
    pub value: *mut ::core::ffi::c_char,
    pub flags: ::core::ffi::c_int,
    pub entry: C2Rust_Unnamed_36,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_36 {
    pub rbe_left: *mut environ_entry,
    pub rbe_right: *mut environ_entry,
    pub rbe_parent: *mut environ_entry,
    pub rbe_color: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct tty_terms {
    pub lh_first: *mut tty_term,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct options_array {
    pub rbh_root: *mut options_array_item,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union options_value {
    pub string: *mut ::core::ffi::c_char,
    pub number: ::core::ffi::c_longlong,
    pub style: style,
    pub array: options_array,
    pub cmdlist: *mut cmd_list,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct tty_term_code_entry {
    pub r#type: tty_code_type,
    pub name: *const ::core::ffi::c_char,
}
pub const INT_MAX: ::core::ffi::c_int = __INT_MAX__;
pub const OK: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const NULL: *mut ::core::ffi::c_void = ::core::ptr::null_mut::<
    ::core::ffi::c_void,
>();
pub const VIS_OCTAL: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const VIS_CSTYLE: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const VIS_TAB: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const VIS_NL: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const TERM_NOAM: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const TERM_DECSLRM: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const TERM_DECFRA: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const TERM_RGBCOLOURS: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const TERM_VT100LIKE: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const TERM_SIXEL: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const TERM_INVALIDMS: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut tty_terms: tty_terms = tty_terms {
    lh_first: ::core::ptr::null_mut::<tty_term>(),
};
static mut tty_term_codes: [tty_term_code_entry; 234] = [
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"acsc\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_FLAG,
        name: b"am\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_FLAG,
        name: b"AX\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_FLAG,
        name: b"bce\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"bel\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"Bidi\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"blink\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"bold\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"civis\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"clear\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"Clmg\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"Cmg\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"cnorm\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_NUMBER,
        name: b"colors\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"Cr\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"Cs\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"csr\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"cub\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"cub1\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"cud\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"cud1\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"cuf\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"cuf1\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"cup\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"cuu\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"cuu1\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"cvvis\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"dch\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"dch1\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"dim\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"dl\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"dl1\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"Dsbp\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"Dseks\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"Dsfcs\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"Dsmg\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"E3\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"ech\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"ed\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"el\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"el1\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"enacs\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"Enbp\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"Eneks\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"Enfcs\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"Enmg\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"fsl\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"Hls\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"home\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"hpa\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"ich\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"ich1\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"il\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"il1\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"ind\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"indn\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"invis\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kcbt\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kcub1\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kcud1\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kcuf1\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kcuu1\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kDC\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kDC3\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kDC4\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kDC5\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kDC6\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kDC7\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kdch1\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kDN\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kDN3\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kDN4\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kDN5\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kDN6\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kDN7\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kend\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kEND\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kEND3\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kEND4\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kEND5\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kEND6\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kEND7\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf1\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf10\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf11\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf12\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf13\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf14\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf15\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf16\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf17\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf18\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf19\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf2\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf20\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf21\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf22\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf23\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf24\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf25\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf26\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf27\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf28\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf29\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf3\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf30\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf31\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf32\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf33\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf34\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf35\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf36\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf37\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf38\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf39\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf4\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf40\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf41\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf42\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf43\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf44\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf45\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf46\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf47\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf48\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf49\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf5\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf50\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf51\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf52\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf53\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf54\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf55\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf56\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf57\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf58\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf59\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf6\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf60\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf61\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf62\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf63\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf7\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf8\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kf9\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kHOM\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kHOM3\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kHOM4\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kHOM5\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kHOM6\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kHOM7\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"khome\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kIC\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kIC3\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kIC4\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kIC5\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kIC6\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kIC7\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kich1\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kind\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kLFT\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kLFT3\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kLFT4\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kLFT5\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kLFT6\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kLFT7\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kmous\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"knp\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kNXT\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kNXT3\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kNXT4\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kNXT5\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kNXT6\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kNXT7\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kpp\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kPRV\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kPRV3\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kPRV4\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kPRV5\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kPRV6\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kPRV7\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kri\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kRIT\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kRIT3\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kRIT4\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kRIT5\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kRIT6\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kRIT7\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kUP\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kUP3\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kUP4\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kUP5\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kUP6\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"kUP7\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"Ms\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"Nobr\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"ol\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"op\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"Rect\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"rev\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_FLAG,
        name: b"RGB\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"ri\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"rin\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"rmacs\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"rmcup\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"rmkx\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"Se\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"setab\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"setaf\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"setal\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"setrgbb\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"setrgbf\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"Setulc\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"Setulc1\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"sgr0\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"sitm\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"smacs\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"smcup\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"smkx\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"Smol\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"smso\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"smul\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"Smulx\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"smxx\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"Spb\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_FLAG,
        name: b"Sxl\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"Ss\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"Swd\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"Sync\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_FLAG,
        name: b"Tc\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"tsl\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_NUMBER,
        name: b"U8\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_STRING,
        name: b"vpa\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_term_code_entry {
        r#type: tty_code_type::TTYCODE_FLAG,
        name: b"XT\0".as_ptr() as *const ::core::ffi::c_char,
    },
];
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_term_ncodes() -> u_int {
    return ::core::mem::size_of::<[tty_term_code_entry; 234]>()
        .wrapping_div(::core::mem::size_of::<tty_term_code_entry>()) as u_int;
}
unsafe extern "C" fn tty_term_strip(
    mut s: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut ptr: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    static mut buf: [::core::ffi::c_char; 8192] = [0; 8192];
    let mut len: size_t = 0;
    if (strchr(s, '$' as ::core::ffi::c_int) as *const ::core::ffi::c_char).is_null() {
        return xstrdup(s);
    }
    len = 0 as size_t;
    ptr = s;
    while *ptr as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        if *ptr as ::core::ffi::c_int == '$' as ::core::ffi::c_int
            && *ptr.offset(1 as ::core::ffi::c_int as isize) as ::core::ffi::c_int
                == '<' as ::core::ffi::c_int
        {
            while *ptr as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
                && *ptr as ::core::ffi::c_int != '>' as ::core::ffi::c_int
            {
                ptr = ptr.offset(1);
            }
            if *ptr as ::core::ffi::c_int == '>' as ::core::ffi::c_int {
                ptr = ptr.offset(1);
            }
            if *ptr as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
                break;
            }
        }
        let c2rust_fresh3 = len;
        len = len.wrapping_add(1);
        buf[c2rust_fresh3] = *ptr;
        if len
            == ::core::mem::size_of::<[::core::ffi::c_char; 8192]>().wrapping_sub(1usize)
        {
            break;
        }
        ptr = ptr.offset(1);
    }
    buf[len] = '\0' as ::core::ffi::c_char;
    return xstrdup(&raw mut buf as *mut ::core::ffi::c_char);
}
unsafe extern "C" fn tty_term_override_next(
    mut s: *const ::core::ffi::c_char,
    mut offset: *mut size_t,
) -> *mut ::core::ffi::c_char {
    static mut value: [::core::ffi::c_char; 8192] = [0; 8192];
    let mut n: size_t = 0 as size_t;
    let mut at: size_t = *offset;
    if *s.offset(at as isize) as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        return ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    while *s.offset(at as isize) as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        if *s.offset(at as isize) as ::core::ffi::c_int == ':' as ::core::ffi::c_int {
            if *s.offset(at.wrapping_add(1 as size_t) as isize) as ::core::ffi::c_int
                != ':' as ::core::ffi::c_int
            {
                break;
            }
            let c2rust_fresh1 = n;
            n = n.wrapping_add(1);
            value[c2rust_fresh1] = ':' as ::core::ffi::c_char;
            at = at.wrapping_add(2 as size_t);
        } else {
            let c2rust_fresh2 = n;
            n = n.wrapping_add(1);
            value[c2rust_fresh2] = *s.offset(at as isize);
            at = at.wrapping_add(1);
        }
        if n
            == ::core::mem::size_of::<[::core::ffi::c_char; 8192]>().wrapping_sub(1usize)
        {
            return ::core::ptr::null_mut::<::core::ffi::c_char>();
        }
    }
    if *s.offset(at as isize) as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        *offset = at.wrapping_add(1 as size_t);
    } else {
        *offset = at;
    }
    value[n] = '\0' as ::core::ffi::c_char;
    return &raw mut value as *mut ::core::ffi::c_char;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_term_apply(
    mut term: *mut tty_term,
    mut capabilities: *const ::core::ffi::c_char,
    mut quiet: ::core::ffi::c_int,
) {
    let mut ent: *const tty_term_code_entry = ::core::ptr::null::<tty_term_code_entry>();
    let mut code: *mut tty_code = ::core::ptr::null_mut::<tty_code>();
    let mut offset: size_t = 0 as size_t;
    let mut cp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut value: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut s: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut errstr: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut name: *const ::core::ffi::c_char = (*term).name;
    let mut i: u_int = 0;
    let mut n: ::core::ffi::c_int = 0;
    let mut remove: ::core::ffi::c_int = 0;
    loop {
        s = tty_term_override_next(capabilities, &raw mut offset);
        if s.is_null() {
            break;
        }
        if *s as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
            continue;
        }
        value = ::core::ptr::null_mut::<::core::ffi::c_char>();
        remove = 0 as ::core::ffi::c_int;
        cp = strchr(s, '=' as ::core::ffi::c_int);
        if !cp.is_null() {
            let c2rust_fresh0 = cp;
            cp = cp.offset(1);
            *c2rust_fresh0 = '\0' as ::core::ffi::c_char;
            value = xstrdup(cp);
            if strunvis(value, cp) == -1 as ::core::ffi::c_int {
                free(value as *mut ::core::ffi::c_void);
                value = xstrdup(cp);
            }
        } else if *s.offset(strlen(s).wrapping_sub(1 as size_t) as isize)
            as ::core::ffi::c_int == '@' as ::core::ffi::c_int
        {
            *s.offset(strlen(s).wrapping_sub(1 as size_t) as isize) = '\0'
                as ::core::ffi::c_char;
            remove = 1 as ::core::ffi::c_int;
        } else {
            value = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
        }
        if quiet == 0 {
            if remove != 0 {
                log_debug(
                    b"%s override: %s@\0".as_ptr() as *const ::core::ffi::c_char,
                    name,
                    s,
                );
            } else if *value as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
                log_debug(
                    b"%s override: %s\0".as_ptr() as *const ::core::ffi::c_char,
                    name,
                    s,
                );
            } else {
                log_debug(
                    b"%s override: %s=%s\0".as_ptr() as *const ::core::ffi::c_char,
                    name,
                    s,
                    value,
                );
            }
        }
        i = 0 as u_int;
        while i < tty_term_ncodes() {
            ent = (&raw const tty_term_codes as *const tty_term_code_entry)
                .offset(i as isize);
            if strcmp(s, (*ent).name) == 0 as ::core::ffi::c_int {
                code = (*term).codes.offset(i as isize) as *mut tty_code;
                if remove != 0 {
                    (*code).r#type = tty_code_type::TTYCODE_NONE;
                } else {
                    match (*ent).r#type {
                        tty_code_type::TTYCODE_STRING => {
                            if (*code).r#type.0 == tty_code_type::TTYCODE_STRING.0 {
                                free((*code).value.string as *mut ::core::ffi::c_void);
                            }
                            (*code).value.string = xstrdup(value);
                            (*code).r#type = (*ent).r#type;
                        }
                        tty_code_type::TTYCODE_NUMBER => {
                            n = strtonum(
                                value,
                                0 as ::core::ffi::c_longlong,
                                INT_MAX as ::core::ffi::c_longlong,
                                &raw mut errstr,
                            ) as ::core::ffi::c_int;
                            if errstr.is_null() {
                                (*code).value.number = n;
                                (*code).r#type = (*ent).r#type;
                            }
                        }
                        tty_code_type::TTYCODE_FLAG => {
                            (*code).value.flag = 1 as ::core::ffi::c_int;
                            (*code).r#type = (*ent).r#type;
                        }
                        tty_code_type::TTYCODE_NONE | _ => {}
                    }
                }
            }
            i = i.wrapping_add(1);
        }
        free(value as *mut ::core::ffi::c_void);
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_term_apply_overrides(mut term: *mut tty_term) {
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut a: *mut options_array_item = ::core::ptr::null_mut::<options_array_item>();
    let mut ov: *mut options_value = ::core::ptr::null_mut::<options_value>();
    let mut s: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut acs: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut offset: size_t = 0;
    let mut first: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    o = options_get_only(
        global_options,
        b"terminal-overrides\0".as_ptr() as *const ::core::ffi::c_char,
    );
    a = options_array_first(o);
    while !a.is_null() {
        ov = options_array_item_value(a);
        s = (*ov).string;
        offset = 0 as size_t;
        first = tty_term_override_next(s, &raw mut offset);
        if !first.is_null()
            && fnmatch(first, (*term).name, 0 as ::core::ffi::c_int)
                == 0 as ::core::ffi::c_int
        {
            tty_term_apply(term, s.offset(offset as isize), 0 as ::core::ffi::c_int);
        }
        a = options_array_next(a);
    }
    log_debug(
        b"SIXEL flag is %d\0".as_ptr() as *const ::core::ffi::c_char,
        ((*term).flags & TERM_SIXEL != 0) as ::core::ffi::c_int,
    );
    if tty_term_has(term, tty_code_code::TTYC_SETRGBF) != 0
        && tty_term_has(term, tty_code_code::TTYC_SETRGBB) != 0
    {
        (*term).flags |= TERM_RGBCOLOURS;
    } else {
        (*term).flags &= !TERM_RGBCOLOURS;
    }
    log_debug(
        b"RGBCOLOURS flag is %d\0".as_ptr() as *const ::core::ffi::c_char,
        ((*term).flags & TERM_RGBCOLOURS != 0) as ::core::ffi::c_int,
    );
    if tty_term_has(term, tty_code_code::TTYC_CMG) != 0
        && tty_term_has(term, tty_code_code::TTYC_CLMG) != 0
    {
        (*term).flags |= TERM_DECSLRM;
    } else {
        (*term).flags &= !TERM_DECSLRM;
    }
    log_debug(
        b"DECSLRM flag is %d\0".as_ptr() as *const ::core::ffi::c_char,
        ((*term).flags & TERM_DECSLRM != 0) as ::core::ffi::c_int,
    );
    if tty_term_has(term, tty_code_code::TTYC_RECT) != 0 {
        (*term).flags |= TERM_DECFRA;
    } else {
        (*term).flags &= !TERM_DECFRA;
    }
    log_debug(
        b"DECFRA flag is %d\0".as_ptr() as *const ::core::ffi::c_char,
        ((*term).flags & TERM_DECFRA != 0) as ::core::ffi::c_int,
    );
    if tty_term_flag(term, tty_code_code::TTYC_AM) == 0 {
        (*term).flags |= TERM_NOAM;
    } else {
        (*term).flags &= !TERM_NOAM;
    }
    log_debug(
        b"NOAM flag is %d\0".as_ptr() as *const ::core::ffi::c_char,
        ((*term).flags & TERM_NOAM != 0) as ::core::ffi::c_int,
    );
    memset(
        &raw mut (*term).acs as *mut [::core::ffi::c_char; 2]
            as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<[[::core::ffi::c_char; 2]; 256]>(),
    );
    if tty_term_has(term, tty_code_code::TTYC_ACSC) != 0 {
        acs = tty_term_string(term, tty_code_code::TTYC_ACSC);
    } else {
        acs = b"a#j+k+l+m+n+o-p-q-r-s-t+u+v+w+x|y<z>~.\0".as_ptr()
            as *const ::core::ffi::c_char;
    }
    while *acs.offset(0isize) as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
        && *acs.offset(1isize) as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
    {
        (*term).acs[*acs.offset(0isize) as u_char as usize][0usize] = *acs
            .offset(1isize);
        acs = acs.offset(2 as ::core::ffi::c_int as isize);
    }
    tty_term_validate(term);
}
unsafe extern "C" fn tty_term_validate(mut term: *mut tty_term) {
    let mut code: *mut tty_code = (*term)
        .codes
        .offset(tty_code_code::TTYC_MS.0 as ::core::ffi::c_int as isize);
    if (*code).r#type.0 != tty_code_type::TTYCODE_STRING.0 {
        return;
    }
    if *tty_term_string_ss(
        term,
        tty_code_code::TTYC_MS,
        b"c\0".as_ptr() as *const ::core::ffi::c_char,
        b"?\0".as_ptr() as *const ::core::ffi::c_char,
    ) as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
    {
        (*term).flags &= !TERM_INVALIDMS;
        return;
    }
    log_debug(
        b"removing invalid Ms capability\0".as_ptr() as *const ::core::ffi::c_char,
    );
    (*term).flags |= TERM_INVALIDMS;
    free((*code).value.string as *mut ::core::ffi::c_void);
    (*code).r#type = tty_code_type::TTYCODE_NONE;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_term_create(
    mut tty: *mut tty,
    mut name: *mut ::core::ffi::c_char,
    mut caps: *mut *mut ::core::ffi::c_char,
    mut ncaps: u_int,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> *mut tty_term {
    let mut c: *mut client = (*tty).client;
    let mut term: *mut tty_term = ::core::ptr::null_mut::<tty_term>();
    let mut ent: *const tty_term_code_entry = ::core::ptr::null::<tty_term_code_entry>();
    let mut code: *mut tty_code = ::core::ptr::null_mut::<tty_code>();
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut a: *mut options_array_item = ::core::ptr::null_mut::<options_array_item>();
    let mut ov: *mut options_value = ::core::ptr::null_mut::<options_value>();
    let mut i: u_int = 0;
    let mut j: u_int = 0;
    let mut s: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut value: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut errstr: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut offset: size_t = 0;
    let mut namelen: size_t = 0;
    let mut first: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut n: ::core::ffi::c_int = 0;
    let mut envent: *mut environ_entry = ::core::ptr::null_mut::<environ_entry>();
    log_debug(b"adding term %s\0".as_ptr() as *const ::core::ffi::c_char, name);
    term = xcalloc(1 as size_t, ::core::mem::size_of::<tty_term>()) as *mut tty_term;
    (*term).tty = tty as *mut tty;
    (*term).name = xstrdup(name);
    (*term).codes = xcalloc(
        tty_term_ncodes() as size_t,
        ::core::mem::size_of::<tty_code>(),
    ) as *mut tty_code;
    (*term).entry.le_next = tty_terms.lh_first;
    if !(*term).entry.le_next.is_null() {
        (*tty_terms.lh_first).entry.le_prev = &raw mut (*term).entry.le_next;
    }
    tty_terms.lh_first = term;
    (*term).entry.le_prev = &raw mut tty_terms.lh_first;
    i = 0 as u_int;
    while i < ncaps {
        namelen = strcspn(
            *caps.offset(i as isize),
            b"=\0".as_ptr() as *const ::core::ffi::c_char,
        ) as size_t;
        if namelen != 0 as size_t {
            value = (*caps.offset(i as isize))
                .offset(namelen as isize)
                .offset(1 as ::core::ffi::c_int as isize);
            j = 0 as u_int;
            while j < tty_term_ncodes() {
                ent = (&raw const tty_term_codes as *const tty_term_code_entry)
                    .offset(j as isize);
                if strncmp((*ent).name, *caps.offset(i as isize), namelen)
                    == 0 as ::core::ffi::c_int
                {
                    if *(*ent).name.offset(namelen as isize) as ::core::ffi::c_int
                        == '\0' as ::core::ffi::c_int
                    {
                        code = (*term).codes.offset(j as isize) as *mut tty_code;
                        (*code).r#type = tty_code_type::TTYCODE_NONE;
                        match (*ent).r#type {
                            tty_code_type::TTYCODE_STRING => {
                                (*code).r#type = tty_code_type::TTYCODE_STRING;
                                (*code).value.string = tty_term_strip(value);
                            }
                            tty_code_type::TTYCODE_NUMBER => {
                                n = strtonum(
                                    value,
                                    0 as ::core::ffi::c_longlong,
                                    INT_MAX as ::core::ffi::c_longlong,
                                    &raw mut errstr,
                                ) as ::core::ffi::c_int;
                                if !errstr.is_null() {
                                    log_debug(
                                        b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
                                        (*ent).name,
                                        errstr,
                                    );
                                } else {
                                    (*code).r#type = tty_code_type::TTYCODE_NUMBER;
                                    (*code).value.number = n;
                                }
                            }
                            tty_code_type::TTYCODE_FLAG => {
                                (*code).r#type = tty_code_type::TTYCODE_FLAG;
                                (*code).value.flag = (*value as ::core::ffi::c_int
                                    == '1' as ::core::ffi::c_int) as ::core::ffi::c_int;
                            }
                            tty_code_type::TTYCODE_NONE | _ => {}
                        }
                    }
                }
                j = j.wrapping_add(1);
            }
        }
        i = i.wrapping_add(1);
    }
    o = options_get_only(
        global_options,
        b"terminal-features\0".as_ptr() as *const ::core::ffi::c_char,
    );
    a = options_array_first(o);
    while !a.is_null() {
        ov = options_array_item_value(a);
        s = (*ov).string;
        offset = 0 as size_t;
        first = tty_term_override_next(s, &raw mut offset);
        if !first.is_null()
            && fnmatch(first, (*term).name, 0 as ::core::ffi::c_int)
                == 0 as ::core::ffi::c_int
        {
            tty_parse_client_features(
                c,
                s.offset(offset as isize),
                b":\0".as_ptr() as *const ::core::ffi::c_char,
            );
        }
        a = options_array_next(a);
    }
    del_curterm(cur_term);
    envent = environ_find(
        (*c).environ,
        b"COLORTERM\0".as_ptr() as *const ::core::ffi::c_char,
    );
    if !envent.is_null() {
        log_debug(
            b"%s COLORTERM=%s\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
            (*envent).value,
        );
        if strcasecmp(
            (*envent).value,
            b"truecolor\0".as_ptr() as *const ::core::ffi::c_char,
        ) == 0 as ::core::ffi::c_int
            || strcasecmp(
                (*envent).value,
                b"24bit\0".as_ptr() as *const ::core::ffi::c_char,
            ) == 0 as ::core::ffi::c_int
        {
            tty_parse_client_features(
                c,
                b"RGB\0".as_ptr() as *const ::core::ffi::c_char,
                b",\0".as_ptr() as *const ::core::ffi::c_char,
            );
        } else if !strstr(
                (*envent).value,
                b"256\0".as_ptr() as *const ::core::ffi::c_char,
            )
            .is_null()
        {
            tty_parse_client_features(
                c,
                b"256\0".as_ptr() as *const ::core::ffi::c_char,
                b",\0".as_ptr() as *const ::core::ffi::c_char,
            );
        }
    }
    tty_term_apply_overrides(term);
    if tty_term_has(term, tty_code_code::TTYC_CLEAR) == 0 {
        xasprintf(
            cause,
            b"terminal does not support clear\0".as_ptr() as *const ::core::ffi::c_char,
        );
    } else if tty_term_has(term, tty_code_code::TTYC_CUP) == 0 {
        xasprintf(
            cause,
            b"terminal does not support cup\0".as_ptr() as *const ::core::ffi::c_char,
        );
    } else {
        s = tty_term_string(term, tty_code_code::TTYC_CLEAR);
        if tty_term_flag(term, tty_code_code::TTYC_XT) != 0
            || strncmp(s, b"\x1B[\0".as_ptr() as *const ::core::ffi::c_char, 2 as size_t)
                == 0 as ::core::ffi::c_int
        {
            (*term).flags |= TERM_VT100LIKE;
            tty_parse_client_features(
                c,
                b"bpaste,focus,title\0".as_ptr() as *const ::core::ffi::c_char,
                b",\0".as_ptr() as *const ::core::ffi::c_char,
            );
        }
        if (tty_term_flag(term, tty_code_code::TTYC_TC) != 0
            || tty_term_has(term, tty_code_code::TTYC_RGB) != 0)
            && (tty_term_has(term, tty_code_code::TTYC_SETRGBF) == 0
                || tty_term_has(term, tty_code_code::TTYC_SETRGBB) == 0)
        {
            tty_parse_client_features(
                c,
                b"RGB\0".as_ptr() as *const ::core::ffi::c_char,
                b",\0".as_ptr() as *const ::core::ffi::c_char,
            );
        }
        if tty_apply_features(term) != 0 {
            tty_term_apply_overrides(term);
        }
        i = 0 as u_int;
        while i < tty_term_ncodes() {
            log_debug(
                b"%s%s\0".as_ptr() as *const ::core::ffi::c_char,
                name,
                tty_term_describe(term, tty_code_code(i)),
            );
            i = i.wrapping_add(1);
        }
        return term;
    }
    tty_term_free(term);
    return ::core::ptr::null_mut::<tty_term>();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_term_free(mut term: *mut tty_term) {
    let mut i: u_int = 0;
    log_debug(
        b"removing term %s\0".as_ptr() as *const ::core::ffi::c_char,
        (*term).name,
    );
    i = 0 as u_int;
    while i < tty_term_ncodes() {
        if (*(*term).codes.offset(i as isize)).r#type.0
            == tty_code_type::TTYCODE_STRING.0
        {
            free(
                (*(*term).codes.offset(i as isize)).value.string
                    as *mut ::core::ffi::c_void,
            );
        }
        i = i.wrapping_add(1);
    }
    free((*term).codes as *mut ::core::ffi::c_void);
    if !(*term).entry.le_next.is_null() {
        (*(*term).entry.le_next).entry.le_prev = (*term).entry.le_prev;
    }
    *(*term).entry.le_prev = (*term).entry.le_next;
    free((*term).name as *mut ::core::ffi::c_void);
    free(term as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_term_read_list(
    mut name: *const ::core::ffi::c_char,
    mut fd: ::core::ffi::c_int,
    mut caps: *mut *mut *mut ::core::ffi::c_char,
    mut ncaps: *mut u_int,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut ent: *const tty_term_code_entry = ::core::ptr::null::<tty_term_code_entry>();
    let mut error: ::core::ffi::c_int = 0;
    let mut n: ::core::ffi::c_int = 0;
    let mut i: u_int = 0;
    let mut s: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut tmp: [::core::ffi::c_char; 11] = [0; 11];
    if setupterm(name as *mut ::core::ffi::c_char, fd, &raw mut error) != OK {
        match error {
            1 => {
                xasprintf(
                    cause,
                    b"can't use hardcopy terminal: %s\0".as_ptr()
                        as *const ::core::ffi::c_char,
                    name,
                );
            }
            0 => {
                xasprintf(
                    cause,
                    b"missing or unsuitable terminal: %s\0".as_ptr()
                        as *const ::core::ffi::c_char,
                    name,
                );
            }
            -1 => {
                xasprintf(
                    cause,
                    b"can't find terminfo database\0".as_ptr()
                        as *const ::core::ffi::c_char,
                );
            }
            _ => {
                xasprintf(
                    cause,
                    b"unknown error\0".as_ptr() as *const ::core::ffi::c_char,
                );
            }
        }
        return -1 as ::core::ffi::c_int;
    }
    *ncaps = 0 as u_int;
    *caps = ::core::ptr::null_mut::<*mut ::core::ffi::c_char>();
    i = 0 as u_int;
    while i < tty_term_ncodes() {
        ent = (&raw const tty_term_codes as *const tty_term_code_entry)
            .offset(i as isize);
        's_64: {
            match (*ent).r#type {
                tty_code_type::TTYCODE_NONE => {
                    break 's_64;
                }
                tty_code_type::TTYCODE_STRING => {
                    s = tigetstr((*ent).name as *mut ::core::ffi::c_char);
                    if s.is_null()
                        || s
                            == ::core::ptr::with_exposed_provenance_mut::<
                                ::core::ffi::c_char,
                            >(-1 as ::core::ffi::c_int as usize)
                                as *const ::core::ffi::c_char
                    {
                        break 's_64;
                    }
                }
                tty_code_type::TTYCODE_NUMBER => {
                    n = tigetnum((*ent).name as *mut ::core::ffi::c_char);
                    if n == -1 as ::core::ffi::c_int || n == -2 as ::core::ffi::c_int {
                        break 's_64;
                    } else {
                        xsnprintf(
                            &raw mut tmp as *mut ::core::ffi::c_char,
                            ::core::mem::size_of::<[::core::ffi::c_char; 11]>(),
                            b"%d\0".as_ptr() as *const ::core::ffi::c_char,
                            n,
                        );
                        s = &raw mut tmp as *mut ::core::ffi::c_char;
                    }
                }
                tty_code_type::TTYCODE_FLAG => {
                    n = tigetflag((*ent).name as *mut ::core::ffi::c_char);
                    if n == -1 as ::core::ffi::c_int {
                        break 's_64;
                    } else if n != 0 {
                        s = b"1\0".as_ptr() as *const ::core::ffi::c_char;
                    } else {
                        s = b"0\0".as_ptr() as *const ::core::ffi::c_char;
                    }
                }
                _ => {
                    fatalx(
                        b"unknown capability type\0".as_ptr()
                            as *const ::core::ffi::c_char,
                    );
                }
            }
            *caps = xreallocarray(
                *caps as *mut ::core::ffi::c_void,
                (*ncaps).wrapping_add(1 as u_int) as size_t,
                ::core::mem::size_of::<*mut ::core::ffi::c_char>(),
            ) as *mut *mut ::core::ffi::c_char;
            xasprintf(
                (*caps).offset(*ncaps as isize),
                b"%s=%s\0".as_ptr() as *const ::core::ffi::c_char,
                (*ent).name,
                s,
            );
            *ncaps = (*ncaps).wrapping_add(1);
        }
        i = i.wrapping_add(1);
    }
    del_curterm(cur_term);
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_term_free_list(
    mut caps: *mut *mut ::core::ffi::c_char,
    mut ncaps: u_int,
) {
    let mut i: u_int = 0;
    i = 0 as u_int;
    while i < ncaps {
        free(*caps.offset(i as isize) as *mut ::core::ffi::c_void);
        i = i.wrapping_add(1);
    }
    free(caps as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_term_has(
    mut term: *mut tty_term,
    mut code: tty_code_code,
) -> ::core::ffi::c_int {
    return ((*(*term).codes.offset(code.0 as isize)).r#type.0
        != tty_code_type::TTYCODE_NONE.0) as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_term_has_name(
    mut term: *mut tty_term,
    mut name: *const ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut i: u_int = 0;
    i = 0 as u_int;
    while i < tty_term_ncodes() {
        if strcmp(tty_term_codes[i as usize].name, name) == 0 as ::core::ffi::c_int {
            return tty_term_has(term, tty_code_code(i));
        }
        i = i.wrapping_add(1);
    }
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_term_string(
    mut term: *mut tty_term,
    mut code: tty_code_code,
) -> *const ::core::ffi::c_char {
    if tty_term_has(term, code) == 0 {
        return b"\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if (*(*term).codes.offset(code.0 as isize)).r#type.0
        != tty_code_type::TTYCODE_STRING.0
    {
        fatalx(b"not a string: %d\0".as_ptr() as *const ::core::ffi::c_char, code.0);
    }
    return (*(*term).codes.offset(code.0 as isize)).value.string;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_term_string_i(
    mut term: *mut tty_term,
    mut code: tty_code_code,
    mut a: ::core::ffi::c_int,
) -> *const ::core::ffi::c_char {
    let mut x: *const ::core::ffi::c_char = tty_term_string(term, code);
    let mut s: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    s = tiparm_s(1 as ::core::ffi::c_int, 0 as ::core::ffi::c_int, x, a);
    if s.is_null() {
        log_debug(
            b"could not expand %s\0".as_ptr() as *const ::core::ffi::c_char,
            tty_term_codes[code.0 as usize].name,
        );
        return b"\0".as_ptr() as *const ::core::ffi::c_char;
    }
    return s;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_term_string_ii(
    mut term: *mut tty_term,
    mut code: tty_code_code,
    mut a: ::core::ffi::c_int,
    mut b: ::core::ffi::c_int,
) -> *const ::core::ffi::c_char {
    let mut x: *const ::core::ffi::c_char = tty_term_string(term, code);
    let mut s: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    s = tiparm_s(2 as ::core::ffi::c_int, 0 as ::core::ffi::c_int, x, a, b);
    if s.is_null() {
        log_debug(
            b"could not expand %s\0".as_ptr() as *const ::core::ffi::c_char,
            tty_term_codes[code.0 as usize].name,
        );
        return b"\0".as_ptr() as *const ::core::ffi::c_char;
    }
    return s;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_term_string_iii(
    mut term: *mut tty_term,
    mut code: tty_code_code,
    mut a: ::core::ffi::c_int,
    mut b: ::core::ffi::c_int,
    mut c: ::core::ffi::c_int,
) -> *const ::core::ffi::c_char {
    let mut x: *const ::core::ffi::c_char = tty_term_string(term, code);
    let mut s: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    s = tiparm_s(3 as ::core::ffi::c_int, 0 as ::core::ffi::c_int, x, a, b, c);
    if s.is_null() {
        log_debug(
            b"could not expand %s\0".as_ptr() as *const ::core::ffi::c_char,
            tty_term_codes[code.0 as usize].name,
        );
        return b"\0".as_ptr() as *const ::core::ffi::c_char;
    }
    return s;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_term_string_s(
    mut term: *mut tty_term,
    mut code: tty_code_code,
    mut a: *const ::core::ffi::c_char,
) -> *const ::core::ffi::c_char {
    let mut x: *const ::core::ffi::c_char = tty_term_string(term, code);
    let mut s: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    s = tiparm_s(1 as ::core::ffi::c_int, 1 as ::core::ffi::c_int, x, a);
    if s.is_null() {
        log_debug(
            b"could not expand %s\0".as_ptr() as *const ::core::ffi::c_char,
            tty_term_codes[code.0 as usize].name,
        );
        return b"\0".as_ptr() as *const ::core::ffi::c_char;
    }
    return s;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_term_string_ss(
    mut term: *mut tty_term,
    mut code: tty_code_code,
    mut a: *const ::core::ffi::c_char,
    mut b: *const ::core::ffi::c_char,
) -> *const ::core::ffi::c_char {
    let mut x: *const ::core::ffi::c_char = tty_term_string(term, code);
    let mut s: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    s = tiparm_s(2 as ::core::ffi::c_int, 3 as ::core::ffi::c_int, x, a, b);
    if s.is_null() {
        log_debug(
            b"could not expand %s\0".as_ptr() as *const ::core::ffi::c_char,
            tty_term_codes[code.0 as usize].name,
        );
        return b"\0".as_ptr() as *const ::core::ffi::c_char;
    }
    return s;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_term_number(
    mut term: *mut tty_term,
    mut code: tty_code_code,
) -> ::core::ffi::c_int {
    if tty_term_has(term, code) == 0 {
        return 0 as ::core::ffi::c_int;
    }
    if (*(*term).codes.offset(code.0 as isize)).r#type.0
        != tty_code_type::TTYCODE_NUMBER.0
    {
        fatalx(b"not a number: %d\0".as_ptr() as *const ::core::ffi::c_char, code.0);
    }
    return (*(*term).codes.offset(code.0 as isize)).value.number;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_term_flag(
    mut term: *mut tty_term,
    mut code: tty_code_code,
) -> ::core::ffi::c_int {
    if tty_term_has(term, code) == 0 {
        return 0 as ::core::ffi::c_int;
    }
    if (*(*term).codes.offset(code.0 as isize)).r#type.0 != tty_code_type::TTYCODE_FLAG.0
    {
        fatalx(b"not a flag: %d\0".as_ptr() as *const ::core::ffi::c_char, code.0);
    }
    return (*(*term).codes.offset(code.0 as isize)).value.flag;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_term_describe(
    mut term: *mut tty_term,
    mut code: tty_code_code,
) -> *const ::core::ffi::c_char {
    static mut s: [::core::ffi::c_char; 256] = [0; 256];
    let mut out: [::core::ffi::c_char; 128] = [0; 128];
    match (*(*term).codes.offset(code.0 as isize)).r#type {
        tty_code_type::TTYCODE_NONE => {
            xsnprintf(
                &raw mut s as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
                b"%4u: %s: [missing]\0".as_ptr() as *const ::core::ffi::c_char,
                code.0,
                tty_term_codes[code.0 as usize].name,
            );
        }
        tty_code_type::TTYCODE_STRING => {
            strnvis(
                &raw mut out as *mut ::core::ffi::c_char,
                (*(*term).codes.offset(code.0 as isize)).value.string,
                ::core::mem::size_of::<[::core::ffi::c_char; 128]>(),
                VIS_OCTAL | VIS_CSTYLE | VIS_TAB | VIS_NL,
            );
            xsnprintf(
                &raw mut s as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
                b"%4u: %s: (string) %s\0".as_ptr() as *const ::core::ffi::c_char,
                code.0,
                tty_term_codes[code.0 as usize].name,
                &raw mut out as *mut ::core::ffi::c_char,
            );
        }
        tty_code_type::TTYCODE_NUMBER => {
            xsnprintf(
                &raw mut s as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
                b"%4u: %s: (number) %d\0".as_ptr() as *const ::core::ffi::c_char,
                code.0,
                tty_term_codes[code.0 as usize].name,
                (*(*term).codes.offset(code.0 as isize)).value.number,
            );
        }
        tty_code_type::TTYCODE_FLAG => {
            xsnprintf(
                &raw mut s as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
                b"%4u: %s: (flag) %s\0".as_ptr() as *const ::core::ffi::c_char,
                code.0,
                tty_term_codes[code.0 as usize].name,
                if (*(*term).codes.offset(code.0 as isize)).value.flag != 0 {
                    b"true\0".as_ptr() as *const ::core::ffi::c_char
                } else {
                    b"false\0".as_ptr() as *const ::core::ffi::c_char
                },
            );
        }
        _ => {}
    }
    return &raw mut s as *mut ::core::ffi::c_char;
}
pub const __INT_MAX__: ::core::ffi::c_int = 2147483647 as ::core::ffi::c_int;
