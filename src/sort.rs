unsafe extern "C" {
    pub type event_base;
    pub type evbuffer;
    pub type bufferevent_ops;
    pub type args;
    pub type tmuxpeer;
    pub type hyperlinks;
    pub type screen_write_cline;
    pub type screen_sel;
    pub type screen_titles;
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
    pub type tty_code;
    pub type format_job_tree;
    pub type control_state;
    pub type cmdq_list;
    unsafe fn qsort(
        __base: *mut ::core::ffi::c_void,
        __nmemb: size_t,
        __size: size_t,
        __compar: __compar_fn_t,
    );
    unsafe fn strcmp(
        __s1: *const ::core::ffi::c_char,
        __s2: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
    unsafe fn strcasecmp(
        __s1: *const ::core::ffi::c_char,
        __s2: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
    unsafe fn xreallocarray(
        _: *mut ::core::ffi::c_void,
        _: size_t,
        _: size_t,
    ) -> *mut ::core::ffi::c_void;
    unsafe fn paste_walk(_: *mut paste_buffer) -> *mut paste_buffer;
    unsafe fn key_bindings_first_table() -> *mut key_table;
    unsafe fn key_bindings_next_table(_: *mut key_table) -> *mut key_table;
    unsafe fn key_bindings_first(_: *mut key_table) -> *mut key_binding;
    unsafe fn key_bindings_next(
        _: *mut key_table,
        _: *mut key_binding,
    ) -> *mut key_binding;
    static mut clients: clients;
    unsafe fn winlinks_RB_NEXT(_: *mut winlink) -> *mut winlink;
    unsafe fn winlinks_RB_MINMAX(
        _: *mut winlinks,
        _: ::core::ffi::c_int,
    ) -> *mut winlink;
    unsafe fn window_pane_index(
        _: *mut window_pane,
        _: *mut u_int,
    ) -> ::core::ffi::c_int;
    unsafe fn window_pane_zindex(
        _: *mut window_pane,
        _: *mut u_int,
    ) -> ::core::ffi::c_int;
    static mut sessions: sessions;
    unsafe fn sessions_RB_MINMAX(
        _: *mut sessions,
        _: ::core::ffi::c_int,
    ) -> *mut session;
    unsafe fn sessions_RB_NEXT(_: *mut session) -> *mut session;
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
pub type __compar_fn_t = Option<
    unsafe extern "C" fn(
        *const ::core::ffi::c_void,
        *const ::core::ffi::c_void,
    ) -> ::core::ffi::c_int,
>;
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
    pub c2rust_unnamed: C2Rust_Unnamed_0,
    pub c2rust_unnamed_0: C2Rust_Unnamed,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed {
    pub __ospeed: speed_t,
    pub c_ospeed: speed_t,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed_0 {
    pub __ispeed: speed_t,
    pub c_ispeed: speed_t,
}
pub type uint8_t = u8;
pub type uint64_t = u64;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct event {
    pub ev_evcallback: event_callback,
    pub ev_timeout_pos: C2Rust_Unnamed_6,
    pub ev_fd: ::core::ffi::c_int,
    pub ev_base: *mut event_base,
    pub ev_: C2Rust_Unnamed_1,
    pub ev_events: ::core::ffi::c_short,
    pub ev_res: ::core::ffi::c_short,
    pub ev_timeout: timeval,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed_1 {
    pub ev_io: C2Rust_Unnamed_4,
    pub ev_signal: C2Rust_Unnamed_2,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_2 {
    pub ev_signal_next: C2Rust_Unnamed_3,
    pub ev_ncalls: ::core::ffi::c_short,
    pub ev_pncalls: *mut ::core::ffi::c_short,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_3 {
    pub le_next: *mut event,
    pub le_prev: *mut *mut event,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_4 {
    pub ev_io_next: C2Rust_Unnamed_5,
    pub ev_timeout: timeval,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_5 {
    pub le_next: *mut event,
    pub le_prev: *mut *mut event,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed_6 {
    pub ev_next_with_common_timeout: C2Rust_Unnamed_7,
    pub min_heap_idx: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_7 {
    pub tqe_next: *mut event,
    pub tqe_prev: *mut *mut event,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct event_callback {
    pub evcb_active_next: C2Rust_Unnamed_9,
    pub evcb_flags: ::core::ffi::c_short,
    pub evcb_pri: uint8_t,
    pub evcb_closure: uint8_t,
    pub evcb_cb_union: C2Rust_Unnamed_8,
    pub evcb_arg: *mut ::core::ffi::c_void,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed_8 {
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
pub struct C2Rust_Unnamed_9 {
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
pub type bitstr_t = ::core::ffi::c_uchar;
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
    pub entry: C2Rust_Unnamed_10,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_10 {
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
    pub entry: C2Rust_Unnamed_11,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_11 {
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
    pub c2rust_unnamed: C2Rust_Unnamed_12,
    pub flags: u_char,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed_12 {
    pub offset: u_int,
    pub data: C2Rust_Unnamed_13,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_13 {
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
pub struct sessions {
    pub rbh_root: *mut session,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct clients {
    pub tqh_first: *mut client,
    pub tqh_last: *mut *mut client,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct paste_buffer {
    pub data: *mut ::core::ffi::c_char,
    pub size: size_t,
    pub name: *mut ::core::ffi::c_char,
    pub created: time_t,
    pub automatic: ::core::ffi::c_int,
    pub order: u_int,
    pub name_entry: C2Rust_Unnamed_36,
    pub time_entry: C2Rust_Unnamed_35,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_35 {
    pub rbe_left: *mut paste_buffer,
    pub rbe_right: *mut paste_buffer,
    pub rbe_parent: *mut paste_buffer,
    pub rbe_color: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_36 {
    pub rbe_left: *mut paste_buffer,
    pub rbe_right: *mut paste_buffer,
    pub rbe_parent: *mut paste_buffer,
    pub rbe_color: ::core::ffi::c_int,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct sort_order(pub ::core::ffi::c_uint);
impl sort_order {
    pub const SORT_ACTIVITY: Self = Self(0);
    pub const SORT_CREATION: Self = Self(1);
    pub const SORT_INDEX: Self = Self(2);
    pub const SORT_MODIFIER: Self = Self(3);
    pub const SORT_NAME: Self = Self(4);
    pub const SORT_ORDER: Self = Self(5);
    pub const SORT_SIZE: Self = Self(6);
    pub const SORT_Z: Self = Self(7);
    pub const SORT_END: Self = Self(8);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct sort_criteria {
    pub order: sort_order,
    pub reversed: ::core::ffi::c_int,
    pub order_seq: *mut sort_order,
}
pub const NULL: *mut ::core::ffi::c_void = ::core::ptr::null_mut::<
    ::core::ffi::c_void,
>();
pub const RB_NEGINF: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
pub const KEYC_MASK_MODIFIERS: ::core::ffi::c_ulonglong = 0xff0000000000
    as ::core::ffi::c_ulonglong;
pub const CLIENT_EXIT: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const CLIENT_SUSPENDED: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const CLIENT_ATTACHED: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const CLIENT_DEAD: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
pub const CLIENT_UNATTACHEDFLAGS: ::core::ffi::c_int = CLIENT_DEAD | CLIENT_SUSPENDED
    | CLIENT_EXIT;
static mut sort_criteria: *mut sort_criteria = ::core::ptr::null_mut::<sort_criteria>();
unsafe extern "C" fn sort_qsort(
    mut l: *mut ::core::ffi::c_void,
    mut len: u_int,
    mut size: u_int,
    mut cmp: Option<
        unsafe extern "C" fn(
            *const ::core::ffi::c_void,
            *const ::core::ffi::c_void,
        ) -> ::core::ffi::c_int,
    >,
    mut sort_crit: *mut sort_criteria,
) {
    let mut i: u_int = 0;
    let mut tmp: *mut ::core::ffi::c_void = ::core::ptr::null_mut::<
        ::core::ffi::c_void,
    >();
    let mut ll: *mut *mut ::core::ffi::c_void = ::core::ptr::null_mut::<
        *mut ::core::ffi::c_void,
    >();
    if len < 2 as u_int || (*sort_crit).order.0 == sort_order::SORT_END.0 {
        return;
    }
    if (*sort_crit).order.0 == sort_order::SORT_ORDER.0 {
        if (*sort_crit).reversed != 0 {
            ll = l as *mut *mut ::core::ffi::c_void;
            i = 0 as u_int;
            while i < len.wrapping_div(2 as u_int) {
                tmp = *ll.offset(i as isize);
                *ll.offset(i as isize) = *ll
                    .offset(len.wrapping_sub(1 as u_int).wrapping_sub(i) as isize);
                *ll.offset(len.wrapping_sub(1 as u_int).wrapping_sub(i) as isize) = tmp;
                i = i.wrapping_add(1);
            }
        }
    } else {
        sort_criteria = sort_crit;
        qsort(l, len as size_t, size as size_t, cmp);
    };
}
unsafe extern "C" fn sort_buffer_cmp(
    mut a0: *const ::core::ffi::c_void,
    mut b0: *const ::core::ffi::c_void,
) -> ::core::ffi::c_int {
    let mut sort_crit: *mut sort_criteria = sort_criteria;
    let mut a: *const *const paste_buffer = a0 as *const *const paste_buffer;
    let mut b: *const *const paste_buffer = b0 as *const *const paste_buffer;
    let mut pa: *const paste_buffer = *a;
    let mut pb: *const paste_buffer = *b;
    let mut result: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    match (*sort_crit).order {
        sort_order::SORT_NAME => {
            result = strcmp((*pa).name, (*pb).name);
        }
        sort_order::SORT_CREATION => {
            if (*pa).order > (*pb).order {
                result = -1 as ::core::ffi::c_int;
            } else if (*pa).order < (*pb).order {
                result = 1 as ::core::ffi::c_int;
            } else {
                result = 0 as ::core::ffi::c_int;
            }
        }
        sort_order::SORT_SIZE => {
            result = (*pa).size.wrapping_sub((*pb).size) as ::core::ffi::c_int;
        }
        sort_order::SORT_ACTIVITY
        | sort_order::SORT_INDEX
        | sort_order::SORT_MODIFIER
        | sort_order::SORT_ORDER
        | sort_order::SORT_Z
        | sort_order::SORT_END
        | _ => {}
    }
    if result == 0 as ::core::ffi::c_int {
        result = strcmp((*pa).name, (*pb).name);
    }
    if (*sort_crit).reversed != 0 {
        result = -result;
    }
    return result;
}
unsafe extern "C" fn sort_client_cmp(
    mut a0: *const ::core::ffi::c_void,
    mut b0: *const ::core::ffi::c_void,
) -> ::core::ffi::c_int {
    let mut sort_crit: *mut sort_criteria = sort_criteria;
    let mut a: *const *const client = a0 as *const *const client;
    let mut b: *const *const client = b0 as *const *const client;
    let mut ca: *const client = *a;
    let mut cb: *const client = *b;
    let mut result: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    match (*sort_crit).order {
        sort_order::SORT_NAME => {
            result = strcmp((*ca).name, (*cb).name);
        }
        sort_order::SORT_SIZE => {
            result = (*ca).tty.sx.wrapping_sub((*cb).tty.sx) as ::core::ffi::c_int;
            if result == 0 as ::core::ffi::c_int {
                result = (*ca).tty.sy.wrapping_sub((*cb).tty.sy) as ::core::ffi::c_int;
            }
        }
        sort_order::SORT_CREATION => {
            if if (*ca).creation_time.tv_sec == (*cb).creation_time.tv_sec {
                ((*ca).creation_time.tv_usec > (*cb).creation_time.tv_usec)
                    as ::core::ffi::c_int
            } else {
                ((*ca).creation_time.tv_sec > (*cb).creation_time.tv_sec)
                    as ::core::ffi::c_int
            } != 0
            {
                result = 1 as ::core::ffi::c_int;
            } else if if (*ca).creation_time.tv_sec == (*cb).creation_time.tv_sec {
                ((*ca).creation_time.tv_usec < (*cb).creation_time.tv_usec)
                    as ::core::ffi::c_int
            } else {
                ((*ca).creation_time.tv_sec < (*cb).creation_time.tv_sec)
                    as ::core::ffi::c_int
            } != 0
            {
                result = -1 as ::core::ffi::c_int;
            }
        }
        sort_order::SORT_ACTIVITY => {
            if if (*ca).activity_time.tv_sec == (*cb).activity_time.tv_sec {
                ((*ca).activity_time.tv_usec > (*cb).activity_time.tv_usec)
                    as ::core::ffi::c_int
            } else {
                ((*ca).activity_time.tv_sec > (*cb).activity_time.tv_sec)
                    as ::core::ffi::c_int
            } != 0
            {
                result = -1 as ::core::ffi::c_int;
            } else if if (*ca).activity_time.tv_sec == (*cb).activity_time.tv_sec {
                ((*ca).activity_time.tv_usec < (*cb).activity_time.tv_usec)
                    as ::core::ffi::c_int
            } else {
                ((*ca).activity_time.tv_sec < (*cb).activity_time.tv_sec)
                    as ::core::ffi::c_int
            } != 0
            {
                result = 1 as ::core::ffi::c_int;
            }
        }
        sort_order::SORT_INDEX
        | sort_order::SORT_MODIFIER
        | sort_order::SORT_ORDER
        | sort_order::SORT_Z
        | sort_order::SORT_END
        | _ => {}
    }
    if result == 0 as ::core::ffi::c_int {
        result = strcmp((*ca).name, (*cb).name);
    }
    if (*sort_crit).reversed != 0 {
        result = -result;
    }
    return result;
}
unsafe extern "C" fn sort_session_cmp(
    mut a0: *const ::core::ffi::c_void,
    mut b0: *const ::core::ffi::c_void,
) -> ::core::ffi::c_int {
    let mut sort_crit: *mut sort_criteria = sort_criteria;
    let mut a: *const *const session = a0 as *const *const session;
    let mut b: *const *const session = b0 as *const *const session;
    let mut sa: *const session = *a;
    let mut sb: *const session = *b;
    let mut result: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    match (*sort_crit).order {
        sort_order::SORT_INDEX => {
            result = (*sa).id.wrapping_sub((*sb).id) as ::core::ffi::c_int;
        }
        sort_order::SORT_CREATION => {
            if if (*sa).creation_time.tv_sec == (*sb).creation_time.tv_sec {
                ((*sa).creation_time.tv_usec > (*sb).creation_time.tv_usec)
                    as ::core::ffi::c_int
            } else {
                ((*sa).creation_time.tv_sec > (*sb).creation_time.tv_sec)
                    as ::core::ffi::c_int
            } != 0
            {
                result = 1 as ::core::ffi::c_int;
            } else if if (*sa).creation_time.tv_sec == (*sb).creation_time.tv_sec {
                ((*sa).creation_time.tv_usec < (*sb).creation_time.tv_usec)
                    as ::core::ffi::c_int
            } else {
                ((*sa).creation_time.tv_sec < (*sb).creation_time.tv_sec)
                    as ::core::ffi::c_int
            } != 0
            {
                result = -1 as ::core::ffi::c_int;
            }
        }
        sort_order::SORT_ACTIVITY => {
            if if (*sa).activity_time.tv_sec == (*sb).activity_time.tv_sec {
                ((*sa).activity_time.tv_usec > (*sb).activity_time.tv_usec)
                    as ::core::ffi::c_int
            } else {
                ((*sa).activity_time.tv_sec > (*sb).activity_time.tv_sec)
                    as ::core::ffi::c_int
            } != 0
            {
                result = -1 as ::core::ffi::c_int;
            } else if if (*sa).activity_time.tv_sec == (*sb).activity_time.tv_sec {
                ((*sa).activity_time.tv_usec < (*sb).activity_time.tv_usec)
                    as ::core::ffi::c_int
            } else {
                ((*sa).activity_time.tv_sec < (*sb).activity_time.tv_sec)
                    as ::core::ffi::c_int
            } != 0
            {
                result = 1 as ::core::ffi::c_int;
            }
        }
        sort_order::SORT_NAME => {
            result = strcmp((*sa).name, (*sb).name);
        }
        sort_order::SORT_MODIFIER
        | sort_order::SORT_ORDER
        | sort_order::SORT_SIZE
        | sort_order::SORT_Z
        | sort_order::SORT_END
        | _ => {}
    }
    if result == 0 as ::core::ffi::c_int {
        result = strcmp((*sa).name, (*sb).name);
    }
    if (*sort_crit).reversed != 0 {
        result = -result;
    }
    return result;
}
unsafe extern "C" fn sort_pane_cmp(
    mut a0: *const ::core::ffi::c_void,
    mut b0: *const ::core::ffi::c_void,
) -> ::core::ffi::c_int {
    let mut sort_crit: *mut sort_criteria = sort_criteria;
    let mut a: *mut window_pane = *(a0 as *mut *mut window_pane);
    let mut b: *mut window_pane = *(b0 as *mut *mut window_pane);
    let mut result: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut ai: u_int = 0;
    let mut bi: u_int = 0;
    match (*sort_crit).order {
        sort_order::SORT_ACTIVITY => {
            result = (*a).active_point.wrapping_sub((*b).active_point)
                as ::core::ffi::c_int;
        }
        sort_order::SORT_CREATION => {
            result = (*a).id.wrapping_sub((*b).id) as ::core::ffi::c_int;
        }
        sort_order::SORT_SIZE => {
            result = (*a)
                .sx
                .wrapping_mul((*a).sy)
                .wrapping_sub((*b).sx.wrapping_mul((*b).sy)) as ::core::ffi::c_int;
        }
        sort_order::SORT_INDEX => {
            window_pane_index(a, &raw mut ai);
            window_pane_index(b, &raw mut bi);
            result = ai.wrapping_sub(bi) as ::core::ffi::c_int;
        }
        sort_order::SORT_NAME => {
            result = strcmp((*(*a).screen).title, (*(*b).screen).title);
        }
        sort_order::SORT_Z => {
            window_pane_zindex(a, &raw mut ai);
            window_pane_zindex(b, &raw mut bi);
            result = ai.wrapping_sub(bi) as ::core::ffi::c_int;
        }
        sort_order::SORT_MODIFIER
        | sort_order::SORT_ORDER
        | sort_order::SORT_END
        | _ => {}
    }
    if result == 0 as ::core::ffi::c_int {
        result = strcmp((*(*a).screen).title, (*(*b).screen).title);
    }
    if (*sort_crit).reversed != 0 {
        result = -result;
    }
    return result;
}
unsafe extern "C" fn sort_winlink_cmp(
    mut a0: *const ::core::ffi::c_void,
    mut b0: *const ::core::ffi::c_void,
) -> ::core::ffi::c_int {
    let mut sort_crit: *mut sort_criteria = sort_criteria;
    let mut a: *const *const winlink = a0 as *const *const winlink;
    let mut b: *const *const winlink = b0 as *const *const winlink;
    let mut wla: *const winlink = *a;
    let mut wlb: *const winlink = *b;
    let mut wa: *mut window = (*wla).window;
    let mut wb: *mut window = (*wlb).window;
    let mut result: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    match (*sort_crit).order {
        sort_order::SORT_INDEX => {
            result = (*wla).idx - (*wlb).idx;
        }
        sort_order::SORT_CREATION => {
            if if (*wa).creation_time.tv_sec == (*wb).creation_time.tv_sec {
                ((*wa).creation_time.tv_usec > (*wb).creation_time.tv_usec)
                    as ::core::ffi::c_int
            } else {
                ((*wa).creation_time.tv_sec > (*wb).creation_time.tv_sec)
                    as ::core::ffi::c_int
            } != 0
            {
                result = 1 as ::core::ffi::c_int;
            } else if if (*wa).creation_time.tv_sec == (*wb).creation_time.tv_sec {
                ((*wa).creation_time.tv_usec < (*wb).creation_time.tv_usec)
                    as ::core::ffi::c_int
            } else {
                ((*wa).creation_time.tv_sec < (*wb).creation_time.tv_sec)
                    as ::core::ffi::c_int
            } != 0
            {
                result = -1 as ::core::ffi::c_int;
            }
        }
        sort_order::SORT_ACTIVITY => {
            if if (*wa).activity_time.tv_sec == (*wb).activity_time.tv_sec {
                ((*wa).activity_time.tv_usec > (*wb).activity_time.tv_usec)
                    as ::core::ffi::c_int
            } else {
                ((*wa).activity_time.tv_sec > (*wb).activity_time.tv_sec)
                    as ::core::ffi::c_int
            } != 0
            {
                result = -1 as ::core::ffi::c_int;
            } else if if (*wa).activity_time.tv_sec == (*wb).activity_time.tv_sec {
                ((*wa).activity_time.tv_usec < (*wb).activity_time.tv_usec)
                    as ::core::ffi::c_int
            } else {
                ((*wa).activity_time.tv_sec < (*wb).activity_time.tv_sec)
                    as ::core::ffi::c_int
            } != 0
            {
                result = 1 as ::core::ffi::c_int;
            }
        }
        sort_order::SORT_NAME => {
            result = strcmp((*wa).name, (*wb).name);
        }
        sort_order::SORT_SIZE => {
            result = (*wa)
                .sx
                .wrapping_mul((*wa).sy)
                .wrapping_sub((*wb).sx.wrapping_mul((*wb).sy)) as ::core::ffi::c_int;
        }
        sort_order::SORT_MODIFIER
        | sort_order::SORT_ORDER
        | sort_order::SORT_Z
        | sort_order::SORT_END
        | _ => {}
    }
    if result == 0 as ::core::ffi::c_int {
        result = strcmp((*wa).name, (*wb).name);
    }
    if (*sort_crit).reversed != 0 {
        result = -result;
    }
    return result;
}
unsafe extern "C" fn sort_key_binding_cmp(
    mut a0: *const ::core::ffi::c_void,
    mut b0: *const ::core::ffi::c_void,
) -> ::core::ffi::c_int {
    let mut sort_crit: *mut sort_criteria = sort_criteria;
    let mut a: *const key_binding = *(a0 as *mut *mut key_binding);
    let mut b: *const key_binding = *(b0 as *mut *mut key_binding);
    let mut result: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    match (*sort_crit).order {
        sort_order::SORT_INDEX => {
            result = (*a).key.wrapping_sub((*b).key) as ::core::ffi::c_int;
        }
        sort_order::SORT_MODIFIER => {
            result = ((*a).key & KEYC_MASK_MODIFIERS)
                .wrapping_sub((*b).key & KEYC_MASK_MODIFIERS) as ::core::ffi::c_int;
        }
        sort_order::SORT_NAME => {
            result = (strcasecmp((*a).tablename, (*b).tablename)
                == 0 as ::core::ffi::c_int) as ::core::ffi::c_int;
        }
        sort_order::SORT_ACTIVITY
        | sort_order::SORT_CREATION
        | sort_order::SORT_ORDER
        | sort_order::SORT_SIZE
        | sort_order::SORT_Z
        | sort_order::SORT_END
        | _ => {}
    }
    if result == 0 as ::core::ffi::c_int {
        result = (strcasecmp((*a).tablename, (*b).tablename) == 0 as ::core::ffi::c_int)
            as ::core::ffi::c_int;
    }
    if (*sort_crit).reversed != 0 {
        result = -result;
    }
    return result;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sort_next_order(mut sort_crit: *mut sort_criteria) {
    let mut i: u_int = 0;
    if (*sort_crit).order_seq.is_null() {
        return;
    }
    i = 0 as u_int;
    while (*(*sort_crit).order_seq.offset(i as isize)).0 != sort_order::SORT_END.0 {
        if (*sort_crit).order.0 == (*(*sort_crit).order_seq.offset(i as isize)).0 {
            break;
        }
        i = i.wrapping_add(1);
    }
    if (*(*sort_crit).order_seq.offset(i as isize)).0 == sort_order::SORT_END.0 {
        i = 0 as u_int;
    } else {
        i = i.wrapping_add(1);
        if (*(*sort_crit).order_seq.offset(i as isize)).0 == sort_order::SORT_END.0 {
            i = 0 as u_int;
        }
    }
    (*sort_crit).order = *(*sort_crit).order_seq.offset(i as isize);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sort_order_from_string(
    mut order: *const ::core::ffi::c_char,
) -> sort_order {
    if !order.is_null() {
        if strcasecmp(order, b"activity\0".as_ptr() as *const ::core::ffi::c_char)
            == 0 as ::core::ffi::c_int
        {
            return sort_order::SORT_ACTIVITY;
        }
        if strcasecmp(order, b"creation\0".as_ptr() as *const ::core::ffi::c_char)
            == 0 as ::core::ffi::c_int
        {
            return sort_order::SORT_CREATION;
        }
        if strcasecmp(order, b"index\0".as_ptr() as *const ::core::ffi::c_char)
            == 0 as ::core::ffi::c_int
            || strcasecmp(order, b"key\0".as_ptr() as *const ::core::ffi::c_char)
                == 0 as ::core::ffi::c_int
        {
            return sort_order::SORT_INDEX;
        }
        if strcasecmp(order, b"modifier\0".as_ptr() as *const ::core::ffi::c_char)
            == 0 as ::core::ffi::c_int
        {
            return sort_order::SORT_MODIFIER;
        }
        if strcasecmp(order, b"name\0".as_ptr() as *const ::core::ffi::c_char)
            == 0 as ::core::ffi::c_int
            || strcasecmp(order, b"title\0".as_ptr() as *const ::core::ffi::c_char)
                == 0 as ::core::ffi::c_int
        {
            return sort_order::SORT_NAME;
        }
        if strcasecmp(order, b"order\0".as_ptr() as *const ::core::ffi::c_char)
            == 0 as ::core::ffi::c_int
        {
            return sort_order::SORT_ORDER;
        }
        if strcasecmp(order, b"size\0".as_ptr() as *const ::core::ffi::c_char)
            == 0 as ::core::ffi::c_int
        {
            return sort_order::SORT_SIZE;
        }
        if strcasecmp(order, b"z\0".as_ptr() as *const ::core::ffi::c_char)
            == 0 as ::core::ffi::c_int
        {
            return sort_order::SORT_Z;
        }
    }
    return sort_order::SORT_END;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sort_order_to_string(
    mut order: sort_order,
) -> *const ::core::ffi::c_char {
    if order.0 == sort_order::SORT_ACTIVITY.0 {
        return b"activity\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if order.0 == sort_order::SORT_CREATION.0 {
        return b"creation\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if order.0 == sort_order::SORT_INDEX.0 {
        return b"index\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if order.0 == sort_order::SORT_MODIFIER.0 {
        return b"modifier\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if order.0 == sort_order::SORT_NAME.0 {
        return b"name\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if order.0 == sort_order::SORT_ORDER.0 {
        return b"order\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if order.0 == sort_order::SORT_SIZE.0 {
        return b"size\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if order.0 == sort_order::SORT_Z.0 {
        return b"z\0".as_ptr() as *const ::core::ffi::c_char;
    }
    return ::core::ptr::null::<::core::ffi::c_char>();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sort_would_window_tree_swap(
    mut sort_crit: *mut sort_criteria,
    mut wla: *mut winlink,
    mut wlb: *mut winlink,
) -> ::core::ffi::c_int {
    if (*sort_crit).order.0 == sort_order::SORT_INDEX.0 {
        return 0 as ::core::ffi::c_int;
    }
    sort_criteria = sort_crit;
    return (sort_winlink_cmp(
        &raw mut wla as *const ::core::ffi::c_void,
        &raw mut wlb as *const ::core::ffi::c_void,
    ) != 0 as ::core::ffi::c_int) as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sort_get_buffers(
    mut n: *mut u_int,
    mut sort_crit: *mut sort_criteria,
) -> *mut *mut paste_buffer {
    let mut pb: *mut paste_buffer = ::core::ptr::null_mut::<paste_buffer>();
    let mut i: u_int = 0;
    static mut l: *mut *mut paste_buffer = ::core::ptr::null_mut::<*mut paste_buffer>();
    static mut lsz: u_int = 0 as u_int;
    i = 0 as u_int;
    loop {
        pb = paste_walk(pb);
        if pb.is_null() {
            break;
        }
        if lsz <= i {
            lsz = lsz.wrapping_add(100 as u_int);
            l = xreallocarray(
                l as *mut ::core::ffi::c_void,
                lsz as size_t,
                ::core::mem::size_of::<*mut paste_buffer>(),
            ) as *mut *mut paste_buffer;
        }
        let c2rust_fresh0 = i;
        i = i.wrapping_add(1);
        *l.offset(c2rust_fresh0 as isize) = pb;
    }
    sort_qsort(
        l as *mut ::core::ffi::c_void,
        i,
        ::core::mem::size_of::<*mut paste_buffer>() as u_int,
        Some(
            sort_buffer_cmp
                as unsafe extern "C" fn(
                    *const ::core::ffi::c_void,
                    *const ::core::ffi::c_void,
                ) -> ::core::ffi::c_int,
        ),
        sort_crit,
    );
    *n = i;
    return l;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sort_get_clients(
    mut n: *mut u_int,
    mut sort_crit: *mut sort_criteria,
) -> *mut *mut client {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut i: u_int = 0;
    static mut l: *mut *mut client = ::core::ptr::null_mut::<*mut client>();
    static mut lsz: u_int = 0 as u_int;
    i = 0 as u_int;
    c = clients.tqh_first;
    while !c.is_null() {
        if (*c).flags & CLIENT_UNATTACHEDFLAGS as uint64_t == 0 {
            if !(*c).flags & CLIENT_ATTACHED as uint64_t == 0 {
                if lsz <= i {
                    lsz = lsz.wrapping_add(100 as u_int);
                    l = xreallocarray(
                        l as *mut ::core::ffi::c_void,
                        lsz as size_t,
                        ::core::mem::size_of::<*mut client>(),
                    ) as *mut *mut client;
                }
                let c2rust_fresh1 = i;
                i = i.wrapping_add(1);
                *l.offset(c2rust_fresh1 as isize) = c;
            }
        }
        c = (*c).entry.tqe_next;
    }
    sort_qsort(
        l as *mut ::core::ffi::c_void,
        i,
        ::core::mem::size_of::<*mut client>() as u_int,
        Some(
            sort_client_cmp
                as unsafe extern "C" fn(
                    *const ::core::ffi::c_void,
                    *const ::core::ffi::c_void,
                ) -> ::core::ffi::c_int,
        ),
        sort_crit,
    );
    *n = i;
    return l;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sort_get_sessions(
    mut n: *mut u_int,
    mut sort_crit: *mut sort_criteria,
) -> *mut *mut session {
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut i: u_int = 0;
    static mut l: *mut *mut session = ::core::ptr::null_mut::<*mut session>();
    static mut lsz: u_int = 0 as u_int;
    i = 0 as u_int;
    s = sessions_RB_MINMAX(&raw mut sessions, RB_NEGINF);
    while !s.is_null() {
        if lsz <= i {
            lsz = lsz.wrapping_add(100 as u_int);
            l = xreallocarray(
                l as *mut ::core::ffi::c_void,
                lsz as size_t,
                ::core::mem::size_of::<*mut session>(),
            ) as *mut *mut session;
        }
        let c2rust_fresh2 = i;
        i = i.wrapping_add(1);
        *l.offset(c2rust_fresh2 as isize) = s;
        s = sessions_RB_NEXT(s);
    }
    sort_qsort(
        l as *mut ::core::ffi::c_void,
        i,
        ::core::mem::size_of::<*mut session>() as u_int,
        Some(
            sort_session_cmp
                as unsafe extern "C" fn(
                    *const ::core::ffi::c_void,
                    *const ::core::ffi::c_void,
                ) -> ::core::ffi::c_int,
        ),
        sort_crit,
    );
    *n = i;
    return l;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sort_get_panes(
    mut n: *mut u_int,
    mut sort_crit: *mut sort_criteria,
) -> *mut *mut window_pane {
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut i: u_int = 0;
    static mut l: *mut *mut window_pane = ::core::ptr::null_mut::<*mut window_pane>();
    static mut lsz: u_int = 0 as u_int;
    i = 0 as u_int;
    s = sessions_RB_MINMAX(&raw mut sessions, RB_NEGINF);
    while !s.is_null() {
        wl = winlinks_RB_MINMAX(&raw mut (*s).windows, RB_NEGINF);
        while !wl.is_null() {
            w = (*wl).window;
            wp = (*w).panes.tqh_first;
            while !wp.is_null() {
                if lsz <= i {
                    lsz = lsz.wrapping_add(100 as u_int);
                    l = xreallocarray(
                        l as *mut ::core::ffi::c_void,
                        lsz as size_t,
                        ::core::mem::size_of::<*mut window_pane>(),
                    ) as *mut *mut window_pane;
                }
                let c2rust_fresh3 = i;
                i = i.wrapping_add(1);
                *l.offset(c2rust_fresh3 as isize) = wp;
                wp = (*wp).entry.tqe_next;
            }
            wl = winlinks_RB_NEXT(wl);
        }
        s = sessions_RB_NEXT(s);
    }
    sort_qsort(
        l as *mut ::core::ffi::c_void,
        i,
        ::core::mem::size_of::<*mut window_pane>() as u_int,
        Some(
            sort_pane_cmp
                as unsafe extern "C" fn(
                    *const ::core::ffi::c_void,
                    *const ::core::ffi::c_void,
                ) -> ::core::ffi::c_int,
        ),
        sort_crit,
    );
    *n = i;
    return l;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sort_get_panes_session(
    mut s: *mut session,
    mut n: *mut u_int,
    mut sort_crit: *mut sort_criteria,
) -> *mut *mut window_pane {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut i: u_int = 0;
    static mut l: *mut *mut window_pane = ::core::ptr::null_mut::<*mut window_pane>();
    static mut lsz: u_int = 0 as u_int;
    i = 0 as u_int;
    wl = winlinks_RB_MINMAX(&raw mut (*s).windows, RB_NEGINF);
    while !wl.is_null() {
        w = (*wl).window;
        wp = (*w).panes.tqh_first;
        while !wp.is_null() {
            if lsz <= i {
                lsz = lsz.wrapping_add(100 as u_int);
                l = xreallocarray(
                    l as *mut ::core::ffi::c_void,
                    lsz as size_t,
                    ::core::mem::size_of::<*mut window_pane>(),
                ) as *mut *mut window_pane;
            }
            let c2rust_fresh4 = i;
            i = i.wrapping_add(1);
            *l.offset(c2rust_fresh4 as isize) = wp;
            wp = (*wp).entry.tqe_next;
        }
        wl = winlinks_RB_NEXT(wl);
    }
    sort_qsort(
        l as *mut ::core::ffi::c_void,
        i,
        ::core::mem::size_of::<*mut window_pane>() as u_int,
        Some(
            sort_pane_cmp
                as unsafe extern "C" fn(
                    *const ::core::ffi::c_void,
                    *const ::core::ffi::c_void,
                ) -> ::core::ffi::c_int,
        ),
        sort_crit,
    );
    *n = i;
    return l;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sort_get_panes_window(
    mut w: *mut window,
    mut n: *mut u_int,
    mut sort_crit: *mut sort_criteria,
) -> *mut *mut window_pane {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut i: u_int = 0;
    static mut l: *mut *mut window_pane = ::core::ptr::null_mut::<*mut window_pane>();
    static mut lsz: u_int = 0 as u_int;
    i = 0 as u_int;
    wp = (*w).panes.tqh_first;
    while !wp.is_null() {
        if lsz <= i {
            lsz = lsz.wrapping_add(100 as u_int);
            l = xreallocarray(
                l as *mut ::core::ffi::c_void,
                lsz as size_t,
                ::core::mem::size_of::<*mut window_pane>(),
            ) as *mut *mut window_pane;
        }
        let c2rust_fresh5 = i;
        i = i.wrapping_add(1);
        *l.offset(c2rust_fresh5 as isize) = wp;
        wp = (*wp).entry.tqe_next;
    }
    sort_qsort(
        l as *mut ::core::ffi::c_void,
        i,
        ::core::mem::size_of::<*mut window_pane>() as u_int,
        Some(
            sort_pane_cmp
                as unsafe extern "C" fn(
                    *const ::core::ffi::c_void,
                    *const ::core::ffi::c_void,
                ) -> ::core::ffi::c_int,
        ),
        sort_crit,
    );
    *n = i;
    return l;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sort_get_winlinks(
    mut n: *mut u_int,
    mut sort_crit: *mut sort_criteria,
) -> *mut *mut winlink {
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut i: u_int = 0;
    static mut l: *mut *mut winlink = ::core::ptr::null_mut::<*mut winlink>();
    static mut lsz: u_int = 0 as u_int;
    i = 0 as u_int;
    s = sessions_RB_MINMAX(&raw mut sessions, RB_NEGINF);
    while !s.is_null() {
        wl = winlinks_RB_MINMAX(&raw mut (*s).windows, RB_NEGINF);
        while !wl.is_null() {
            if lsz <= i {
                lsz = lsz.wrapping_add(100 as u_int);
                l = xreallocarray(
                    l as *mut ::core::ffi::c_void,
                    lsz as size_t,
                    ::core::mem::size_of::<*mut winlink>(),
                ) as *mut *mut winlink;
            }
            let c2rust_fresh6 = i;
            i = i.wrapping_add(1);
            *l.offset(c2rust_fresh6 as isize) = wl;
            wl = winlinks_RB_NEXT(wl);
        }
        s = sessions_RB_NEXT(s);
    }
    sort_qsort(
        l as *mut ::core::ffi::c_void,
        i,
        ::core::mem::size_of::<*mut winlink>() as u_int,
        Some(
            sort_winlink_cmp
                as unsafe extern "C" fn(
                    *const ::core::ffi::c_void,
                    *const ::core::ffi::c_void,
                ) -> ::core::ffi::c_int,
        ),
        sort_crit,
    );
    *n = i;
    return l;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sort_get_winlinks_session(
    mut s: *mut session,
    mut n: *mut u_int,
    mut sort_crit: *mut sort_criteria,
) -> *mut *mut winlink {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut i: u_int = 0;
    static mut l: *mut *mut winlink = ::core::ptr::null_mut::<*mut winlink>();
    static mut lsz: u_int = 0 as u_int;
    i = 0 as u_int;
    wl = winlinks_RB_MINMAX(&raw mut (*s).windows, RB_NEGINF);
    while !wl.is_null() {
        if lsz <= i {
            lsz = lsz.wrapping_add(100 as u_int);
            l = xreallocarray(
                l as *mut ::core::ffi::c_void,
                lsz as size_t,
                ::core::mem::size_of::<*mut winlink>(),
            ) as *mut *mut winlink;
        }
        let c2rust_fresh7 = i;
        i = i.wrapping_add(1);
        *l.offset(c2rust_fresh7 as isize) = wl;
        wl = winlinks_RB_NEXT(wl);
    }
    sort_qsort(
        l as *mut ::core::ffi::c_void,
        i,
        ::core::mem::size_of::<*mut winlink>() as u_int,
        Some(
            sort_winlink_cmp
                as unsafe extern "C" fn(
                    *const ::core::ffi::c_void,
                    *const ::core::ffi::c_void,
                ) -> ::core::ffi::c_int,
        ),
        sort_crit,
    );
    *n = i;
    return l;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sort_get_key_bindings(
    mut n: *mut u_int,
    mut sort_crit: *mut sort_criteria,
) -> *mut *mut key_binding {
    let mut table: *mut key_table = ::core::ptr::null_mut::<key_table>();
    let mut bd: *mut key_binding = ::core::ptr::null_mut::<key_binding>();
    let mut i: u_int = 0 as u_int;
    static mut l: *mut *mut key_binding = ::core::ptr::null_mut::<*mut key_binding>();
    static mut lsz: u_int = 0 as u_int;
    table = key_bindings_first_table();
    while !table.is_null() {
        bd = key_bindings_first(table);
        while !bd.is_null() {
            if lsz <= i {
                lsz = lsz.wrapping_add(100 as u_int);
                l = xreallocarray(
                    l as *mut ::core::ffi::c_void,
                    lsz as size_t,
                    ::core::mem::size_of::<*mut key_binding>(),
                ) as *mut *mut key_binding;
            }
            let c2rust_fresh8 = i;
            i = i.wrapping_add(1);
            *l.offset(c2rust_fresh8 as isize) = bd;
            bd = key_bindings_next(table, bd);
        }
        table = key_bindings_next_table(table);
    }
    sort_qsort(
        l as *mut ::core::ffi::c_void,
        i,
        ::core::mem::size_of::<*mut key_binding>() as u_int,
        Some(
            sort_key_binding_cmp
                as unsafe extern "C" fn(
                    *const ::core::ffi::c_void,
                    *const ::core::ffi::c_void,
                ) -> ::core::ffi::c_int,
        ),
        sort_crit,
    );
    *n = i;
    return l;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sort_get_key_bindings_table(
    mut table: *mut key_table,
    mut n: *mut u_int,
    mut sort_crit: *mut sort_criteria,
) -> *mut *mut key_binding {
    let mut bd: *mut key_binding = ::core::ptr::null_mut::<key_binding>();
    let mut i: u_int = 0 as u_int;
    static mut l: *mut *mut key_binding = ::core::ptr::null_mut::<*mut key_binding>();
    static mut lsz: u_int = 0 as u_int;
    bd = key_bindings_first(table);
    while !bd.is_null() {
        if lsz <= i {
            lsz = lsz.wrapping_add(100 as u_int);
            l = xreallocarray(
                l as *mut ::core::ffi::c_void,
                lsz as size_t,
                ::core::mem::size_of::<*mut key_binding>(),
            ) as *mut *mut key_binding;
        }
        let c2rust_fresh9 = i;
        i = i.wrapping_add(1);
        *l.offset(c2rust_fresh9 as isize) = bd;
        bd = key_bindings_next(table, bd);
    }
    sort_qsort(
        l as *mut ::core::ffi::c_void,
        i,
        ::core::mem::size_of::<*mut key_binding>() as u_int,
        Some(
            sort_key_binding_cmp
                as unsafe extern "C" fn(
                    *const ::core::ffi::c_void,
                    *const ::core::ffi::c_void,
                ) -> ::core::ffi::c_int,
        ),
        sort_crit,
    );
    *n = i;
    return l;
}
