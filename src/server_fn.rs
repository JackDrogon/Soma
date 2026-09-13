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
    pub type event_payload;
    pub type screen_write_citem;
    unsafe fn close(__fd: ::core::ffi::c_int) -> ::core::ffi::c_int;
    unsafe fn memcpy(
        __dest: *mut ::core::ffi::c_void,
        __src: *const ::core::ffi::c_void,
        __n: size_t,
    ) -> *mut ::core::ffi::c_void;
    unsafe fn strlen(__s: *const ::core::ffi::c_char) -> size_t;
    unsafe fn gettimeofday(
        __tv: *mut timeval,
        __tz: *mut ::core::ffi::c_void,
    ) -> ::core::ffi::c_int;
    unsafe fn bufferevent_free(bufev: *mut bufferevent);
    unsafe fn free(__ptr: *mut ::core::ffi::c_void);
    unsafe fn xasprintf(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    unsafe fn sig2name(_: ::core::ffi::c_int) -> *const ::core::ffi::c_char;
    unsafe fn proc_send(
        _: *mut tmuxpeer,
        _: msgtype,
        _: ::core::ffi::c_int,
        _: *const ::core::ffi::c_void,
        _: size_t,
    ) -> ::core::ffi::c_int;
    unsafe fn format_single(
        _: *mut cmdq_item,
        _: *const ::core::ffi::c_char,
        _: *mut client,
        _: *mut session,
        _: *mut winlink,
        _: *mut window_pane,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn event_payload_create() -> *mut event_payload;
    unsafe fn event_payload_set_target(_: *mut event_payload, _: *mut cmd_find_state);
    unsafe fn event_payload_set_string(
        _: *mut event_payload,
        _: *const ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    );
    unsafe fn event_payload_set_int(
        _: *mut event_payload,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
    );
    unsafe fn event_payload_set_window(
        _: *mut event_payload,
        _: *const ::core::ffi::c_char,
        _: *mut window,
    );
    unsafe fn event_payload_set_pane(
        _: *mut event_payload,
        _: *const ::core::ffi::c_char,
        _: *mut window_pane,
    );
    unsafe fn events_fire(_: *const ::core::ffi::c_char, _: *mut event_payload);
    unsafe fn events_fire_winlink(_: *const ::core::ffi::c_char, _: *mut winlink);
    unsafe fn format_draw(
        _: *mut screen_write_ctx,
        _: *const grid_cell,
        _: u_int,
        _: *const ::core::ffi::c_char,
        _: *mut style_ranges,
        _: ::core::ffi::c_int,
    );
    unsafe fn options_get_string(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> *const ::core::ffi::c_char;
    unsafe fn options_get_number(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_longlong;
    unsafe fn tty_raw(_: *mut tty, _: *const ::core::ffi::c_char);
    unsafe fn tty_stop_tty(_: *mut tty);
    unsafe fn tty_term_string(
        _: *mut tty_term,
        _: tty_code_code,
    ) -> *const ::core::ffi::c_char;
    unsafe fn cmd_find_from_pane(
        _: *mut cmd_find_state,
        _: *mut window_pane,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    static mut clients: clients;
    static mut marked_pane: cmd_find_state;
    unsafe fn server_client_set_session(_: *mut client, _: *mut session);
    unsafe fn server_client_remove_pane(_: *mut window_pane);
    unsafe fn recalculate_sizes();
    static grid_default_cell: grid_cell;
    unsafe fn screen_write_start_pane(
        _: *mut screen_write_ctx,
        _: *mut window_pane,
        _: *mut screen,
    );
    unsafe fn screen_write_stop(_: *mut screen_write_ctx);
    unsafe fn screen_write_cursormove(
        _: *mut screen_write_ctx,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
    );
    unsafe fn screen_write_scrollregion(_: *mut screen_write_ctx, _: u_int, _: u_int);
    unsafe fn screen_write_linefeed(
        _: *mut screen_write_ctx,
        _: ::core::ffi::c_int,
        _: u_int,
    );
    unsafe fn winlink_find_by_index(
        _: *mut winlinks,
        _: ::core::ffi::c_int,
    ) -> *mut winlink;
    unsafe fn winlink_find_by_window(_: *mut winlinks, _: *mut window) -> *mut winlink;
    unsafe fn winlink_remove(_: *mut winlinks, _: *mut winlink);
    unsafe fn winlink_stack_remove(_: *mut winlink_stack, _: *mut winlink);
    unsafe fn window_unzoom(_: *mut window, _: ::core::ffi::c_int) -> ::core::ffi::c_int;
    unsafe fn window_push_zoom(
        _: *mut window,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn window_pop_zoom(_: *mut window) -> ::core::ffi::c_int;
    unsafe fn window_remove_pane(_: *mut window, _: *mut window_pane);
    unsafe fn window_count_panes(_: *mut window, _: ::core::ffi::c_int) -> u_int;
    unsafe fn window_add_ref(_: *mut window, _: *const ::core::ffi::c_char);
    unsafe fn window_remove_ref(_: *mut window, _: *const ::core::ffi::c_char);
    unsafe fn layout_close_pane(_: *mut window_pane);
    static mut sessions: sessions;
    unsafe fn sessions_RB_NEXT(_: *mut session) -> *mut session;
    unsafe fn sessions_RB_MINMAX(
        _: *mut sessions,
        _: ::core::ffi::c_int,
    ) -> *mut session;
    unsafe fn session_destroy(
        _: *mut session,
        _: ::core::ffi::c_int,
        _: *const ::core::ffi::c_char,
    );
    unsafe fn session_next_session(
        _: *mut session,
        _: *mut sort_criteria,
    ) -> *mut session;
    unsafe fn session_previous_session(
        _: *mut session,
        _: *mut sort_criteria,
    ) -> *mut session;
    unsafe fn session_attach(
        _: *mut session,
        _: *mut window,
        _: ::core::ffi::c_int,
        _: *mut *mut ::core::ffi::c_char,
    ) -> *mut winlink;
    unsafe fn session_detach(_: *mut session, _: *mut winlink) -> ::core::ffi::c_int;
    unsafe fn session_has(_: *mut session, _: *mut window) -> ::core::ffi::c_int;
    unsafe fn session_select(
        _: *mut session,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn session_group_contains(_: *mut session) -> *mut session_group;
    unsafe fn session_group_count(_: *mut session_group) -> u_int;
    unsafe fn session_renumber_windows(_: *mut session);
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
pub type uint32_t = u32;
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
#[derive(Copy, Clone)]
#[repr(C)]
pub struct imsg_hdr {
    pub r#type: uint32_t,
    pub len: uint32_t,
    pub peerid: uint32_t,
    pub pid: uint32_t,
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
pub struct screen_write_ctx {
    pub wp: *mut window_pane,
    pub s: *mut screen,
    pub flags: ::core::ffi::c_int,
    pub init_ctx_cb: screen_write_init_ctx_cb,
    pub arg: *mut ::core::ffi::c_void,
    pub item: *mut screen_write_citem,
    pub scrolled: u_int,
    pub bg: u_int,
}
pub type screen_write_init_ctx_cb = Option<
    unsafe extern "C" fn(*mut screen_write_ctx, *mut tty_ctx) -> (),
>;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct tty_ctx {
    pub s: *mut screen,
    pub redraw_cb: tty_ctx_redraw_cb,
    pub set_client_cb: tty_ctx_set_client_cb,
    pub arg: *mut ::core::ffi::c_void,
    pub cell: *const grid_cell,
    pub flags: ::core::ffi::c_int,
    pub c2rust_unnamed: C2Rust_Unnamed_35,
    pub ocx: u_int,
    pub ocy: u_int,
    pub orupper: u_int,
    pub orlower: u_int,
    pub xoff: ::core::ffi::c_int,
    pub yoff: ::core::ffi::c_int,
    pub rxoff: ::core::ffi::c_int,
    pub ryoff: ::core::ffi::c_int,
    pub sx: u_int,
    pub sy: u_int,
    pub bg: u_int,
    pub defaults: grid_cell,
    pub style_ctx: tty_style_ctx,
    pub wox: u_int,
    pub woy: u_int,
    pub wsx: u_int,
    pub wsy: u_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct tty_style_ctx {
    pub defaults: *const grid_cell,
    pub palette: *mut colour_palette,
    pub dim: u_int,
    pub hyperlinks: *mut hyperlinks,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed_35 {
    pub n: u_int,
    pub data: C2Rust_Unnamed_37,
    pub sel: C2Rust_Unnamed_36,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_36 {
    pub clip: *const ::core::ffi::c_char,
    pub data: *const ::core::ffi::c_char,
    pub size: size_t,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_37 {
    pub data: *const ::core::ffi::c_char,
    pub size: size_t,
}
pub type tty_ctx_set_client_cb = Option<
    unsafe extern "C" fn(*mut tty_ctx, *mut client) -> ::core::ffi::c_int,
>;
pub type tty_ctx_redraw_cb = Option<unsafe extern "C" fn(*const tty_ctx) -> ()>;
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
pub struct session_group {
    pub name: *const ::core::ffi::c_char,
    pub sessions: C2Rust_Unnamed_39,
    pub entry: C2Rust_Unnamed_38,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_38 {
    pub rbe_left: *mut session_group,
    pub rbe_right: *mut session_group,
    pub rbe_parent: *mut session_group,
    pub rbe_color: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_39 {
    pub tqh_first: *mut session,
    pub tqh_last: *mut *mut session,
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
pub const IMSG_HEADER_SIZE: usize = ::core::mem::size_of::<imsg_hdr>();
pub const MAX_IMSGSIZE: ::core::ffi::c_int = 16384 as ::core::ffi::c_int;
pub const MODE_CURSOR: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const PANE_REDRAW: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const PANE_STATUSREADY: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
pub const PANE_STATUSDRAWN: ::core::ffi::c_int = 0x400 as ::core::ffi::c_int;
pub const PANE_FLOATOVERZOOM: ::core::ffi::c_int = 0x200000 as ::core::ffi::c_int;
pub const WINLINK_BELL: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const WINLINK_ACTIVITY: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const WINLINK_SILENCE: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const WINLINK_ALERTFLAGS: ::core::ffi::c_int = WINLINK_BELL | WINLINK_ACTIVITY
    | WINLINK_SILENCE;
pub const CLIENT_EXIT: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const CLIENT_REDRAWWINDOW: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const CLIENT_REDRAWSTATUS: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const CLIENT_SUSPENDED: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const CLIENT_REDRAWBORDERS: ::core::ffi::c_int = 0x400 as ::core::ffi::c_int;
pub const CLIENT_CONTROL: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const CLIENT_REDRAWSTATUSALWAYS: ::core::ffi::c_int = 0x1000000
    as ::core::ffi::c_int;
pub const CLIENT_REDRAWOVERLAY: ::core::ffi::c_int = 0x2000000 as ::core::ffi::c_int;
pub const CLIENT_REDRAWMENU: ::core::ffi::c_int = 0x20000000 as ::core::ffi::c_int;
pub const CLIENT_NO_DETACH_ON_DESTROY: ::core::ffi::c_ulonglong = 0x8000000000
    as ::core::ffi::c_ulonglong;
pub const CLIENT_ALLREDRAWFLAGS: ::core::ffi::c_int = CLIENT_REDRAWWINDOW
    | CLIENT_REDRAWSTATUS | CLIENT_REDRAWSTATUSALWAYS | CLIENT_REDRAWBORDERS
    | CLIENT_REDRAWOVERLAY | CLIENT_REDRAWMENU;
unsafe extern "C" fn server_fire_pane_exit(
    mut name: *const ::core::ffi::c_char,
    mut wp: *mut window_pane,
) {
    let mut ep: *mut event_payload = ::core::ptr::null_mut::<event_payload>();
    let mut fs: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    let mut status: ::core::ffi::c_int = (*wp).status;
    let mut signame: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    if ((status & 0x7f as ::core::ffi::c_int) + 1 as ::core::ffi::c_int)
        as ::core::ffi::c_schar as ::core::ffi::c_int >> 1 as ::core::ffi::c_int
        > 0 as ::core::ffi::c_int
    {
        signame = sig2name(status & 0x7f as ::core::ffi::c_int);
    }
    ep = event_payload_create();
    cmd_find_from_pane(&raw mut fs, wp, 0 as ::core::ffi::c_int);
    event_payload_set_target(ep, &raw mut fs);
    event_payload_set_pane(ep, b"pane\0".as_ptr() as *const ::core::ffi::c_char, wp);
    event_payload_set_window(
        ep,
        b"window\0".as_ptr() as *const ::core::ffi::c_char,
        (*wp).window,
    );
    if status & 0x7f as ::core::ffi::c_int == 0 as ::core::ffi::c_int {
        event_payload_set_int(
            ep,
            b"exit_status\0".as_ptr() as *const ::core::ffi::c_char,
            (status & 0xff00 as ::core::ffi::c_int) >> 8 as ::core::ffi::c_int,
        );
    } else if ((status & 0x7f as ::core::ffi::c_int) + 1 as ::core::ffi::c_int)
        as ::core::ffi::c_schar as ::core::ffi::c_int >> 1 as ::core::ffi::c_int
        > 0 as ::core::ffi::c_int
    {
        event_payload_set_string(
            ep,
            b"exit_signal\0".as_ptr() as *const ::core::ffi::c_char,
            b"%s\0".as_ptr() as *const ::core::ffi::c_char,
            signame,
        );
    }
    event_payload_set_int(
        ep,
        b"exit_success\0".as_ptr() as *const ::core::ffi::c_char,
        (status == 0 as ::core::ffi::c_int) as ::core::ffi::c_int,
    );
    events_fire(name, ep);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_redraw_client(mut c: *mut client) {
    (*c).flags |= CLIENT_ALLREDRAWFLAGS as uint64_t;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_status_client(mut c: *mut client) {
    (*c).flags |= CLIENT_REDRAWSTATUS as uint64_t;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_redraw_session(mut s: *mut session) {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    c = clients.tqh_first;
    while !c.is_null() {
        if (*c).session == s {
            server_redraw_client(c);
        }
        c = (*c).entry.tqe_next;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_redraw_session_group(mut s: *mut session) {
    let mut sg: *mut session_group = ::core::ptr::null_mut::<session_group>();
    sg = session_group_contains(s);
    if sg.is_null() {
        server_redraw_session(s);
    } else {
        s = (*sg).sessions.tqh_first as *mut session;
        while !s.is_null() {
            server_redraw_session(s);
            s = (*s).gentry.tqe_next;
        }
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_status_session(mut s: *mut session) {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    c = clients.tqh_first;
    while !c.is_null() {
        if (*c).session == s {
            server_status_client(c);
        }
        c = (*c).entry.tqe_next;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_status_session_group(mut s: *mut session) {
    let mut sg: *mut session_group = ::core::ptr::null_mut::<session_group>();
    sg = session_group_contains(s);
    if sg.is_null() {
        server_status_session(s);
    } else {
        s = (*sg).sessions.tqh_first as *mut session;
        while !s.is_null() {
            server_status_session(s);
            s = (*s).gentry.tqe_next;
        }
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_redraw_window(mut w: *mut window) {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    c = clients.tqh_first;
    while !c.is_null() {
        if !(*c).session.is_null() && !(*(*c).session).curw.is_null()
            && (*(*(*c).session).curw).window == w
        {
            server_redraw_client(c);
        }
        c = (*c).entry.tqe_next;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_redraw_window_menu(mut w: *mut window) {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    c = clients.tqh_first;
    while !c.is_null() {
        if !(*c).session.is_null() && !(*(*c).session).curw.is_null()
            && (*(*(*c).session).curw).window == w
        {
            (*c).flags |= CLIENT_REDRAWMENU as uint64_t;
        }
        c = (*c).entry.tqe_next;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_redraw_window_borders(mut w: *mut window) {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    c = clients.tqh_first;
    while !c.is_null() {
        if !(*c).session.is_null() && !(*(*c).session).curw.is_null()
            && (*(*(*c).session).curw).window == w
        {
            (*c).flags |= CLIENT_REDRAWBORDERS as uint64_t;
        }
        c = (*c).entry.tqe_next;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_status_window(mut w: *mut window) {
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    s = sessions_RB_MINMAX(&raw mut sessions, RB_NEGINF);
    while !s.is_null() {
        if session_has(s, w) != 0 {
            server_status_session(s);
        }
        s = sessions_RB_NEXT(s);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_lock() {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    c = clients.tqh_first;
    while !c.is_null() {
        if !(*c).session.is_null() {
            server_lock_client(c);
        }
        c = (*c).entry.tqe_next;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_lock_session(mut s: *mut session) {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    c = clients.tqh_first;
    while !c.is_null() {
        if (*c).session == s {
            server_lock_client(c);
        }
        c = (*c).entry.tqe_next;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_lock_client(mut c: *mut client) {
    let mut cmd: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    if (*c).flags & CLIENT_CONTROL as uint64_t != 0 {
        return;
    }
    if (*c).flags & CLIENT_SUSPENDED as uint64_t != 0 {
        return;
    }
    cmd = options_get_string(
        (*(*c).session).options,
        b"lock-command\0".as_ptr() as *const ::core::ffi::c_char,
    );
    if *cmd as ::core::ffi::c_int == '\0' as ::core::ffi::c_int
        || strlen(cmd).wrapping_add(1 as size_t)
            > (MAX_IMSGSIZE as usize).wrapping_sub(IMSG_HEADER_SIZE)
    {
        return;
    }
    tty_stop_tty(&raw mut (*c).tty);
    tty_raw(
        &raw mut (*c).tty,
        tty_term_string((*c).tty.term, tty_code_code::TTYC_SMCUP),
    );
    tty_raw(
        &raw mut (*c).tty,
        tty_term_string((*c).tty.term, tty_code_code::TTYC_CLEAR),
    );
    tty_raw(&raw mut (*c).tty, tty_term_string((*c).tty.term, tty_code_code::TTYC_E3));
    (*c).flags |= CLIENT_SUSPENDED as uint64_t;
    proc_send(
        (*c).peer,
        msgtype::MSG_LOCK,
        -1 as ::core::ffi::c_int,
        cmd as *const ::core::ffi::c_void,
        strlen(cmd).wrapping_add(1 as size_t),
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_kill_pane(mut wp: *mut window_pane) {
    let mut w: *mut window = (*wp).window;
    if window_count_panes(w, 1 as ::core::ffi::c_int) == 1 as u_int {
        server_kill_window(w, 1 as ::core::ffi::c_int);
        recalculate_sizes();
    } else {
        window_push_zoom(w, 0 as ::core::ffi::c_int, (*wp).flags & PANE_FLOATOVERZOOM);
        server_client_remove_pane(wp);
        layout_close_pane(wp);
        window_remove_pane(w, wp);
        window_pop_zoom(w);
        server_redraw_window(w);
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_kill_window(
    mut w: *mut window,
    mut renumber: ::core::ffi::c_int,
) {
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut s1: *mut session = ::core::ptr::null_mut::<session>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    window_add_ref(w, b"server_kill_window\0".as_ptr() as *const ::core::ffi::c_char);
    s = sessions_RB_MINMAX(&raw mut sessions, RB_NEGINF);
    while !s.is_null()
        && {
            s1 = sessions_RB_NEXT(s);
            1 as ::core::ffi::c_int != 0
        }
    {
        if session_has(s, w) != 0 {
            server_unzoom_window(w);
            loop {
                wl = winlink_find_by_window(&raw mut (*s).windows, w);
                if wl.is_null() {
                    break;
                }
                if session_detach(s, wl) != 0 {
                    server_destroy_session_group(s);
                    break;
                } else {
                    server_redraw_session_group(s);
                }
            }
            if renumber != 0 {
                server_renumber_session(s);
            }
        }
        s = s1;
    }
    recalculate_sizes();
    window_remove_ref(w, b"server_kill_window\0".as_ptr() as *const ::core::ffi::c_char);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_renumber_session(mut s: *mut session) {
    let mut sg: *mut session_group = ::core::ptr::null_mut::<session_group>();
    if options_get_number(
        (*s).options,
        b"renumber-windows\0".as_ptr() as *const ::core::ffi::c_char,
    ) != 0
    {
        sg = session_group_contains(s);
        if !sg.is_null() {
            s = (*sg).sessions.tqh_first as *mut session;
            while !s.is_null() {
                session_renumber_windows(s);
                s = (*s).gentry.tqe_next;
            }
        } else {
            session_renumber_windows(s);
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_renumber_all() {
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    s = sessions_RB_MINMAX(&raw mut sessions, RB_NEGINF);
    while !s.is_null() {
        server_renumber_session(s);
        s = sessions_RB_NEXT(s);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_link_window(
    mut src: *mut session,
    mut srcwl: *mut winlink,
    mut dst: *mut session,
    mut dstidx: ::core::ffi::c_int,
    mut killflag: ::core::ffi::c_int,
    mut selectflag: ::core::ffi::c_int,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut dstwl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut srcsg: *mut session_group = ::core::ptr::null_mut::<session_group>();
    let mut dstsg: *mut session_group = ::core::ptr::null_mut::<session_group>();
    srcsg = session_group_contains(src);
    dstsg = session_group_contains(dst);
    if src != dst && !srcsg.is_null() && !dstsg.is_null() && srcsg == dstsg {
        xasprintf(
            cause,
            b"sessions are grouped\0".as_ptr() as *const ::core::ffi::c_char,
        );
        return -1 as ::core::ffi::c_int;
    }
    dstwl = ::core::ptr::null_mut::<winlink>();
    if dstidx != -1 as ::core::ffi::c_int {
        dstwl = winlink_find_by_index(&raw mut (*dst).windows, dstidx);
    }
    if !dstwl.is_null() {
        if (*dstwl).window == (*srcwl).window {
            xasprintf(
                cause,
                b"same index: %d\0".as_ptr() as *const ::core::ffi::c_char,
                dstidx,
            );
            return -1 as ::core::ffi::c_int;
        }
        if killflag != 0 {
            events_fire_winlink(
                b"window-unlinked\0".as_ptr() as *const ::core::ffi::c_char,
                dstwl,
            );
            (*dstwl).flags &= !WINLINK_ALERTFLAGS;
            winlink_stack_remove(&raw mut (*dst).lastw, dstwl);
            winlink_remove(&raw mut (*dst).windows, dstwl);
            if dstwl == (*dst).curw {
                selectflag = 1 as ::core::ffi::c_int;
                (*dst).curw = ::core::ptr::null_mut::<winlink>();
            }
        }
    }
    if dstidx == -1 as ::core::ffi::c_int {
        dstidx = (-1 as ::core::ffi::c_longlong
            - options_get_number(
                (*dst).options,
                b"base-index\0".as_ptr() as *const ::core::ffi::c_char,
            )) as ::core::ffi::c_int;
    }
    dstwl = session_attach(dst, (*srcwl).window, dstidx, cause);
    if dstwl.is_null() {
        return -1 as ::core::ffi::c_int;
    }
    if marked_pane.wl == srcwl {
        marked_pane.wl = dstwl;
    }
    if selectflag != 0 {
        session_select(dst, (*dstwl).idx);
    }
    server_redraw_session_group(dst);
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_unlink_window(
    mut s: *mut session,
    mut wl: *mut winlink,
) {
    if session_detach(s, wl) != 0 {
        server_destroy_session_group(s);
    } else {
        server_redraw_session_group(s);
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_destroy_pane(
    mut wp: *mut window_pane,
    mut notify: ::core::ffi::c_int,
) {
    let mut w: *mut window = (*wp).window;
    let mut ctx: screen_write_ctx = screen_write_ctx {
        wp: ::core::ptr::null_mut::<window_pane>(),
        s: ::core::ptr::null_mut::<screen>(),
        flags: 0,
        init_ctx_cb: None,
        arg: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        item: ::core::ptr::null_mut::<screen_write_citem>(),
        scrolled: 0,
        bg: 0,
    };
    let mut gc: grid_cell = grid_cell {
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
    };
    let mut remain_on_exit: ::core::ffi::c_int = 0;
    let mut s: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut sx: u_int = (*(*wp).base.grid).sx;
    let mut sy: u_int = (*(*wp).base.grid).sy;
    if (*wp).fd != -1 as ::core::ffi::c_int {
        bufferevent_free((*wp).event);
        (*wp).event = ::core::ptr::null_mut::<bufferevent>();
        close((*wp).fd);
        (*wp).fd = -1 as ::core::ffi::c_int;
    }
    if (*wp).pipe_fd != -1 as ::core::ffi::c_int {
        bufferevent_free((*wp).pipe_event);
        (*wp).pipe_event = ::core::ptr::null_mut::<bufferevent>();
        close((*wp).pipe_fd);
        (*wp).pipe_fd = -1 as ::core::ffi::c_int;
    }
    if !(*wp).flags & PANE_STATUSREADY != 0 {
        return;
    }
    remain_on_exit = options_get_number(
        (*wp).options,
        b"remain-on-exit\0".as_ptr() as *const ::core::ffi::c_char,
    ) as ::core::ffi::c_int;
    's_157: {
        match remain_on_exit {
            2 | 4 => {
                if (*wp).status & 0x7f as ::core::ffi::c_int == 0 as ::core::ffi::c_int
                    && ((*wp).status & 0xff00 as ::core::ffi::c_int)
                        >> 8 as ::core::ffi::c_int == 0 as ::core::ffi::c_int
                {
                    break 's_157;
                }
            }
            1 | 3 => {}
            0 | _ => {
                break 's_157;
            }
        }
        if (*wp).flags & PANE_STATUSDRAWN != 0 {
            return;
        }
        (*wp).flags |= PANE_STATUSDRAWN;
        gettimeofday(&raw mut (*wp).dead_time, NULL);
        if notify != 0 {
            server_fire_pane_exit(
                b"pane-died\0".as_ptr() as *const ::core::ffi::c_char,
                wp,
            );
        }
        s = options_get_string(
            (*wp).options,
            b"remain-on-exit-format\0".as_ptr() as *const ::core::ffi::c_char,
        );
        if *s as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
            screen_write_start_pane(&raw mut ctx, wp, &raw mut (*wp).base);
            screen_write_scrollregion(
                &raw mut ctx,
                0 as u_int,
                sy.wrapping_sub(1 as u_int),
            );
            screen_write_cursormove(
                &raw mut ctx,
                0 as ::core::ffi::c_int,
                sy.wrapping_sub(1 as u_int) as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
            );
            screen_write_linefeed(&raw mut ctx, 1 as ::core::ffi::c_int, 8 as u_int);
            memcpy(
                &raw mut gc as *mut ::core::ffi::c_void,
                &raw const grid_default_cell as *const ::core::ffi::c_void,
                ::core::mem::size_of::<grid_cell>(),
            );
            expanded = format_single(
                ::core::ptr::null_mut::<cmdq_item>(),
                s,
                ::core::ptr::null_mut::<client>(),
                ::core::ptr::null_mut::<session>(),
                ::core::ptr::null_mut::<winlink>(),
                wp,
            );
            format_draw(
                &raw mut ctx,
                &raw mut gc,
                sx,
                expanded,
                ::core::ptr::null_mut::<style_ranges>(),
                0 as ::core::ffi::c_int,
            );
            free(expanded as *mut ::core::ffi::c_void);
            screen_write_stop(&raw mut ctx);
        }
        (*wp).base.mode &= !MODE_CURSOR;
        (*wp).flags |= PANE_REDRAW;
        return;
    }
    if notify != 0 {
        server_fire_pane_exit(
            b"pane-exited\0".as_ptr() as *const ::core::ffi::c_char,
            wp,
        );
    }
    window_push_zoom(w, 0 as ::core::ffi::c_int, (*wp).flags & PANE_FLOATOVERZOOM);
    server_client_remove_pane(wp);
    layout_close_pane(wp);
    window_remove_pane(w, wp);
    if (*w).panes.tqh_first.is_null() {
        server_kill_window(w, 1 as ::core::ffi::c_int);
    } else {
        window_pop_zoom(w);
        server_redraw_window(w);
    };
}
unsafe extern "C" fn server_destroy_session_group(mut s: *mut session) {
    let mut sg: *mut session_group = ::core::ptr::null_mut::<session_group>();
    let mut s1: *mut session = ::core::ptr::null_mut::<session>();
    sg = session_group_contains(s);
    if sg.is_null() {
        server_destroy_session(s);
        session_destroy(
            s,
            1 as ::core::ffi::c_int,
            b"server_destroy_session_group\0".as_ptr() as *const ::core::ffi::c_char,
        );
    } else {
        s = (*sg).sessions.tqh_first as *mut session;
        while !s.is_null()
            && {
                s1 = (*s).gentry.tqe_next;
                1 as ::core::ffi::c_int != 0
            }
        {
            server_destroy_session(s);
            session_destroy(
                s,
                1 as ::core::ffi::c_int,
                b"server_destroy_session_group\0".as_ptr() as *const ::core::ffi::c_char,
            );
            s = s1;
        }
    };
}
unsafe extern "C" fn server_find_session(
    mut s: *mut session,
    mut f: Option<unsafe extern "C" fn(*mut session, *mut session) -> ::core::ffi::c_int>,
) -> *mut session {
    let mut s_loop: *mut session = ::core::ptr::null_mut::<session>();
    let mut s_out: *mut session = ::core::ptr::null_mut::<session>();
    s_loop = sessions_RB_MINMAX(&raw mut sessions, RB_NEGINF);
    while !s_loop.is_null() {
        if s_loop != s && f.expect("non-null function pointer")(s_loop, s_out) != 0 {
            s_out = s_loop;
        }
        s_loop = sessions_RB_NEXT(s_loop);
    }
    return s_out;
}
unsafe extern "C" fn server_newer_session(
    mut s_loop: *mut session,
    mut s_out: *mut session,
) -> ::core::ffi::c_int {
    if s_out.is_null() {
        return 1 as ::core::ffi::c_int;
    }
    return if (*s_loop).activity_time.tv_sec == (*s_out).activity_time.tv_sec {
        ((*s_loop).activity_time.tv_usec > (*s_out).activity_time.tv_usec)
            as ::core::ffi::c_int
    } else {
        ((*s_loop).activity_time.tv_sec > (*s_out).activity_time.tv_sec)
            as ::core::ffi::c_int
    };
}
unsafe extern "C" fn server_newer_detached_session(
    mut s_loop: *mut session,
    mut s_out: *mut session,
) -> ::core::ffi::c_int {
    if (*s_loop).attached != 0 {
        return 0 as ::core::ffi::c_int;
    }
    return server_newer_session(s_loop, s_out);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_destroy_session(mut s: *mut session) {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut s_new: *mut session = ::core::ptr::null_mut::<session>();
    let mut cs_new: *mut session = ::core::ptr::null_mut::<session>();
    let mut use_s: *mut session = ::core::ptr::null_mut::<session>();
    let mut sort_crit: sort_criteria = sort_criteria {
        order: sort_order::SORT_NAME,
        reversed: 0,
        order_seq: ::core::ptr::null_mut::<sort_order>(),
    };
    let mut detach_on_destroy: ::core::ffi::c_int = 0;
    detach_on_destroy = options_get_number(
        (*s).options,
        b"detach-on-destroy\0".as_ptr() as *const ::core::ffi::c_char,
    ) as ::core::ffi::c_int;
    if detach_on_destroy == 0 as ::core::ffi::c_int {
        s_new = server_find_session(
            s,
            Some(
                server_newer_session
                    as unsafe extern "C" fn(
                        *mut session,
                        *mut session,
                    ) -> ::core::ffi::c_int,
            ),
        );
    } else if detach_on_destroy == 2 as ::core::ffi::c_int {
        s_new = server_find_session(
            s,
            Some(
                server_newer_detached_session
                    as unsafe extern "C" fn(
                        *mut session,
                        *mut session,
                    ) -> ::core::ffi::c_int,
            ),
        );
    } else if detach_on_destroy == 3 as ::core::ffi::c_int {
        s_new = session_previous_session(s, &raw mut sort_crit);
    } else if detach_on_destroy == 4 as ::core::ffi::c_int {
        s_new = session_next_session(s, &raw mut sort_crit);
    }
    if s_new == s {
        s_new = ::core::ptr::null_mut::<session>();
    }
    if s_new.is_null()
        && (detach_on_destroy == 1 as ::core::ffi::c_int
            || detach_on_destroy == 2 as ::core::ffi::c_int)
    {
        cs_new = server_find_session(
            s,
            Some(
                server_newer_session
                    as unsafe extern "C" fn(
                        *mut session,
                        *mut session,
                    ) -> ::core::ffi::c_int,
            ),
        );
    }
    c = clients.tqh_first;
    while !c.is_null() {
        if (*c).session == s {
            use_s = s_new;
            if use_s.is_null()
                && (*c).flags as ::core::ffi::c_ulonglong & CLIENT_NO_DETACH_ON_DESTROY
                    != 0
            {
                use_s = cs_new;
            }
            (*c).session = ::core::ptr::null_mut::<session>();
            (*c).last_session = ::core::ptr::null_mut::<session>();
            server_client_set_session(c, use_s);
            if use_s.is_null() {
                (*c).flags |= CLIENT_EXIT as uint64_t;
            }
        }
        c = (*c).entry.tqe_next;
    }
    recalculate_sizes();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_check_unattached() {
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut sg: *mut session_group = ::core::ptr::null_mut::<session_group>();
    s = sessions_RB_MINMAX(&raw mut sessions, RB_NEGINF);
    while !s.is_null() {
        's_8: {
            if (*s).attached == 0 as u_int {
                match options_get_number(
                    (*s).options,
                    b"destroy-unattached\0".as_ptr() as *const ::core::ffi::c_char,
                ) {
                    0 => {
                        break 's_8;
                    }
                    2 => {
                        sg = session_group_contains(s);
                        if sg.is_null() || session_group_count(sg) <= 1 as u_int {
                            break 's_8;
                        }
                    }
                    3 => {
                        sg = session_group_contains(s);
                        if !sg.is_null() && session_group_count(sg) == 1 as u_int {
                            break 's_8;
                        }
                    }
                    1 | _ => {}
                }
                server_destroy_session(s);
                session_destroy(
                    s,
                    1 as ::core::ffi::c_int,
                    b"server_check_unattached\0".as_ptr() as *const ::core::ffi::c_char,
                );
            }
        }
        s = sessions_RB_NEXT(s);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_unzoom_window(mut w: *mut window) {
    if window_unzoom(w, 1 as ::core::ffi::c_int) == 0 as ::core::ffi::c_int {
        server_redraw_window(w);
    }
}
