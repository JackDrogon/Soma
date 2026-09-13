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
    pub type tty_code;
    pub type format_job_tree;
    pub type control_state;
    pub type cmdq_list;
    unsafe fn ioctl(
        __fd: ::core::ffi::c_int,
        __request: ::core::ffi::c_ulong,
        ...
    ) -> ::core::ffi::c_int;
    unsafe fn __errno_location() -> *mut ::core::ffi::c_int;
    unsafe fn fcntl(
        __fd: ::core::ffi::c_int,
        __cmd: ::core::ffi::c_int,
        ...
    ) -> ::core::ffi::c_int;
    unsafe fn open(
        __file: *const ::core::ffi::c_char,
        __oflag: ::core::ffi::c_int,
        ...
    ) -> ::core::ffi::c_int;
    unsafe fn write(
        __fd: ::core::ffi::c_int,
        __buf: *const ::core::ffi::c_void,
        __n: size_t,
    ) -> ssize_t;
    unsafe fn usleep(__useconds: __useconds_t) -> ::core::ffi::c_int;
    unsafe fn getpid() -> __pid_t;
    unsafe fn isatty(__fd: ::core::ffi::c_int) -> ::core::ffi::c_int;
    unsafe fn __b64_ntop(
        _: *const ::core::ffi::c_uchar,
        _: size_t,
        _: *mut ::core::ffi::c_char,
        _: size_t,
    ) -> ::core::ffi::c_int;
    unsafe fn abs(__x: ::core::ffi::c_int) -> ::core::ffi::c_int;
    unsafe fn memcpy(
        __dest: *mut ::core::ffi::c_void,
        __src: *const ::core::ffi::c_void,
        __n: size_t,
    ) -> *mut ::core::ffi::c_void;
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
    unsafe fn strlen(__s: *const ::core::ffi::c_char) -> size_t;
    unsafe fn strerror(__errnum: ::core::ffi::c_int) -> *mut ::core::ffi::c_char;
    unsafe fn tcgetattr(
        __fd: ::core::ffi::c_int,
        __termios_p: *mut termios,
    ) -> ::core::ffi::c_int;
    unsafe fn tcsetattr(
        __fd: ::core::ffi::c_int,
        __optional_actions: ::core::ffi::c_int,
        __termios_p: *const termios,
    ) -> ::core::ffi::c_int;
    unsafe fn tcflush(
        __fd: ::core::ffi::c_int,
        __queue_selector: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn time(__timer: *mut time_t) -> time_t;
    unsafe fn event_add(ev: *mut event, timeout: *const timeval) -> ::core::ffi::c_int;
    unsafe fn event_del(_: *mut event) -> ::core::ffi::c_int;
    unsafe fn event_pending(
        ev: *const event,
        events: ::core::ffi::c_short,
        tv: *mut timeval,
    ) -> ::core::ffi::c_int;
    unsafe fn event_initialized(ev: *const event) -> ::core::ffi::c_int;
    unsafe fn event_set(
        _: *mut event,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_short,
        _: Option<
            unsafe extern "C" fn(
                ::core::ffi::c_int,
                ::core::ffi::c_short,
                *mut ::core::ffi::c_void,
            ) -> (),
        >,
        _: *mut ::core::ffi::c_void,
    );
    unsafe fn evbuffer_new() -> *mut evbuffer;
    unsafe fn evbuffer_free(buf: *mut evbuffer);
    unsafe fn evbuffer_get_length(buf: *const evbuffer) -> size_t;
    unsafe fn evbuffer_add(
        buf: *mut evbuffer,
        data: *const ::core::ffi::c_void,
        datlen: size_t,
    ) -> ::core::ffi::c_int;
    unsafe fn evbuffer_drain(buf: *mut evbuffer, len: size_t) -> ::core::ffi::c_int;
    unsafe fn evbuffer_write(
        buffer: *mut evbuffer,
        fd: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn evbuffer_read(
        buffer: *mut evbuffer,
        fd: ::core::ffi::c_int,
        howmuch: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn free(__ptr: *mut ::core::ffi::c_void);
    unsafe fn xmalloc(_: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xsnprintf(
        _: *mut ::core::ffi::c_char,
        _: size_t,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    static mut global_options: *mut options;
    unsafe fn setblocking(_: ::core::ffi::c_int, _: ::core::ffi::c_int);
    unsafe fn format_create(
        _: *mut client,
        _: *mut cmdq_item,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
    ) -> *mut format_tree;
    unsafe fn format_free(_: *mut format_tree);
    unsafe fn format_defaults(
        _: *mut format_tree,
        _: *mut client,
        _: *mut session,
        _: *mut winlink,
        _: *mut window_pane,
    );
    unsafe fn options_get_string(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> *const ::core::ffi::c_char;
    unsafe fn options_get_number(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_longlong;
    unsafe fn tty_draw_line(
        _: *mut tty,
        _: *mut screen,
        _: u_int,
        _: u_int,
        _: u_int,
        _: u_int,
        _: u_int,
        _: *const tty_style_ctx,
    );
    unsafe fn tty_term_apply_overrides(_: *mut tty_term);
    unsafe fn tty_term_create(
        _: *mut tty,
        _: *mut ::core::ffi::c_char,
        _: *mut *mut ::core::ffi::c_char,
        _: u_int,
        _: *mut *mut ::core::ffi::c_char,
    ) -> *mut tty_term;
    unsafe fn tty_term_free(_: *mut tty_term);
    unsafe fn tty_term_has(_: *mut tty_term, _: tty_code_code) -> ::core::ffi::c_int;
    unsafe fn tty_term_string(
        _: *mut tty_term,
        _: tty_code_code,
    ) -> *const ::core::ffi::c_char;
    unsafe fn tty_term_string_i(
        _: *mut tty_term,
        _: tty_code_code,
        _: ::core::ffi::c_int,
    ) -> *const ::core::ffi::c_char;
    unsafe fn tty_term_string_ii(
        _: *mut tty_term,
        _: tty_code_code,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
    ) -> *const ::core::ffi::c_char;
    unsafe fn tty_term_string_iii(
        _: *mut tty_term,
        _: tty_code_code,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
    ) -> *const ::core::ffi::c_char;
    unsafe fn tty_term_string_s(
        _: *mut tty_term,
        _: tty_code_code,
        _: *const ::core::ffi::c_char,
    ) -> *const ::core::ffi::c_char;
    unsafe fn tty_term_string_ss(
        _: *mut tty_term,
        _: tty_code_code,
        _: *const ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
    ) -> *const ::core::ffi::c_char;
    unsafe fn tty_term_number(_: *mut tty_term, _: tty_code_code) -> ::core::ffi::c_int;
    unsafe fn tty_term_flag(_: *mut tty_term, _: tty_code_code) -> ::core::ffi::c_int;
    unsafe fn tty_apply_features(_: *mut tty_term) -> ::core::ffi::c_int;
    unsafe fn tty_acs_needed(_: *mut tty) -> ::core::ffi::c_int;
    unsafe fn tty_acs_get(_: *mut tty, _: u_char) -> *const ::core::ffi::c_char;
    unsafe fn tty_acs_reverse_get(
        _: *mut tty,
        _: *const ::core::ffi::c_char,
        _: size_t,
    ) -> ::core::ffi::c_int;
    unsafe fn tty_keys_build(_: *mut tty);
    unsafe fn tty_keys_free(_: *mut tty);
    unsafe fn tty_keys_next(_: *mut tty) -> ::core::ffi::c_int;
    static mut clients: clients;
    unsafe fn server_client_ensure_ranges(_: *mut visible_ranges, _: u_int);
    unsafe fn server_client_ranges_is_empty(
        _: *mut visible_ranges,
    ) -> ::core::ffi::c_int;
    unsafe fn server_client_lost(_: *mut client);
    unsafe fn server_redraw_client(_: *mut client);
    unsafe fn status_line_size(_: *mut client) -> u_int;
    unsafe fn colour_find_rgb(_: u_char, _: u_char, _: u_char) -> ::core::ffi::c_int;
    unsafe fn colour_split_rgb(
        _: ::core::ffi::c_int,
        _: *mut u_char,
        _: *mut u_char,
        _: *mut u_char,
    );
    unsafe fn colour_force_rgb(_: ::core::ffi::c_int) -> ::core::ffi::c_int;
    unsafe fn colour_dim(_: ::core::ffi::c_int, _: u_int) -> ::core::ffi::c_int;
    unsafe fn colour_256to16(_: ::core::ffi::c_int) -> ::core::ffi::c_int;
    unsafe fn colour_palette_get(
        _: *mut colour_palette,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    static grid_default_cell: grid_cell;
    unsafe fn grid_cells_equal(
        _: *const grid_cell,
        _: *const grid_cell,
    ) -> ::core::ffi::c_int;
    unsafe fn screen_mode_to_string(_: ::core::ffi::c_int) -> *const ::core::ffi::c_char;
    unsafe fn utf8_set(_: *mut utf8_data, _: u_char);
    unsafe fn log_get_level() -> ::core::ffi::c_int;
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
    unsafe fn fatal(_: *const ::core::ffi::c_char, ...) -> !;
    unsafe fn fatalx(_: *const ::core::ffi::c_char, ...) -> !;
    unsafe fn style_add(
        _: *mut grid_cell,
        _: *mut options,
        _: *const ::core::ffi::c_char,
        _: *mut format_tree,
    ) -> *mut style;
    unsafe fn hyperlinks_get(
        _: *mut hyperlinks,
        _: u_int,
        _: *mut *const ::core::ffi::c_char,
        _: *mut *const ::core::ffi::c_char,
        _: *mut *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
}
pub type __u_char = ::core::ffi::c_uchar;
pub type __u_short = ::core::ffi::c_ushort;
pub type __u_int = ::core::ffi::c_uint;
pub type __pid_t = ::core::ffi::c_int;
pub type __time_t = ::core::ffi::c_long;
pub type __useconds_t = ::core::ffi::c_uint;
pub type __suseconds_t = ::core::ffi::c_long;
pub type u_char = __u_char;
pub type u_short = __u_short;
pub type u_int = __u_int;
pub type pid_t = __pid_t;
pub type ssize_t = isize;
pub type time_t = __time_t;
pub type size_t = usize;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct timeval {
    pub tv_sec: __time_t,
    pub tv_usec: __suseconds_t,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct winsize {
    pub ws_row: ::core::ffi::c_ushort,
    pub ws_col: ::core::ffi::c_ushort,
    pub ws_xpixel: ::core::ffi::c_ushort,
    pub ws_ypixel: ::core::ffi::c_ushort,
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
pub struct clients {
    pub tqh_first: *mut client,
    pub tqh_last: *mut *mut client,
}
pub const TIOCGWINSZ: ::core::ffi::c_int = 0x5413 as ::core::ffi::c_int;
pub const EAGAIN: ::core::ffi::c_int = 11 as ::core::ffi::c_int;
pub const UINT_MAX: ::core::ffi::c_uint = (__INT_MAX__ as ::core::ffi::c_uint)
    .wrapping_mul(2 as ::core::ffi::c_uint)
    .wrapping_add(1 as ::core::ffi::c_uint);
pub const O_WRONLY: ::core::ffi::c_int = 0o1 as ::core::ffi::c_int;
pub const O_CREAT: ::core::ffi::c_int = 0o100 as ::core::ffi::c_int;
pub const O_TRUNC: ::core::ffi::c_int = 0o1000 as ::core::ffi::c_int;
pub const F_SETFD: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const FD_CLOEXEC: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const VTIME: ::core::ffi::c_int = 5 as ::core::ffi::c_int;
pub const VMIN: ::core::ffi::c_int = 6 as ::core::ffi::c_int;
pub const IGNBRK: ::core::ffi::c_int = 0o1 as ::core::ffi::c_int;
pub const ISTRIP: ::core::ffi::c_int = 0o40 as ::core::ffi::c_int;
pub const INLCR: ::core::ffi::c_int = 0o100 as ::core::ffi::c_int;
pub const IGNCR: ::core::ffi::c_int = 0o200 as ::core::ffi::c_int;
pub const ICRNL: ::core::ffi::c_int = 0o400 as ::core::ffi::c_int;
pub const IXON: ::core::ffi::c_int = 0o2000 as ::core::ffi::c_int;
pub const IXOFF: ::core::ffi::c_int = 0o10000 as ::core::ffi::c_int;
pub const IMAXBEL: ::core::ffi::c_int = 0o20000 as ::core::ffi::c_int;
pub const OPOST: ::core::ffi::c_int = 0o1 as ::core::ffi::c_int;
pub const ONLCR: ::core::ffi::c_int = 0o4 as ::core::ffi::c_int;
pub const OCRNL: ::core::ffi::c_int = 0o10 as ::core::ffi::c_int;
pub const ONLRET: ::core::ffi::c_int = 0o40 as ::core::ffi::c_int;
pub const ISIG: ::core::ffi::c_int = 0o1 as ::core::ffi::c_int;
pub const ICANON: ::core::ffi::c_int = 0o2 as ::core::ffi::c_int;
pub const ECHO: ::core::ffi::c_int = 0o10 as ::core::ffi::c_int;
pub const ECHOE: ::core::ffi::c_int = 0o20 as ::core::ffi::c_int;
pub const ECHONL: ::core::ffi::c_int = 0o100 as ::core::ffi::c_int;
pub const ECHOCTL: ::core::ffi::c_int = 0o1000 as ::core::ffi::c_int;
pub const ECHOPRT: ::core::ffi::c_int = 0o2000 as ::core::ffi::c_int;
pub const ECHOKE: ::core::ffi::c_int = 0o4000 as ::core::ffi::c_int;
pub const IEXTEN: ::core::ffi::c_int = 0o100000 as ::core::ffi::c_int;
pub const TCSANOW: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const TCOFLUSH: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const NULL: *mut ::core::ffi::c_void = ::core::ptr::null_mut::<
    ::core::ffi::c_void,
>();
pub const EV_READ: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const EV_WRITE: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const EV_PERSIST: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const MODE_CURSOR: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const MODE_MOUSE_STANDARD: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const MODE_MOUSE_BUTTON: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const MODE_CURSOR_BLINKING: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const MODE_MOUSE_ALL: ::core::ffi::c_int = 0x1000 as ::core::ffi::c_int;
pub const MODE_CURSOR_VERY_VISIBLE: ::core::ffi::c_int = 0x10000 as ::core::ffi::c_int;
pub const MODE_CURSOR_BLINKING_SET: ::core::ffi::c_int = 0x20000 as ::core::ffi::c_int;
pub const ALL_MODES: ::core::ffi::c_int = 0xffffff as ::core::ffi::c_int;
pub const ALL_MOUSE_MODES: ::core::ffi::c_int = MODE_MOUSE_STANDARD | MODE_MOUSE_BUTTON
    | MODE_MOUSE_ALL;
pub const CURSOR_MODES: ::core::ffi::c_int = MODE_CURSOR | MODE_CURSOR_BLINKING
    | MODE_CURSOR_VERY_VISIBLE;
pub const UTF8_SIZE: ::core::ffi::c_int = 32 as ::core::ffi::c_int;
pub const COLOUR_FLAG_256: ::core::ffi::c_int = 0x1000000 as ::core::ffi::c_int;
pub const COLOUR_FLAG_RGB: ::core::ffi::c_int = 0x2000000 as ::core::ffi::c_int;
pub const COLOUR_FLAG_THEME: ::core::ffi::c_int = 0x4000000 as ::core::ffi::c_int;
pub const COLOUR_THEME_COUNT: ::core::ffi::c_int = 10 as ::core::ffi::c_int;
pub const GRID_ATTR_BRIGHT: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const GRID_ATTR_DIM: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const GRID_ATTR_UNDERSCORE: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const GRID_ATTR_BLINK: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const GRID_ATTR_REVERSE: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const GRID_ATTR_HIDDEN: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const GRID_ATTR_ITALICS: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const GRID_ATTR_CHARSET: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const GRID_ATTR_STRIKETHROUGH: ::core::ffi::c_int = 0x100 as ::core::ffi::c_int;
pub const GRID_ATTR_UNDERSCORE_2: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
pub const GRID_ATTR_UNDERSCORE_3: ::core::ffi::c_int = 0x400 as ::core::ffi::c_int;
pub const GRID_ATTR_UNDERSCORE_4: ::core::ffi::c_int = 0x800 as ::core::ffi::c_int;
pub const GRID_ATTR_UNDERSCORE_5: ::core::ffi::c_int = 0x1000 as ::core::ffi::c_int;
pub const GRID_ATTR_OVERLINE: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const GRID_ATTR_ALL_UNDERSCORE: ::core::ffi::c_int = GRID_ATTR_UNDERSCORE
    | GRID_ATTR_UNDERSCORE_2 | GRID_ATTR_UNDERSCORE_3 | GRID_ATTR_UNDERSCORE_4
    | GRID_ATTR_UNDERSCORE_5;
pub const GRID_FLAG_PADDING: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const GRID_FLAG_NOPALETTE: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const GRID_FLAG_TAB: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const PANE_STYLECHANGED: ::core::ffi::c_int = 0x1000 as ::core::ffi::c_int;
pub const TERM_256COLOURS: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const TERM_NOAM: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const TERM_DECSLRM: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const TERM_DECFRA: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const TERM_RGBCOLOURS: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const TERM_VT100LIKE: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const TTY_NOCURSOR: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const TTY_FREEZE: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const TTY_TIMER: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const TTY_NOBLOCK: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const TTY_STARTED: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const TTY_OPENED: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const TTY_OSC52QUERY: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const TTY_BLOCK: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const TTY_HAVEDA: ::core::ffi::c_int = 0x100 as ::core::ffi::c_int;
pub const TTY_HAVEXDA: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
pub const TTY_SYNCING: ::core::ffi::c_int = 0x400 as ::core::ffi::c_int;
pub const TTY_HAVEDA2: ::core::ffi::c_int = 0x800 as ::core::ffi::c_int;
pub const TTY_WINSIZEQUERY: ::core::ffi::c_int = 0x1000 as ::core::ffi::c_int;
pub const TTY_WAITFG: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const TTY_WAITBG: ::core::ffi::c_int = 0x4000 as ::core::ffi::c_int;
pub const TTY_HAVESYNC: ::core::ffi::c_int = 0x10000 as ::core::ffi::c_int;
pub const TTY_ALL_REQUEST_FLAGS: ::core::ffi::c_int = TTY_HAVEDA | TTY_HAVEDA2
    | TTY_HAVEXDA | TTY_HAVESYNC;
pub const TTY_CTX_WRAPPED: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const TTY_CTX_INVISIBLE_PANES: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const TTY_CTX_WINDOW_BIGGER: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const TTY_CTX_SYNC: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const TTY_CTX_OVERLAY_SYNC: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const TTY_CTX_CELL_INVALIDATE: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const TTY_CTX_PANE_OBSCURED: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const CLIENT_TERMINAL: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const CLIENT_REDRAWWINDOW: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const CLIENT_REDRAWSTATUS: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const CLIENT_SUSPENDED: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const CLIENT_REDRAWBORDERS: ::core::ffi::c_int = 0x400 as ::core::ffi::c_int;
pub const CLIENT_UTF8: ::core::ffi::c_int = 0x10000 as ::core::ffi::c_int;
pub const CLIENT_REDRAWSTATUSALWAYS: ::core::ffi::c_int = 0x1000000
    as ::core::ffi::c_int;
pub const CLIENT_REDRAWOVERLAY: ::core::ffi::c_int = 0x2000000 as ::core::ffi::c_int;
pub const CLIENT_REDRAWMENU: ::core::ffi::c_int = 0x20000000 as ::core::ffi::c_int;
pub const CLIENT_ALLREDRAWFLAGS: ::core::ffi::c_int = CLIENT_REDRAWWINDOW
    | CLIENT_REDRAWSTATUS | CLIENT_REDRAWSTATUSALWAYS | CLIENT_REDRAWBORDERS
    | CLIENT_REDRAWOVERLAY | CLIENT_REDRAWMENU;
pub const FORMAT_NOJOBS: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const FORMAT_PANE: ::core::ffi::c_uint = 0x80000000 as ::core::ffi::c_uint;
static mut tty_log_fd: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
pub const TTY_BLOCK_INTERVAL: ::core::ffi::c_int = 100000 as ::core::ffi::c_int;
pub const TTY_QUERY_TIMEOUT: ::core::ffi::c_int = 5 as ::core::ffi::c_int;
pub const TTY_REQUEST_LIMIT: ::core::ffi::c_int = 30 as ::core::ffi::c_int;
static mut tty_default_style_ctx: tty_style_ctx = tty_style_ctx {
    defaults: &raw const grid_default_cell,
    palette: ::core::ptr::null_mut::<colour_palette>(),
    dim: 0 as u_int,
    hyperlinks: ::core::ptr::null_mut::<hyperlinks>(),
};
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_create_log() {
    let mut name: [::core::ffi::c_char; 64] = [0; 64];
    xsnprintf(
        &raw mut name as *mut ::core::ffi::c_char,
        ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
        b"tmux-out-%ld.log\0".as_ptr() as *const ::core::ffi::c_char,
        getpid() as ::core::ffi::c_long,
    );
    tty_log_fd = open(
        &raw mut name as *mut ::core::ffi::c_char,
        O_WRONLY | O_CREAT | O_TRUNC,
        0o644 as ::core::ffi::c_int,
    );
    if tty_log_fd != -1 as ::core::ffi::c_int
        && fcntl(tty_log_fd, F_SETFD, FD_CLOEXEC) == -1 as ::core::ffi::c_int
    {
        fatal(b"fcntl failed\0".as_ptr() as *const ::core::ffi::c_char);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_init(
    mut tty: *mut tty,
    mut c: *mut client,
) -> ::core::ffi::c_int {
    if isatty((*c).fd) == 0 {
        return -1 as ::core::ffi::c_int;
    }
    memset(
        tty as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<tty>(),
    );
    (*tty).client = c as *mut client;
    (*tty).cstyle = screen_cursor_style::SCREEN_CURSOR_DEFAULT;
    (*tty).ccolour = -1 as ::core::ffi::c_int;
    (*tty).bg = -1 as ::core::ffi::c_int;
    (*tty).fg = (*tty).bg;
    (*tty).mouse_last_pane = -1 as ::core::ffi::c_int;
    if tcgetattr((*c).fd, &raw mut (*tty).tio) != 0 as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_resize(mut tty: *mut tty) {
    let mut c: *mut client = (*tty).client;
    let mut ws: winsize = winsize {
        ws_row: 0,
        ws_col: 0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    let mut xpixel: u_int = 0;
    let mut ypixel: u_int = 0;
    if ioctl((*c).fd, TIOCGWINSZ as ::core::ffi::c_ulong, &raw mut ws)
        != -1 as ::core::ffi::c_int
    {
        sx = ws.ws_col as u_int;
        if sx == 0 as u_int {
            sx = 80 as u_int;
            xpixel = 0 as u_int;
        } else {
            xpixel = (ws.ws_xpixel as u_int).wrapping_div(sx);
        }
        sy = ws.ws_row as u_int;
        if sy == 0 as u_int {
            sy = 24 as u_int;
            ypixel = 0 as u_int;
        } else {
            ypixel = (ws.ws_ypixel as u_int).wrapping_div(sy);
        }
        if (xpixel == 0 as u_int || ypixel == 0 as u_int) && !(*tty).out.is_null()
            && (*tty).flags & TTY_WINSIZEQUERY == 0
            && (*(*tty).term).flags & TERM_VT100LIKE != 0
        {
            tty_puts(tty, b"\x1B[18t\x1B[14t\0".as_ptr() as *const ::core::ffi::c_char);
            (*tty).flags |= TTY_WINSIZEQUERY;
        }
    } else {
        sx = 80 as u_int;
        sy = 24 as u_int;
        xpixel = 0 as u_int;
        ypixel = 0 as u_int;
    }
    log_debug(
        b"%s: %s now %ux%u (%ux%u)\0".as_ptr() as *const ::core::ffi::c_char,
        b"tty_resize\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        sx,
        sy,
        xpixel,
        ypixel,
    );
    tty_set_size(tty, sx, sy, xpixel, ypixel);
    tty_invalidate(tty);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_set_size(
    mut tty: *mut tty,
    mut sx: u_int,
    mut sy: u_int,
    mut xpixel: u_int,
    mut ypixel: u_int,
) {
    (*tty).sx = sx;
    (*tty).sy = sy;
    (*tty).xpixel = xpixel;
    (*tty).ypixel = ypixel;
}
unsafe extern "C" fn tty_read_callback(
    mut fd: ::core::ffi::c_int,
    mut events: ::core::ffi::c_short,
    mut data: *mut ::core::ffi::c_void,
) {
    let mut tty: *mut tty = data as *mut tty;
    let mut c: *mut client = (*tty).client;
    let mut name: *const ::core::ffi::c_char = (*c).name;
    let mut size: size_t = evbuffer_get_length((*tty).r#in as *const evbuffer);
    let mut nread: ::core::ffi::c_int = 0;
    nread = evbuffer_read((*tty).r#in, (*c).fd, -1 as ::core::ffi::c_int);
    if nread == 0 as ::core::ffi::c_int || nread == -1 as ::core::ffi::c_int {
        if nread == 0 as ::core::ffi::c_int {
            log_debug(b"%s: read closed\0".as_ptr() as *const ::core::ffi::c_char, name);
        } else {
            log_debug(
                b"%s: read error: %s\0".as_ptr() as *const ::core::ffi::c_char,
                name,
                strerror(*__errno_location()),
            );
        }
        event_del(&raw mut (*tty).event_in);
        server_client_lost((*tty).client);
        return;
    }
    log_debug(
        b"%s: read %d bytes (already %zu)\0".as_ptr() as *const ::core::ffi::c_char,
        name,
        nread,
        size,
    );
    while tty_keys_next(tty) != 0 {}
}
unsafe extern "C" fn tty_timer_callback(
    mut fd: ::core::ffi::c_int,
    mut events: ::core::ffi::c_short,
    mut data: *mut ::core::ffi::c_void,
) {
    let mut tty: *mut tty = data as *mut tty;
    let mut c: *mut client = (*tty).client;
    let mut tv: timeval = timeval {
        tv_sec: 0,
        tv_usec: TTY_BLOCK_INTERVAL as __suseconds_t,
    };
    log_debug(
        b"%s: %zu discarded\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        (*tty).discarded,
    );
    (*c).flags |= CLIENT_ALLREDRAWFLAGS as uint64_t;
    (*c).discarded = (*c).discarded.wrapping_add((*tty).discarded);
    if (*tty).discarded
        < (1 as u_int)
            .wrapping_add((*tty).sx.wrapping_mul((*tty).sy).wrapping_div(8 as u_int))
            as size_t
    {
        (*tty).flags &= !TTY_BLOCK;
        tty_invalidate(tty);
        return;
    }
    (*tty).discarded = 0 as size_t;
    event_add(&raw mut (*tty).timer, &raw mut tv);
}
unsafe extern "C" fn tty_block_maybe(mut tty: *mut tty) -> ::core::ffi::c_int {
    let mut c: *mut client = (*tty).client;
    let mut size: size_t = evbuffer_get_length((*tty).out as *const evbuffer);
    let mut tv: timeval = timeval {
        tv_sec: 0,
        tv_usec: TTY_BLOCK_INTERVAL as __suseconds_t,
    };
    if size == 0 as size_t {
        (*tty).flags &= !TTY_NOBLOCK;
    } else if (*tty).flags & TTY_NOBLOCK != 0 {
        return 0 as ::core::ffi::c_int
    }
    if size
        < (1 as u_int)
            .wrapping_add((*tty).sx.wrapping_mul((*tty).sy).wrapping_mul(8 as u_int))
            as size_t
    {
        return 0 as ::core::ffi::c_int;
    }
    if (*tty).flags & TTY_BLOCK != 0 {
        return 1 as ::core::ffi::c_int;
    }
    (*tty).flags |= TTY_BLOCK;
    log_debug(
        b"%s: can't keep up, %zu discarded\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        size,
    );
    evbuffer_drain((*tty).out, size);
    (*c).discarded = (*c).discarded.wrapping_add(size);
    (*tty).discarded = 0 as size_t;
    event_add(&raw mut (*tty).timer, &raw mut tv);
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn tty_write_callback(
    mut fd: ::core::ffi::c_int,
    mut events: ::core::ffi::c_short,
    mut data: *mut ::core::ffi::c_void,
) {
    let mut tty: *mut tty = data as *mut tty;
    let mut c: *mut client = (*tty).client;
    let mut size: size_t = evbuffer_get_length((*tty).out as *const evbuffer);
    let mut nwrite: ::core::ffi::c_int = 0;
    nwrite = evbuffer_write((*tty).out, (*c).fd);
    if nwrite == -1 as ::core::ffi::c_int {
        return;
    }
    log_debug(
        b"%s: wrote %d bytes (of %zu)\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        nwrite,
        size,
    );
    if (*c).redraw > 0 as size_t {
        if nwrite as size_t >= (*c).redraw {
            (*c).redraw = 0 as size_t;
        } else {
            (*c).redraw = (*c).redraw.wrapping_sub(nwrite as size_t);
        }
        log_debug(
            b"%s: waiting for redraw, %zu bytes left\0".as_ptr()
                as *const ::core::ffi::c_char,
            (*c).name,
            (*c).redraw,
        );
    } else if tty_block_maybe(tty) != 0 {
        return
    }
    if evbuffer_get_length((*tty).out as *const evbuffer) != 0 as size_t {
        event_add(&raw mut (*tty).event_out, ::core::ptr::null::<timeval>());
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_open(
    mut tty: *mut tty,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut c: *mut client = (*tty).client;
    (*tty).term = tty_term_create(
        tty,
        (*c).term_name,
        (*c).term_caps,
        (*c).term_ncaps,
        cause,
    );
    if (*tty).term.is_null() {
        tty_close(tty);
        return -1 as ::core::ffi::c_int;
    }
    (*tty).flags |= TTY_OPENED;
    (*tty).flags &= !(TTY_NOCURSOR | TTY_FREEZE | TTY_BLOCK | TTY_TIMER);
    event_set(
        &raw mut (*tty).event_in,
        (*c).fd,
        (EV_PERSIST | EV_READ) as ::core::ffi::c_short,
        Some(
            tty_read_callback
                as unsafe extern "C" fn(
                    ::core::ffi::c_int,
                    ::core::ffi::c_short,
                    *mut ::core::ffi::c_void,
                ) -> (),
        ),
        tty as *mut ::core::ffi::c_void,
    );
    (*tty).r#in = evbuffer_new() as *mut evbuffer;
    if (*tty).r#in.is_null() {
        fatal(b"out of memory\0".as_ptr() as *const ::core::ffi::c_char);
    }
    event_set(
        &raw mut (*tty).event_out,
        (*c).fd,
        EV_WRITE as ::core::ffi::c_short,
        Some(
            tty_write_callback
                as unsafe extern "C" fn(
                    ::core::ffi::c_int,
                    ::core::ffi::c_short,
                    *mut ::core::ffi::c_void,
                ) -> (),
        ),
        tty as *mut ::core::ffi::c_void,
    );
    (*tty).out = evbuffer_new() as *mut evbuffer;
    if (*tty).out.is_null() {
        fatal(b"out of memory\0".as_ptr() as *const ::core::ffi::c_char);
    }
    event_set(
        &raw mut (*tty).clipboard_timer,
        -1 as ::core::ffi::c_int,
        0 as ::core::ffi::c_short,
        Some(
            tty_clipboard_query_callback
                as unsafe extern "C" fn(
                    ::core::ffi::c_int,
                    ::core::ffi::c_short,
                    *mut ::core::ffi::c_void,
                ) -> (),
        ),
        tty as *mut ::core::ffi::c_void,
    );
    event_set(
        &raw mut (*tty).start_timer,
        -1 as ::core::ffi::c_int,
        0 as ::core::ffi::c_short,
        Some(
            tty_start_timer_callback
                as unsafe extern "C" fn(
                    ::core::ffi::c_int,
                    ::core::ffi::c_short,
                    *mut ::core::ffi::c_void,
                ) -> (),
        ),
        tty as *mut ::core::ffi::c_void,
    );
    event_set(
        &raw mut (*tty).timer,
        -1 as ::core::ffi::c_int,
        0 as ::core::ffi::c_short,
        Some(
            tty_timer_callback
                as unsafe extern "C" fn(
                    ::core::ffi::c_int,
                    ::core::ffi::c_short,
                    *mut ::core::ffi::c_void,
                ) -> (),
        ),
        tty as *mut ::core::ffi::c_void,
    );
    tty_start_tty(tty);
    tty_keys_build(tty);
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn tty_start_timer_callback(
    mut fd: ::core::ffi::c_int,
    mut events: ::core::ffi::c_short,
    mut data: *mut ::core::ffi::c_void,
) {
    let mut tty: *mut tty = data as *mut tty;
    let mut c: *mut client = (*tty).client;
    log_debug(
        b"%s: start timer fired\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
    );
    if (*tty).flags & (TTY_HAVEDA | TTY_HAVEDA2 | TTY_HAVEXDA) == 0 as ::core::ffi::c_int
    {
        tty_update_features(tty);
    }
    (*tty).flags |= TTY_ALL_REQUEST_FLAGS;
    (*tty).flags &= !(TTY_WAITBG | TTY_WAITFG);
}
unsafe extern "C" fn tty_start_start_timer(mut tty: *mut tty) {
    let mut c: *mut client = (*tty).client;
    let mut tv: timeval = timeval {
        tv_sec: TTY_QUERY_TIMEOUT as __time_t,
        tv_usec: 0,
    };
    log_debug(
        b"%s: start timer started\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
    );
    event_del(&raw mut (*tty).start_timer);
    event_add(&raw mut (*tty).start_timer, &raw mut tv);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_start_tty(mut tty: *mut tty) {
    let mut c: *mut client = (*tty).client;
    let mut tio: termios = termios {
        c_iflag: 0,
        c_oflag: 0,
        c_cflag: 0,
        c_lflag: 0,
        c_line: 0,
        c_cc: [0; 32],
        c2rust_unnamed: C2Rust_Unnamed_2 { __ispeed: 0 },
        c2rust_unnamed_0: C2Rust_Unnamed_1 { __ospeed: 0 },
    };
    let mut i: u_int = 0;
    setblocking((*c).fd, 0 as ::core::ffi::c_int);
    event_add(&raw mut (*tty).event_in, ::core::ptr::null::<timeval>());
    memcpy(
        &raw mut tio as *mut ::core::ffi::c_void,
        &raw mut (*tty).tio as *const ::core::ffi::c_void,
        ::core::mem::size_of::<termios>(),
    );
    tio.c_iflag
        &= !(IXON | IXOFF | ICRNL | INLCR | IGNCR | IMAXBEL | ISTRIP) as tcflag_t;
    tio.c_iflag |= IGNBRK as tcflag_t;
    tio.c_oflag &= !(OPOST | ONLCR | OCRNL | ONLRET) as tcflag_t;
    tio.c_lflag
        &= !(IEXTEN | ICANON | ECHO | ECHOE | ECHONL | ECHOCTL | ECHOPRT | ECHOKE | ISIG)
            as tcflag_t;
    tio.c_cc[VMIN as usize] = 1 as cc_t;
    tio.c_cc[VTIME as usize] = 0 as cc_t;
    if tcsetattr((*c).fd, TCSANOW, &raw mut tio as *const termios)
        == 0 as ::core::ffi::c_int
    {
        tcflush((*c).fd, TCOFLUSH);
    }
    if options_get_number(
        global_options,
        b"clear-on-attach\0".as_ptr() as *const ::core::ffi::c_char,
    ) != 0
    {
        tty_putcode(tty, tty_code_code::TTYC_SMCUP);
        tty_putcode(tty, tty_code_code::TTYC_CLEAR);
    } else {
        tty_putcode_ii(
            tty,
            tty_code_code::TTYC_CSR,
            0 as ::core::ffi::c_int,
            (*tty).sy.wrapping_sub(1 as u_int) as ::core::ffi::c_int,
        );
        tty_putcode_ii(
            tty,
            tty_code_code::TTYC_CUP,
            0 as ::core::ffi::c_int,
            (*tty).sy.wrapping_sub(1 as u_int) as ::core::ffi::c_int,
        );
        if tty_term_has((*tty).term, tty_code_code::TTYC_INDN) != 0 {
            tty_putcode_i(
                tty,
                tty_code_code::TTYC_INDN,
                (*tty).sy.wrapping_add(1 as u_int) as ::core::ffi::c_int,
            );
        } else if tty_term_has((*tty).term, tty_code_code::TTYC_IND) != 0 {
            i = 0 as u_int;
            while i < (*tty).sy.wrapping_add(1 as u_int) {
                tty_putcode(tty, tty_code_code::TTYC_IND);
                i = i.wrapping_add(1);
            }
        } else {
            tty_putcode(tty, tty_code_code::TTYC_CLEAR);
        }
    }
    tty_putcode(tty, tty_code_code::TTYC_SMKX);
    if tty_acs_needed(tty) != 0 {
        log_debug(
            b"%s: using capabilities for ACS\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
        );
        tty_putcode(tty, tty_code_code::TTYC_ENACS);
    } else {
        log_debug(
            b"%s: using UTF-8 for ACS\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
        );
    }
    tty_putcode(tty, tty_code_code::TTYC_CNORM);
    if tty_term_has((*tty).term, tty_code_code::TTYC_KMOUS) != 0 {
        tty_puts(
            tty,
            b"\x1B[?1000l\x1B[?1002l\x1B[?1003l\0".as_ptr() as *const ::core::ffi::c_char,
        );
        tty_puts(
            tty,
            b"\x1B[?1006l\x1B[?1005l\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    if tty_term_has((*tty).term, tty_code_code::TTYC_ENBP) != 0 {
        tty_putcode(tty, tty_code_code::TTYC_ENBP);
    }
    if (*(*tty).term).flags & TERM_VT100LIKE != 0 {
        tty_puts(tty, b"\x1B[?2031h\x1B[?996n\0".as_ptr() as *const ::core::ffi::c_char);
    }
    tty_start_start_timer(tty);
    (*tty).flags |= TTY_STARTED;
    tty_invalidate(tty);
    if (*tty).ccolour != -1 as ::core::ffi::c_int {
        tty_force_cursor_colour(tty, -1 as ::core::ffi::c_int);
    }
    (*tty).mouse_drag_flag = 0 as ::core::ffi::c_int;
    (*tty).mouse_drag_update = None;
    (*tty).mouse_drag_release = None;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_send_requests(mut tty: *mut tty) {
    if !(*tty).flags & TTY_STARTED != 0 {
        return;
    }
    if (*(*tty).term).flags & TERM_VT100LIKE != 0 {
        if !(*tty).flags & TTY_HAVEDA != 0 {
            tty_puts(tty, b"\x1B[c\0".as_ptr() as *const ::core::ffi::c_char);
        }
        if !(*tty).flags & TTY_HAVEDA2 != 0 {
            tty_puts(tty, b"\x1B[>c\0".as_ptr() as *const ::core::ffi::c_char);
        }
        if !(*tty).flags & TTY_HAVEXDA != 0 {
            tty_puts(tty, b"\x1B[>q\0".as_ptr() as *const ::core::ffi::c_char);
        }
        if !(*tty).flags & TTY_HAVESYNC != 0 {
            tty_puts(tty, b"\x1B[?2026$p\0".as_ptr() as *const ::core::ffi::c_char);
        }
        tty_puts(
            tty,
            b"\x1B]10;?\x1B\\\x1B]11;?\x1B\\\0".as_ptr() as *const ::core::ffi::c_char,
        );
        (*tty).flags |= TTY_WAITBG | TTY_WAITFG;
    } else {
        (*tty).flags |= TTY_ALL_REQUEST_FLAGS;
    }
    (*tty).last_requests = time(::core::ptr::null_mut::<time_t>());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_repeat_requests(
    mut tty: *mut tty,
    mut force: ::core::ffi::c_int,
) {
    let mut c: *mut client = (*tty).client;
    let mut t: time_t = time(::core::ptr::null_mut::<time_t>());
    let mut n: u_int = (t - (*tty).last_requests) as u_int;
    if !(*tty).flags & TTY_STARTED != 0 {
        return;
    }
    if force == 0 && n <= TTY_REQUEST_LIMIT as u_int {
        log_debug(
            b"%s: not repeating requests (%u seconds)\0".as_ptr()
                as *const ::core::ffi::c_char,
            (*c).name,
            n,
        );
        return;
    }
    log_debug(
        b"%s: %srepeating requests (%u seconds)\0".as_ptr()
            as *const ::core::ffi::c_char,
        (*c).name,
        if force != 0 {
            b"(force) \0".as_ptr() as *const ::core::ffi::c_char
        } else {
            b"\0".as_ptr() as *const ::core::ffi::c_char
        },
        n,
    );
    (*tty).last_requests = t;
    if (*(*tty).term).flags & TERM_VT100LIKE != 0 {
        tty_puts(
            tty,
            b"\x1B]10;?\x1B\\\x1B]11;?\x1B\\\0".as_ptr() as *const ::core::ffi::c_char,
        );
        (*tty).flags |= TTY_WAITBG | TTY_WAITFG;
    }
    tty_start_start_timer(tty);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_stop_tty(mut tty: *mut tty) {
    let mut c: *mut client = (*tty).client;
    let mut ws: winsize = winsize {
        ws_row: 0,
        ws_col: 0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    if (*tty).flags & TTY_STARTED == 0 {
        return;
    }
    (*tty).flags &= !TTY_STARTED;
    event_del(&raw mut (*tty).start_timer);
    event_del(&raw mut (*tty).clipboard_timer);
    event_del(&raw mut (*tty).timer);
    (*tty).flags &= !TTY_BLOCK;
    event_del(&raw mut (*tty).event_in);
    event_del(&raw mut (*tty).event_out);
    if ioctl((*c).fd, TIOCGWINSZ as ::core::ffi::c_ulong, &raw mut ws)
        == -1 as ::core::ffi::c_int
    {
        return;
    }
    if tcsetattr((*c).fd, TCSANOW, &raw mut (*tty).tio as *const termios)
        == -1 as ::core::ffi::c_int
    {
        return;
    }
    tty_raw(
        tty,
        tty_term_string_ii(
            (*tty).term,
            tty_code_code::TTYC_CSR,
            0 as ::core::ffi::c_int,
            ws.ws_row as ::core::ffi::c_int - 1 as ::core::ffi::c_int,
        ),
    );
    if tty_acs_needed(tty) != 0 {
        tty_raw(tty, tty_term_string((*tty).term, tty_code_code::TTYC_RMACS));
    }
    tty_raw(tty, tty_term_string((*tty).term, tty_code_code::TTYC_SGR0));
    tty_raw(tty, tty_term_string((*tty).term, tty_code_code::TTYC_RMKX));
    if options_get_number(
        global_options,
        b"clear-on-attach\0".as_ptr() as *const ::core::ffi::c_char,
    ) != 0
    {
        tty_raw(tty, tty_term_string((*tty).term, tty_code_code::TTYC_CLEAR));
    }
    if (*tty).cstyle.0 != screen_cursor_style::SCREEN_CURSOR_DEFAULT.0 {
        if tty_term_has((*tty).term, tty_code_code::TTYC_SE) != 0 {
            tty_raw(tty, tty_term_string((*tty).term, tty_code_code::TTYC_SE));
        } else if tty_term_has((*tty).term, tty_code_code::TTYC_SS) != 0 {
            tty_raw(
                tty,
                tty_term_string_i(
                    (*tty).term,
                    tty_code_code::TTYC_SS,
                    0 as ::core::ffi::c_int,
                ),
            );
        }
    }
    if (*tty).ccolour != -1 as ::core::ffi::c_int {
        tty_raw(tty, tty_term_string((*tty).term, tty_code_code::TTYC_CR));
    }
    tty_raw(tty, tty_term_string((*tty).term, tty_code_code::TTYC_CNORM));
    if tty_term_has((*tty).term, tty_code_code::TTYC_KMOUS) != 0 {
        tty_raw(
            tty,
            b"\x1B[?1000l\x1B[?1002l\x1B[?1003l\0".as_ptr() as *const ::core::ffi::c_char,
        );
        tty_raw(tty, b"\x1B[?1006l\x1B[?1005l\0".as_ptr() as *const ::core::ffi::c_char);
    }
    if tty_term_has((*tty).term, tty_code_code::TTYC_DSBP) != 0 {
        tty_raw(tty, tty_term_string((*tty).term, tty_code_code::TTYC_DSBP));
    }
    if (*(*tty).term).flags & TERM_VT100LIKE != 0 {
        tty_raw(tty, b"\x1B[?7727l\0".as_ptr() as *const ::core::ffi::c_char);
    }
    tty_raw(tty, tty_term_string((*tty).term, tty_code_code::TTYC_DSFCS));
    tty_raw(tty, tty_term_string((*tty).term, tty_code_code::TTYC_DSEKS));
    if (*(*tty).term).flags & TERM_DECSLRM != 0 {
        tty_raw(tty, tty_term_string((*tty).term, tty_code_code::TTYC_DSMG));
    }
    if options_get_number(
        global_options,
        b"clear-on-attach\0".as_ptr() as *const ::core::ffi::c_char,
    ) != 0
    {
        tty_raw(tty, tty_term_string((*tty).term, tty_code_code::TTYC_RMCUP));
    } else {
        tty_raw(tty, tty_term_string((*tty).term, tty_code_code::TTYC_CLEAR));
    }
    if (*(*tty).term).flags & TERM_VT100LIKE != 0 {
        tty_raw(tty, b"\x1B[?2031l\0".as_ptr() as *const ::core::ffi::c_char);
    }
    setblocking((*c).fd, 1 as ::core::ffi::c_int);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_close(mut tty: *mut tty) {
    if event_initialized(&raw mut (*tty).key_timer as *const event) != 0 {
        event_del(&raw mut (*tty).key_timer);
    }
    tty_stop_tty(tty);
    if (*tty).flags & TTY_OPENED != 0 {
        evbuffer_free((*tty).r#in);
        event_del(&raw mut (*tty).event_in);
        evbuffer_free((*tty).out);
        event_del(&raw mut (*tty).event_out);
        tty_term_free((*tty).term);
        tty_keys_free(tty);
        (*tty).flags &= !TTY_OPENED;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_free(mut tty: *mut tty) {
    tty_close(tty);
    free((*tty).r.ranges as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_update_features(mut tty: *mut tty) {
    let mut c: *mut client = (*tty).client;
    if tty_apply_features((*tty).term) != 0 {
        tty_term_apply_overrides((*tty).term);
    }
    if (*(*tty).term).flags & TERM_DECSLRM != 0 {
        tty_putcode(tty, tty_code_code::TTYC_ENMG);
    }
    if options_get_number(
        global_options,
        b"extended-keys\0".as_ptr() as *const ::core::ffi::c_char,
    ) != 0
    {
        tty_puts(tty, tty_term_string((*tty).term, tty_code_code::TTYC_ENEKS));
    }
    if options_get_number(
        global_options,
        b"focus-events\0".as_ptr() as *const ::core::ffi::c_char,
    ) != 0
    {
        tty_puts(tty, tty_term_string((*tty).term, tty_code_code::TTYC_ENFCS));
    }
    if (*(*tty).term).flags & TERM_VT100LIKE != 0 {
        tty_puts(tty, b"\x1B[?7727h\0".as_ptr() as *const ::core::ffi::c_char);
    }
    server_redraw_client(c);
    tty_invalidate(tty);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_raw(mut tty: *mut tty, mut s: *const ::core::ffi::c_char) {
    let mut c: *mut client = (*tty).client;
    let mut n: ssize_t = 0;
    let mut slen: ssize_t = 0;
    let mut i: u_int = 0;
    slen = strlen(s) as ssize_t;
    i = 0 as u_int;
    while i < 5 as u_int {
        n = write((*c).fd, s as *const ::core::ffi::c_void, slen as size_t);
        if n >= 0 as ssize_t {
            s = s.offset(n as isize);
            slen -= n;
            if slen == 0 as ssize_t {
                break;
            }
        } else if n == -1 as ssize_t && *__errno_location() != EAGAIN {
            break;
        }
        usleep(100 as __useconds_t);
        i = i.wrapping_add(1);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_putcode(mut tty: *mut tty, mut code: tty_code_code) {
    tty_puts(tty, tty_term_string((*tty).term, code));
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_putcode_i(
    mut tty: *mut tty,
    mut code: tty_code_code,
    mut a: ::core::ffi::c_int,
) {
    if a < 0 as ::core::ffi::c_int {
        return;
    }
    tty_puts(tty, tty_term_string_i((*tty).term, code, a));
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_putcode_ii(
    mut tty: *mut tty,
    mut code: tty_code_code,
    mut a: ::core::ffi::c_int,
    mut b: ::core::ffi::c_int,
) {
    if a < 0 as ::core::ffi::c_int || b < 0 as ::core::ffi::c_int {
        return;
    }
    tty_puts(tty, tty_term_string_ii((*tty).term, code, a, b));
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_putcode_iii(
    mut tty: *mut tty,
    mut code: tty_code_code,
    mut a: ::core::ffi::c_int,
    mut b: ::core::ffi::c_int,
    mut c: ::core::ffi::c_int,
) {
    if a < 0 as ::core::ffi::c_int || b < 0 as ::core::ffi::c_int
        || c < 0 as ::core::ffi::c_int
    {
        return;
    }
    tty_puts(tty, tty_term_string_iii((*tty).term, code, a, b, c));
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_putcode_s(
    mut tty: *mut tty,
    mut code: tty_code_code,
    mut a: *const ::core::ffi::c_char,
) {
    if !a.is_null() {
        tty_puts(tty, tty_term_string_s((*tty).term, code, a));
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_putcode_ss(
    mut tty: *mut tty,
    mut code: tty_code_code,
    mut a: *const ::core::ffi::c_char,
    mut b: *const ::core::ffi::c_char,
) {
    if !a.is_null() && !b.is_null() {
        tty_puts(tty, tty_term_string_ss((*tty).term, code, a, b));
    }
}
unsafe extern "C" fn tty_add(
    mut tty: *mut tty,
    mut buf: *const ::core::ffi::c_char,
    mut len: size_t,
) {
    let mut c: *mut client = (*tty).client;
    if (*tty).flags & TTY_BLOCK != 0 {
        (*tty).discarded = (*tty).discarded.wrapping_add(len);
        return;
    }
    evbuffer_add((*tty).out, buf as *const ::core::ffi::c_void, len);
    log_debug(
        b"%s: %.*s\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        len as ::core::ffi::c_int,
        buf,
    );
    (*c).written = (*c).written.wrapping_add(len);
    if tty_log_fd != -1 as ::core::ffi::c_int {
        write(tty_log_fd, buf as *const ::core::ffi::c_void, len);
    }
    if (*tty).flags & TTY_STARTED != 0
        && event_pending(
            &raw mut (*tty).event_out as *const event,
            EV_WRITE as ::core::ffi::c_short,
            ::core::ptr::null_mut::<timeval>(),
        ) == 0
    {
        event_add(&raw mut (*tty).event_out, ::core::ptr::null::<timeval>());
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_puts(mut tty: *mut tty, mut s: *const ::core::ffi::c_char) {
    if *s as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        tty_add(tty, s, strlen(s));
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_putc(mut tty: *mut tty, mut ch: u_char) {
    let mut acs: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    if (*(*tty).term).flags & TERM_NOAM != 0
        && ch as ::core::ffi::c_int >= 0x20 as ::core::ffi::c_int
        && ch as ::core::ffi::c_int != 0x7f as ::core::ffi::c_int
        && (*tty).cy == (*tty).sy.wrapping_sub(1 as u_int)
        && (*tty).cx.wrapping_add(1 as u_int) >= (*tty).sx
    {
        return;
    }
    if (*tty).cell.attr as ::core::ffi::c_int & GRID_ATTR_CHARSET != 0 {
        acs = tty_acs_get(tty, ch);
        if !acs.is_null() {
            tty_add(tty, acs, strlen(acs));
        } else {
            tty_add(tty, &raw mut ch as *const ::core::ffi::c_char, 1 as size_t);
        }
    } else {
        tty_add(tty, &raw mut ch as *const ::core::ffi::c_char, 1 as size_t);
    }
    if ch as ::core::ffi::c_int >= 0x20 as ::core::ffi::c_int
        && ch as ::core::ffi::c_int != 0x7f as ::core::ffi::c_int
    {
        if (*tty).cx >= (*tty).sx {
            (*tty).cx = 1 as u_int;
            if (*tty).cy != (*tty).rlower {
                (*tty).cy = (*tty).cy.wrapping_add(1);
            }
            if (*(*tty).term).flags & TERM_NOAM != 0 {
                tty_putcode_ii(
                    tty,
                    tty_code_code::TTYC_CUP,
                    (*tty).cy as ::core::ffi::c_int,
                    (*tty).cx as ::core::ffi::c_int,
                );
            }
        } else {
            (*tty).cx = (*tty).cx.wrapping_add(1);
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_putn(
    mut tty: *mut tty,
    mut buf: *const ::core::ffi::c_void,
    mut len: size_t,
    mut width: u_int,
) {
    if (*(*tty).term).flags & TERM_NOAM != 0
        && (*tty).cy == (*tty).sy.wrapping_sub(1 as u_int)
        && ((*tty).cx as size_t).wrapping_add(len) >= (*tty).sx as size_t
    {
        len = (*tty).sx.wrapping_sub((*tty).cx).wrapping_sub(1 as u_int) as size_t;
    }
    tty_add(tty, buf as *const ::core::ffi::c_char, len);
    if (*tty).cx.wrapping_add(width) > (*tty).sx {
        (*tty).cx = (*tty).cx.wrapping_add(width).wrapping_sub((*tty).sx);
        if (*tty).cx <= (*tty).sx {
            (*tty).cy = (*tty).cy.wrapping_add(1);
        } else {
            (*tty).cy = UINT_MAX as u_int;
            (*tty).cx = (*tty).cy;
        }
    } else {
        (*tty).cx = (*tty).cx.wrapping_add(width);
    };
}
unsafe extern "C" fn tty_set_italics(mut tty: *mut tty) {
    let mut s: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    if tty_term_has((*tty).term, tty_code_code::TTYC_SITM) != 0 {
        s = options_get_string(
            global_options,
            b"default-terminal\0".as_ptr() as *const ::core::ffi::c_char,
        );
        if strcmp(s, b"screen\0".as_ptr() as *const ::core::ffi::c_char)
            != 0 as ::core::ffi::c_int
            && strncmp(
                s,
                b"screen-\0".as_ptr() as *const ::core::ffi::c_char,
                7 as size_t,
            ) != 0 as ::core::ffi::c_int
        {
            tty_putcode(tty, tty_code_code::TTYC_SITM);
            return;
        }
    }
    tty_putcode(tty, tty_code_code::TTYC_SMSO);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_set_title(
    mut tty: *mut tty,
    mut title: *const ::core::ffi::c_char,
) {
    if tty_term_has((*tty).term, tty_code_code::TTYC_TSL) == 0
        || tty_term_has((*tty).term, tty_code_code::TTYC_FSL) == 0
    {
        return;
    }
    tty_putcode(tty, tty_code_code::TTYC_TSL);
    tty_puts(tty, title);
    tty_putcode(tty, tty_code_code::TTYC_FSL);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_set_path(
    mut tty: *mut tty,
    mut title: *const ::core::ffi::c_char,
) {
    if tty_term_has((*tty).term, tty_code_code::TTYC_SWD) == 0
        || tty_term_has((*tty).term, tty_code_code::TTYC_FSL) == 0
    {
        return;
    }
    tty_putcode(tty, tty_code_code::TTYC_SWD);
    tty_puts(tty, title);
    tty_putcode(tty, tty_code_code::TTYC_FSL);
}
unsafe extern "C" fn tty_force_cursor_colour(
    mut tty: *mut tty,
    mut c: ::core::ffi::c_int,
) {
    let mut r: u_char = 0;
    let mut g: u_char = 0;
    let mut b: u_char = 0;
    let mut s: [::core::ffi::c_char; 13] = [0; 13];
    if c != -1 as ::core::ffi::c_int {
        c = tty_map_theme_colour(tty, c);
        c = colour_force_rgb(c);
    }
    if c == (*tty).ccolour {
        return;
    }
    if c == -1 as ::core::ffi::c_int {
        tty_putcode(tty, tty_code_code::TTYC_CR);
    } else {
        colour_split_rgb(c, &raw mut r, &raw mut g, &raw mut b);
        xsnprintf(
            &raw mut s as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 13]>(),
            b"rgb:%02hhx/%02hhx/%02hhx\0".as_ptr() as *const ::core::ffi::c_char,
            r as ::core::ffi::c_int,
            g as ::core::ffi::c_int,
            b as ::core::ffi::c_int,
        );
        tty_putcode_s(
            tty,
            tty_code_code::TTYC_CS,
            &raw mut s as *mut ::core::ffi::c_char,
        );
    }
    (*tty).ccolour = c;
}
unsafe extern "C" fn tty_update_cursor(
    mut tty: *mut tty,
    mut mode: ::core::ffi::c_int,
    mut s: *mut screen,
) -> ::core::ffi::c_int {
    let mut cstyle: screen_cursor_style = screen_cursor_style::SCREEN_CURSOR_DEFAULT;
    let mut ccolour: ::core::ffi::c_int = 0;
    let mut changed: ::core::ffi::c_int = 0;
    let mut cmode: ::core::ffi::c_int = mode;
    if !s.is_null() {
        ccolour = (*s).ccolour;
        if (*s).ccolour == -1 as ::core::ffi::c_int {
            ccolour = (*s).default_ccolour;
        }
        tty_force_cursor_colour(tty, ccolour);
    }
    if !cmode & MODE_CURSOR != 0 {
        if (*tty).mode & MODE_CURSOR != 0 {
            tty_putcode(tty, tty_code_code::TTYC_CIVIS);
        }
        return cmode;
    }
    if s.is_null() {
        cstyle = (*tty).cstyle;
    } else {
        cstyle = (*s).cstyle;
        if cstyle.0 == screen_cursor_style::SCREEN_CURSOR_DEFAULT.0 {
            if !cmode & MODE_CURSOR_BLINKING_SET != 0 {
                if (*s).default_mode & MODE_CURSOR_BLINKING != 0 {
                    cmode |= MODE_CURSOR_BLINKING;
                } else {
                    cmode &= !MODE_CURSOR_BLINKING;
                }
            }
            cstyle = (*s).default_cstyle;
        }
    }
    changed = cmode ^ (*tty).mode;
    if changed & CURSOR_MODES == 0 as ::core::ffi::c_int && cstyle.0 == (*tty).cstyle.0 {
        return cmode;
    }
    tty_putcode(tty, tty_code_code::TTYC_CNORM);
    match cstyle {
        screen_cursor_style::SCREEN_CURSOR_DEFAULT => {
            if (*tty).cstyle.0 != screen_cursor_style::SCREEN_CURSOR_DEFAULT.0 {
                if tty_term_has((*tty).term, tty_code_code::TTYC_SE) != 0 {
                    tty_putcode(tty, tty_code_code::TTYC_SE);
                } else {
                    tty_putcode_i(tty, tty_code_code::TTYC_SS, 0 as ::core::ffi::c_int);
                }
            }
            if cmode & (MODE_CURSOR_BLINKING | MODE_CURSOR_VERY_VISIBLE) != 0 {
                tty_putcode(tty, tty_code_code::TTYC_CVVIS);
            }
        }
        screen_cursor_style::SCREEN_CURSOR_BLOCK => {
            if tty_term_has((*tty).term, tty_code_code::TTYC_SS) != 0 {
                if cmode & MODE_CURSOR_BLINKING != 0 {
                    tty_putcode_i(tty, tty_code_code::TTYC_SS, 1 as ::core::ffi::c_int);
                } else {
                    tty_putcode_i(tty, tty_code_code::TTYC_SS, 2 as ::core::ffi::c_int);
                }
            } else if cmode & MODE_CURSOR_BLINKING != 0 {
                tty_putcode(tty, tty_code_code::TTYC_CVVIS);
            }
        }
        screen_cursor_style::SCREEN_CURSOR_UNDERLINE => {
            if tty_term_has((*tty).term, tty_code_code::TTYC_SS) != 0 {
                if cmode & MODE_CURSOR_BLINKING != 0 {
                    tty_putcode_i(tty, tty_code_code::TTYC_SS, 3 as ::core::ffi::c_int);
                } else {
                    tty_putcode_i(tty, tty_code_code::TTYC_SS, 4 as ::core::ffi::c_int);
                }
            } else if cmode & MODE_CURSOR_BLINKING != 0 {
                tty_putcode(tty, tty_code_code::TTYC_CVVIS);
            }
        }
        screen_cursor_style::SCREEN_CURSOR_BAR => {
            if tty_term_has((*tty).term, tty_code_code::TTYC_SS) != 0 {
                if cmode & MODE_CURSOR_BLINKING != 0 {
                    tty_putcode_i(tty, tty_code_code::TTYC_SS, 5 as ::core::ffi::c_int);
                } else {
                    tty_putcode_i(tty, tty_code_code::TTYC_SS, 6 as ::core::ffi::c_int);
                }
            } else if cmode & MODE_CURSOR_BLINKING != 0 {
                tty_putcode(tty, tty_code_code::TTYC_CVVIS);
            }
        }
        _ => {}
    }
    (*tty).cstyle = cstyle;
    return cmode;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_update_mode(
    mut tty: *mut tty,
    mut mode: ::core::ffi::c_int,
    mut s: *mut screen,
) {
    let mut term: *mut tty_term = (*tty).term;
    let mut c: *mut client = (*tty).client;
    let mut changed: ::core::ffi::c_int = 0;
    if (*tty).flags & TTY_NOCURSOR != 0 {
        mode &= !MODE_CURSOR;
    }
    if tty_update_cursor(tty, mode, s) & MODE_CURSOR_BLINKING != 0 {
        mode |= MODE_CURSOR_BLINKING;
    } else {
        mode &= !MODE_CURSOR_BLINKING;
    }
    changed = mode ^ (*tty).mode;
    if log_get_level() != 0 as ::core::ffi::c_int && changed != 0 as ::core::ffi::c_int {
        log_debug(
            b"%s: current mode %s\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
            screen_mode_to_string((*tty).mode),
        );
        log_debug(
            b"%s: setting mode %s\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
            screen_mode_to_string(mode),
        );
    }
    if changed & ALL_MOUSE_MODES != 0
        && tty_term_has(term, tty_code_code::TTYC_KMOUS) != 0
    {
        tty_puts(
            tty,
            b"\x1B[?1006l\x1B[?1000l\x1B[?1002l\x1B[?1003l\0".as_ptr()
                as *const ::core::ffi::c_char,
        );
        if mode & ALL_MOUSE_MODES != 0 {
            tty_puts(tty, b"\x1B[?1006h\0".as_ptr() as *const ::core::ffi::c_char);
        }
        if mode & MODE_MOUSE_ALL != 0 {
            tty_puts(
                tty,
                b"\x1B[?1000h\x1B[?1002h\x1B[?1003h\0".as_ptr()
                    as *const ::core::ffi::c_char,
            );
        } else if mode & MODE_MOUSE_BUTTON != 0 {
            tty_puts(
                tty,
                b"\x1B[?1000h\x1B[?1002h\0".as_ptr() as *const ::core::ffi::c_char,
            );
        } else if mode & MODE_MOUSE_STANDARD != 0 {
            tty_puts(tty, b"\x1B[?1000h\0".as_ptr() as *const ::core::ffi::c_char);
        }
    }
    (*tty).mode = mode;
}
unsafe extern "C" fn tty_emulate_repeat(
    mut tty: *mut tty,
    mut code: tty_code_code,
    mut code1: tty_code_code,
    mut n: u_int,
) {
    if tty_term_has((*tty).term, code) != 0 {
        tty_putcode_i(tty, code, n as ::core::ffi::c_int);
    } else {
        loop {
            let c2rust_fresh0 = n;
            n = n.wrapping_sub(1);
            if c2rust_fresh0 <= 0 as u_int {
                break;
            }
            tty_putcode(tty, code1);
        }
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_repeat_space(mut tty: *mut tty, mut n: u_int) {
    static mut s: [::core::ffi::c_char; 500] = [0; 500];
    if *(&raw mut s as *mut ::core::ffi::c_char) as ::core::ffi::c_int
        != ' ' as ::core::ffi::c_int
    {
        memset(
            &raw mut s as *mut ::core::ffi::c_char as *mut ::core::ffi::c_void,
            ' ' as ::core::ffi::c_int,
            ::core::mem::size_of::<[::core::ffi::c_char; 500]>(),
        );
    }
    while n as usize > ::core::mem::size_of::<[::core::ffi::c_char; 500]>() {
        tty_putn(
            tty,
            &raw mut s as *mut ::core::ffi::c_char as *const ::core::ffi::c_void,
            ::core::mem::size_of::<[::core::ffi::c_char; 500]>(),
            ::core::mem::size_of::<[::core::ffi::c_char; 500]>() as u_int,
        );
        n = (n as usize)
            .wrapping_sub(::core::mem::size_of::<[::core::ffi::c_char; 500]>() as usize)
            as u_int;
    }
    if n != 0 as u_int {
        tty_putn(
            tty,
            &raw mut s as *mut ::core::ffi::c_char as *const ::core::ffi::c_void,
            n as size_t,
            n,
        );
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_window_bigger(mut tty: *mut tty) -> ::core::ffi::c_int {
    let mut c: *mut client = (*tty).client;
    let mut w: *mut window = (*(*(*c).session).curw).window;
    return ((*tty).sx < (*w).sx || (*tty).sy.wrapping_sub(status_line_size(c)) < (*w).sy)
        as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_window_offset(
    mut tty: *mut tty,
    mut ox: *mut u_int,
    mut oy: *mut u_int,
    mut sx: *mut u_int,
    mut sy: *mut u_int,
) -> ::core::ffi::c_int {
    *ox = (*tty).oox;
    *oy = (*tty).ooy;
    *sx = (*tty).osx;
    *sy = (*tty).osy;
    return (*tty).oflag;
}
unsafe extern "C" fn tty_window_offset1(
    mut tty: *mut tty,
    mut ox: *mut u_int,
    mut oy: *mut u_int,
    mut sx: *mut u_int,
    mut sy: *mut u_int,
) -> ::core::ffi::c_int {
    let mut c: *mut client = (*tty).client;
    let mut w: *mut window = (*(*(*c).session).curw).window;
    let mut wp: *mut window_pane = (*w).active;
    let mut cx: u_int = 0;
    let mut cy: u_int = 0;
    let mut lines: u_int = 0;
    lines = status_line_size(c);
    if (*tty).sx >= (*w).sx && (*tty).sy.wrapping_sub(lines) >= (*w).sy {
        *ox = 0 as u_int;
        *oy = 0 as u_int;
        *sx = (*w).sx;
        *sy = (*w).sy;
        (*c).pan_window = NULL;
        return 0 as ::core::ffi::c_int;
    }
    *sx = (*tty).sx;
    *sy = (*tty).sy.wrapping_sub(lines);
    if (*c).pan_window == w as *mut ::core::ffi::c_void {
        if *sx >= (*w).sx {
            (*c).pan_ox = 0 as u_int;
        } else if (*c).pan_ox.wrapping_add(*sx) > (*w).sx {
            (*c).pan_ox = (*w).sx.wrapping_sub(*sx);
        }
        *ox = (*c).pan_ox;
        if *sy >= (*w).sy {
            (*c).pan_oy = 0 as u_int;
        } else if (*c).pan_oy.wrapping_add(*sy) > (*w).sy {
            (*c).pan_oy = (*w).sy.wrapping_sub(*sy);
        }
        *oy = (*c).pan_oy;
        return 1 as ::core::ffi::c_int;
    }
    if !(*(*wp).screen).mode & MODE_CURSOR != 0 {
        *ox = 0 as u_int;
        *oy = 0 as u_int;
    } else {
        cx = ((*wp).xoff as u_int).wrapping_add((*(*wp).screen).cx);
        cy = ((*wp).yoff as u_int).wrapping_add((*(*wp).screen).cy);
        if cx < *sx {
            *ox = 0 as u_int;
        } else if cx > (*w).sx.wrapping_sub(*sx) {
            *ox = (*w).sx.wrapping_sub(*sx);
        } else {
            *ox = cx.wrapping_sub((*sx).wrapping_div(2 as u_int));
        }
        if cy < *sy {
            *oy = 0 as u_int;
        } else if cy > (*w).sy.wrapping_sub(*sy) {
            *oy = (*w).sy.wrapping_sub(*sy);
        } else {
            *oy = cy.wrapping_sub(*sy).wrapping_add(1 as u_int);
        }
    }
    (*c).pan_window = NULL;
    return 1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_update_window_offset(mut w: *mut window) {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    c = clients.tqh_first;
    while !c.is_null() {
        if !(*c).session.is_null() && !(*(*c).session).curw.is_null()
            && (*(*(*c).session).curw).window == w
        {
            tty_update_client_offset(c);
        }
        c = (*c).entry.tqe_next;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_update_client_offset(mut c: *mut client) {
    let mut ox: u_int = 0;
    let mut oy: u_int = 0;
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    if !(*c).flags & CLIENT_TERMINAL as uint64_t != 0 {
        return;
    }
    (*c).tty.oflag = tty_window_offset1(
        &raw mut (*c).tty,
        &raw mut ox,
        &raw mut oy,
        &raw mut sx,
        &raw mut sy,
    );
    if ox == (*c).tty.oox && oy == (*c).tty.ooy && sx == (*c).tty.osx
        && sy == (*c).tty.osy
    {
        return;
    }
    log_debug(
        b"%s: %s offset has changed (%u,%u %ux%u -> %u,%u %ux%u)\0".as_ptr()
            as *const ::core::ffi::c_char,
        b"tty_update_client_offset\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        (*c).tty.oox,
        (*c).tty.ooy,
        (*c).tty.osx,
        (*c).tty.osy,
        ox,
        oy,
        sx,
        sy,
    );
    (*c).tty.oox = ox;
    (*c).tty.ooy = oy;
    (*c).tty.osx = sx;
    (*c).tty.osy = sy;
    (*c).flags |= (CLIENT_REDRAWWINDOW | CLIENT_REDRAWSTATUS) as uint64_t;
}
unsafe extern "C" fn tty_large_region(
    mut tty: *mut tty,
    mut ctx: *const tty_ctx,
) -> ::core::ffi::c_int {
    return ((*ctx).orlower.wrapping_sub((*ctx).orupper)
        >= (*ctx).sy.wrapping_div(2 as u_int)) as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_fake_bce(
    mut tty: *const tty,
    mut gc: *const grid_cell,
    mut bg: u_int,
) -> ::core::ffi::c_int {
    if tty_term_flag((*tty).term, tty_code_code::TTYC_BCE) != 0 {
        return 0 as ::core::ffi::c_int;
    }
    if !(bg == 8 as u_int || bg == 9 as u_int)
        || !((*gc).bg == 8 as ::core::ffi::c_int || (*gc).bg == 9 as ::core::ffi::c_int)
    {
        return 1 as ::core::ffi::c_int;
    }
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn tty_redraw_region(mut tty: *mut tty, mut ctx: *const tty_ctx) {
    let mut c: *mut client = (*tty).client;
    let mut i: u_int = 0;
    if tty_large_region(tty, ctx) != 0 || (*ctx).flags & TTY_CTX_PANE_OBSCURED != 0 {
        log_debug(
            b"%s: %s large region redraw\0".as_ptr() as *const ::core::ffi::c_char,
            b"tty_redraw_region\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
        );
        (*ctx).redraw_cb.expect("non-null function pointer")(ctx);
        return;
    }
    log_debug(
        b"%s: %s small region redraw (%u-%u)\0".as_ptr() as *const ::core::ffi::c_char,
        b"tty_redraw_region\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        (*ctx).orupper,
        (*ctx).orlower,
    );
    i = (*ctx).orupper;
    while i <= (*ctx).orlower {
        tty_draw_pane(tty, ctx, i);
        i = i.wrapping_add(1);
    }
}
unsafe extern "C" fn tty_is_visible(
    mut tty: *mut tty,
    mut ctx: *const tty_ctx,
    mut px: u_int,
    mut py: u_int,
    mut nx: u_int,
    mut ny: u_int,
) -> ::core::ffi::c_int {
    let mut xoff: u_int = ((*ctx).rxoff as u_int).wrapping_add(px);
    let mut yoff: u_int = ((*ctx).ryoff as u_int).wrapping_add(py);
    if !(*ctx).flags & TTY_CTX_WINDOW_BIGGER != 0 {
        return 1 as ::core::ffi::c_int;
    }
    if xoff.wrapping_add(nx) <= (*ctx).wox || xoff >= (*ctx).wox.wrapping_add((*ctx).wsx)
        || yoff.wrapping_add(ny) <= (*ctx).woy
        || yoff >= (*ctx).woy.wrapping_add((*ctx).wsy)
    {
        return 0 as ::core::ffi::c_int;
    }
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn tty_clamp_line(
    mut tty: *mut tty,
    mut ctx: *const tty_ctx,
    mut px: u_int,
    mut py: u_int,
    mut nx: u_int,
    mut i: *mut u_int,
    mut x: *mut u_int,
    mut rx: *mut u_int,
    mut ry: *mut u_int,
) -> ::core::ffi::c_int {
    let mut xoff: ::core::ffi::c_int = ((*ctx).rxoff as u_int).wrapping_add(px)
        as ::core::ffi::c_int;
    if tty_is_visible(tty, ctx, px, py, nx, 1 as u_int) == 0 {
        return 0 as ::core::ffi::c_int;
    }
    *ry = ((*ctx).yoff as u_int).wrapping_add(py).wrapping_sub((*ctx).woy);
    if xoff >= (*ctx).wox as ::core::ffi::c_int
        && (xoff as u_int).wrapping_add(nx) <= (*ctx).wox.wrapping_add((*ctx).wsx)
    {
        *i = 0 as u_int;
        *x = ((*ctx).xoff as u_int).wrapping_add(px).wrapping_sub((*ctx).wox);
        *rx = nx;
    } else if xoff < (*ctx).wox as ::core::ffi::c_int
        && (xoff as u_int).wrapping_add(nx) > (*ctx).wox.wrapping_add((*ctx).wsx)
    {
        *i = (*ctx).wox;
        *x = 0 as u_int;
        *rx = (*ctx).wsx;
    } else if xoff < (*ctx).wox as ::core::ffi::c_int {
        *i = (*ctx).wox.wrapping_sub(((*ctx).xoff as u_int).wrapping_add(px));
        *x = 0 as u_int;
        *rx = nx.wrapping_sub(*i);
    } else {
        *i = 0 as u_int;
        *x = ((*ctx).xoff as u_int).wrapping_add(px).wrapping_sub((*ctx).wox);
        *rx = (*ctx).wsx.wrapping_sub(*x);
    }
    if *rx > nx {
        fatalx(
            b"%s: x too big, %u > %u\0".as_ptr() as *const ::core::ffi::c_char,
            b"tty_clamp_line\0".as_ptr() as *const ::core::ffi::c_char,
            *rx,
            nx,
        );
    }
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn tty_clear_line(
    mut tty: *mut tty,
    mut defaults: *const grid_cell,
    mut py: u_int,
    mut px: u_int,
    mut nx: u_int,
    mut bg: u_int,
) {
    let mut c: *mut client = (*tty).client;
    let mut r: *mut visible_ranges = ::core::ptr::null_mut::<visible_ranges>();
    let mut rr: *mut visible_range = ::core::ptr::null_mut::<visible_range>();
    let mut i: u_int = 0;
    log_debug(
        b"%s: %s, %u at %u,%u\0".as_ptr() as *const ::core::ffi::c_char,
        b"tty_clear_line\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        nx,
        px,
        py,
    );
    if nx == 0 as u_int {
        return;
    }
    if (*c).overlay_check.is_none() && tty_fake_bce(tty, defaults, bg) == 0 {
        if px.wrapping_add(nx) >= (*tty).sx
            && tty_term_has((*tty).term, tty_code_code::TTYC_EL) != 0
        {
            tty_cursor(tty, px, py);
            tty_putcode(tty, tty_code_code::TTYC_EL);
            return;
        }
        if px == 0 as u_int && tty_term_has((*tty).term, tty_code_code::TTYC_EL1) != 0 {
            tty_cursor(tty, px.wrapping_add(nx).wrapping_sub(1 as u_int), py);
            tty_putcode(tty, tty_code_code::TTYC_EL1);
            return;
        }
        if tty_term_has((*tty).term, tty_code_code::TTYC_ECH) != 0 {
            tty_cursor(tty, px, py);
            tty_putcode_i(tty, tty_code_code::TTYC_ECH, nx as ::core::ffi::c_int);
            return;
        }
    }
    r = tty_check_overlay_range(tty, px, py, nx);
    i = 0 as u_int;
    while i < (*r).used {
        rr = (*r).ranges.offset(i as isize);
        if (*rr).nx != 0 as u_int {
            tty_cursor(tty, (*rr).px, py);
            tty_repeat_space(tty, (*rr).nx);
        }
        i = i.wrapping_add(1);
    }
}
unsafe extern "C" fn tty_clear_pane_line(
    mut tty: *mut tty,
    mut ctx: *const tty_ctx,
    mut py: u_int,
    mut px: u_int,
    mut nx: u_int,
    mut bg: u_int,
) {
    let mut c: *mut client = (*tty).client;
    let mut r: *mut visible_ranges = ::core::ptr::null_mut::<visible_ranges>();
    let mut ri: *mut visible_range = ::core::ptr::null_mut::<visible_range>();
    let mut i: u_int = 0;
    let mut l: u_int = 0;
    let mut x: u_int = 0;
    let mut rx: u_int = 0;
    let mut ry: u_int = 0;
    log_debug(
        b"%s: %s, %u at %u,%u\0".as_ptr() as *const ::core::ffi::c_char,
        b"tty_clear_pane_line\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        nx,
        px,
        py,
    );
    if tty_clamp_line(
        tty,
        ctx,
        px,
        py,
        nx,
        &raw mut l,
        &raw mut x,
        &raw mut rx,
        &raw mut ry,
    ) != 0
    {
        r = tty_check_overlay_range(tty, x, ry, rx);
        i = 0 as u_int;
        while i < (*r).used {
            ri = (*r).ranges.offset(i as isize);
            if (*ri).nx != 0 as u_int {
                tty_clear_line(
                    tty,
                    &raw const (*ctx).defaults,
                    ry,
                    (*ri).px,
                    (*ri).nx,
                    bg,
                );
            }
            i = i.wrapping_add(1);
        }
    }
}
unsafe extern "C" fn tty_clamp_area(
    mut tty: *mut tty,
    mut ctx: *const tty_ctx,
    mut px: u_int,
    mut py: u_int,
    mut nx: u_int,
    mut ny: u_int,
    mut i: *mut u_int,
    mut j: *mut u_int,
    mut x: *mut u_int,
    mut y: *mut u_int,
    mut rx: *mut u_int,
    mut ry: *mut u_int,
) -> ::core::ffi::c_int {
    let mut xoff: u_int = ((*ctx).rxoff as u_int).wrapping_add(px);
    let mut yoff: u_int = ((*ctx).ryoff as u_int).wrapping_add(py);
    if tty_is_visible(tty, ctx, px, py, nx, ny) == 0 {
        return 0 as ::core::ffi::c_int;
    }
    if xoff >= (*ctx).wox && xoff.wrapping_add(nx) <= (*ctx).wox.wrapping_add((*ctx).wsx)
    {
        *i = 0 as u_int;
        *x = ((*ctx).xoff as u_int).wrapping_add(px).wrapping_sub((*ctx).wox);
        *rx = nx;
    } else if xoff < (*ctx).wox
        && xoff.wrapping_add(nx) > (*ctx).wox.wrapping_add((*ctx).wsx)
    {
        *i = (*ctx).wox;
        *x = 0 as u_int;
        *rx = (*ctx).wsx;
    } else if xoff < (*ctx).wox {
        *i = (*ctx).wox.wrapping_sub(((*ctx).xoff as u_int).wrapping_add(px));
        *x = 0 as u_int;
        *rx = nx.wrapping_sub(*i);
    } else {
        *i = 0 as u_int;
        *x = ((*ctx).xoff as u_int).wrapping_add(px).wrapping_sub((*ctx).wox);
        *rx = (*ctx).wsx.wrapping_sub(*x);
    }
    if *rx > nx {
        fatalx(
            b"%s: x too big, %u > %u\0".as_ptr() as *const ::core::ffi::c_char,
            b"tty_clamp_area\0".as_ptr() as *const ::core::ffi::c_char,
            *rx,
            nx,
        );
    }
    if yoff >= (*ctx).woy && yoff.wrapping_add(ny) <= (*ctx).woy.wrapping_add((*ctx).wsy)
    {
        *j = 0 as u_int;
        *y = ((*ctx).yoff as u_int).wrapping_add(py).wrapping_sub((*ctx).woy);
        *ry = ny;
    } else if yoff < (*ctx).woy
        && yoff.wrapping_add(ny) > (*ctx).woy.wrapping_add((*ctx).wsy)
    {
        *j = (*ctx).woy;
        *y = 0 as u_int;
        *ry = (*ctx).wsy;
    } else if yoff < (*ctx).woy {
        *j = (*ctx).woy.wrapping_sub(((*ctx).yoff as u_int).wrapping_add(py));
        *y = 0 as u_int;
        *ry = ny.wrapping_sub(*j);
    } else {
        *j = 0 as u_int;
        *y = ((*ctx).yoff as u_int).wrapping_add(py).wrapping_sub((*ctx).woy);
        *ry = (*ctx).wsy.wrapping_sub(*y);
    }
    if *ry > ny {
        fatalx(
            b"%s: y too big, %u > %u\0".as_ptr() as *const ::core::ffi::c_char,
            b"tty_clamp_area\0".as_ptr() as *const ::core::ffi::c_char,
            *ry,
            ny,
        );
    }
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn tty_clear_area(
    mut tty: *mut tty,
    mut ctx: *const tty_ctx,
    mut py: u_int,
    mut ny: u_int,
    mut px: u_int,
    mut nx: u_int,
    mut bg: u_int,
) {
    let mut c: *mut client = (*tty).client;
    let mut defaults: *const grid_cell = &raw const (*ctx).defaults;
    let mut yy: u_int = 0;
    let mut tmp: [::core::ffi::c_char; 64] = [0; 64];
    log_debug(
        b"%s: %s, %u,%u at %u,%u\0".as_ptr() as *const ::core::ffi::c_char,
        b"tty_clear_area\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        nx,
        ny,
        px,
        py,
    );
    if nx == 0 as u_int || ny == 0 as u_int {
        return;
    }
    if (*c).overlay_check.is_none() && tty_fake_bce(tty, defaults, bg) == 0 {
        if px == 0 as u_int && px.wrapping_add(nx) >= (*tty).sx
            && py.wrapping_add(ny) >= (*tty).sy
            && tty_term_has((*tty).term, tty_code_code::TTYC_ED) != 0
        {
            tty_cursor(tty, 0 as u_int, py);
            tty_putcode(tty, tty_code_code::TTYC_ED);
            return;
        }
        if (*(*tty).term).flags & TERM_DECFRA != 0
            && !(bg == 8 as u_int || bg == 9 as u_int)
        {
            xsnprintf(
                &raw mut tmp as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
                b"\x1B[32;%u;%u;%u;%u$x\0".as_ptr() as *const ::core::ffi::c_char,
                py.wrapping_add(1 as u_int),
                px.wrapping_add(1 as u_int),
                py.wrapping_add(ny),
                px.wrapping_add(nx),
            );
            tty_puts(tty, &raw mut tmp as *mut ::core::ffi::c_char);
            return;
        }
        if px == 0 as u_int && px.wrapping_add(nx) >= (*tty).sx && ny > 2 as u_int
            && tty_term_has((*tty).term, tty_code_code::TTYC_CSR) != 0
            && tty_term_has((*tty).term, tty_code_code::TTYC_INDN) != 0
        {
            tty_region(tty, py, py.wrapping_add(ny).wrapping_sub(1 as u_int));
            tty_margin_off(tty);
            tty_putcode_i(tty, tty_code_code::TTYC_INDN, ny as ::core::ffi::c_int);
            return;
        }
        if nx > 2 as u_int && ny > 2 as u_int
            && tty_term_has((*tty).term, tty_code_code::TTYC_CSR) != 0
            && (*(*tty).term).flags & TERM_DECSLRM != 0
            && tty_term_has((*tty).term, tty_code_code::TTYC_INDN) != 0
        {
            tty_region(tty, py, py.wrapping_add(ny).wrapping_sub(1 as u_int));
            tty_margin(tty, px, px.wrapping_add(nx).wrapping_sub(1 as u_int));
            tty_putcode_i(tty, tty_code_code::TTYC_INDN, ny as ::core::ffi::c_int);
            return;
        }
    }
    yy = py;
    while yy < py.wrapping_add(ny) {
        tty_clear_line(tty, defaults, yy, px, nx, bg);
        yy = yy.wrapping_add(1);
    }
}
unsafe extern "C" fn tty_clear_pane_area(
    mut tty: *mut tty,
    mut ctx: *const tty_ctx,
    mut py: u_int,
    mut ny: u_int,
    mut px: u_int,
    mut nx: u_int,
    mut bg: u_int,
) {
    let mut i: u_int = 0;
    let mut j: u_int = 0;
    let mut x: u_int = 0;
    let mut y: u_int = 0;
    let mut rx: u_int = 0;
    let mut ry: u_int = 0;
    if tty_clamp_area(
        tty,
        ctx,
        px,
        py,
        nx,
        ny,
        &raw mut i,
        &raw mut j,
        &raw mut x,
        &raw mut y,
        &raw mut rx,
        &raw mut ry,
    ) != 0
    {
        tty_clear_area(tty, ctx, y, ry, x, rx, bg);
    }
}
unsafe extern "C" fn tty_draw_pane(
    mut tty: *mut tty,
    mut ctx: *const tty_ctx,
    mut py: u_int,
) {
    let mut s: *mut screen = (*ctx).s;
    let mut nx: u_int = (*ctx).sx;
    let mut i: u_int = 0;
    let mut x: u_int = 0;
    let mut rx: u_int = 0;
    let mut ry: u_int = 0;
    let mut j: u_int = 0;
    let mut r: *mut visible_ranges = ::core::ptr::null_mut::<visible_ranges>();
    let mut rr: *mut visible_range = ::core::ptr::null_mut::<visible_range>();
    log_debug(
        b"%s: %s %u\0".as_ptr() as *const ::core::ffi::c_char,
        b"tty_draw_pane\0".as_ptr() as *const ::core::ffi::c_char,
        (*(*tty).client).name,
        py,
    );
    if !(*ctx).flags & TTY_CTX_WINDOW_BIGGER != 0 {
        r = tty_check_overlay_range(
            tty,
            (*ctx).xoff as u_int,
            ((*ctx).yoff as u_int).wrapping_add(py),
            nx,
        );
        j = 0 as u_int;
        while j < (*r).used {
            rr = (*r).ranges.offset(j as isize);
            if (*rr).nx != 0 as u_int {
                tty_draw_line(
                    tty,
                    s,
                    (*rr).px.wrapping_sub((*ctx).xoff as u_int),
                    py,
                    (*rr).nx,
                    (*rr).px,
                    ((*ctx).yoff as u_int).wrapping_add(py),
                    &raw const (*ctx).style_ctx,
                );
            }
            j = j.wrapping_add(1);
        }
        return;
    }
    if tty_clamp_line(
        tty,
        ctx,
        0 as u_int,
        py,
        nx,
        &raw mut i,
        &raw mut x,
        &raw mut rx,
        &raw mut ry,
    ) != 0
    {
        r = tty_check_overlay_range(tty, x, ry, rx);
        j = 0 as u_int;
        while j < (*r).used {
            rr = (*r).ranges.offset(j as isize);
            if (*rr).nx != 0 as u_int {
                tty_draw_line(
                    tty,
                    s,
                    i.wrapping_add((*rr).px).wrapping_sub(x),
                    py,
                    (*rr).nx,
                    (*rr).px,
                    ry,
                    &raw const (*ctx).style_ctx,
                );
            }
            j = j.wrapping_add(1);
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_redrawline(mut tty: *mut tty, mut ctx: *const tty_ctx) {
    let mut i: u_int = 0;
    let mut x: u_int = 0;
    let mut rx: u_int = 0;
    let mut ry: u_int = 0;
    let mut j: u_int = 0;
    let mut r: *mut visible_ranges = ::core::ptr::null_mut::<visible_ranges>();
    let mut rr: *mut visible_range = ::core::ptr::null_mut::<visible_range>();
    if tty_clamp_line(
        tty,
        ctx,
        (*ctx).ocx,
        (*ctx).ocy,
        (*ctx).c2rust_unnamed.n,
        &raw mut i,
        &raw mut x,
        &raw mut rx,
        &raw mut ry,
    ) != 0
    {
        r = tty_check_overlay_range(tty, x, ry, rx);
        j = 0 as u_int;
        while j < (*r).used {
            rr = (*r).ranges.offset(j as isize);
            if (*rr).nx != 0 as u_int {
                tty_draw_line(
                    tty,
                    (*ctx).s,
                    (*ctx).ocx.wrapping_add(i).wrapping_add((*rr).px).wrapping_sub(x),
                    (*ctx).ocy,
                    (*rr).nx,
                    (*rr).px,
                    ry,
                    &raw const (*ctx).style_ctx,
                );
            }
            j = j.wrapping_add(1);
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_check_codeset(
    mut tty: *mut tty,
    mut gc: *const grid_cell,
) -> *const grid_cell {
    static mut new: grid_cell = grid_cell {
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
    let mut c: ::core::ffi::c_int = 0;
    if (*gc).data.size as ::core::ffi::c_int == 1 as ::core::ffi::c_int
        && (*(&raw const (*gc).data.data as *const u_char) as ::core::ffi::c_int)
            < 0x7f as ::core::ffi::c_int
    {
        return gc;
    }
    if (*gc).flags as ::core::ffi::c_int & GRID_FLAG_TAB != 0 {
        return gc;
    }
    if (*(*tty).client).flags & CLIENT_UTF8 as uint64_t != 0 {
        return gc;
    }
    memcpy(
        &raw mut new as *mut ::core::ffi::c_void,
        gc as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    c = tty_acs_reverse_get(
        tty,
        &raw const (*gc).data.data as *const u_char as *const ::core::ffi::c_char,
        (*gc).data.size as size_t,
    );
    if c != -1 as ::core::ffi::c_int {
        utf8_set(&raw mut new.data, c as u_char);
        new.attr = (new.attr as ::core::ffi::c_int | GRID_ATTR_CHARSET) as u_short;
        return &raw mut new;
    }
    new.data.size = (*gc).data.width;
    if new.data.size as ::core::ffi::c_int > UTF8_SIZE {
        new.data.size = UTF8_SIZE as u_char;
    }
    memset(
        &raw mut new.data.data as *mut u_char as *mut ::core::ffi::c_void,
        '_' as ::core::ffi::c_int,
        new.data.size as size_t,
    );
    return &raw mut new;
}
unsafe extern "C" fn tty_check_overlay(
    mut tty: *mut tty,
    mut px: u_int,
    mut py: u_int,
) -> ::core::ffi::c_int {
    let mut r: *mut visible_ranges = ::core::ptr::null_mut::<visible_ranges>();
    r = tty_check_overlay_range(tty, px, py, 1 as u_int);
    return (server_client_ranges_is_empty(r) == 0) as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_check_overlay_range(
    mut tty: *mut tty,
    mut px: u_int,
    mut py: u_int,
    mut nx: u_int,
) -> *mut visible_ranges {
    let mut c: *mut client = (*tty).client;
    if (*c).overlay_check.is_none() {
        server_client_ensure_ranges(&raw mut (*tty).r, 1 as u_int);
        (*(*tty).r.ranges.offset(0isize)).px = px;
        (*(*tty).r.ranges.offset(0isize)).nx = nx;
        (*tty).r.used = 1 as u_int;
        return &raw mut (*tty).r;
    }
    return (*c)
        .overlay_check
        .expect("non-null function pointer")(c, (*c).overlay_data, px, py, nx);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_sync_start(mut tty: *mut tty) {
    if (*tty).flags & TTY_BLOCK != 0 {
        return;
    }
    if (*tty).flags & TTY_SYNCING != 0 {
        return;
    }
    (*tty).flags |= TTY_SYNCING;
    if tty_term_has((*tty).term, tty_code_code::TTYC_SYNC) != 0 {
        log_debug(
            b"%s sync start\0".as_ptr() as *const ::core::ffi::c_char,
            (*(*tty).client).name,
        );
        tty_putcode_i(tty, tty_code_code::TTYC_SYNC, 1 as ::core::ffi::c_int);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_sync_end(mut tty: *mut tty) {
    if (*tty).flags & TTY_BLOCK != 0 {
        return;
    }
    if !(*tty).flags & TTY_SYNCING != 0 {
        return;
    }
    (*tty).flags &= !TTY_SYNCING;
    if tty_term_has((*tty).term, tty_code_code::TTYC_SYNC) != 0 {
        log_debug(
            b"%s sync end\0".as_ptr() as *const ::core::ffi::c_char,
            (*(*tty).client).name,
        );
        tty_putcode_i(tty, tty_code_code::TTYC_SYNC, 2 as ::core::ffi::c_int);
    }
}
unsafe extern "C" fn tty_client_ready(
    mut ctx: *const tty_ctx,
    mut c: *mut client,
) -> ::core::ffi::c_int {
    if (*c).session.is_null() || (*c).tty.term.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    if (*c).flags & CLIENT_SUSPENDED as uint64_t != 0 {
        return 0 as ::core::ffi::c_int;
    }
    if (*ctx).flags & TTY_CTX_INVISIBLE_PANES != 0 {
        return 1 as ::core::ffi::c_int;
    }
    if (*c).flags & CLIENT_REDRAWWINDOW as uint64_t != 0 {
        return 0 as ::core::ffi::c_int;
    }
    if (*c).tty.flags & TTY_FREEZE != 0 {
        return 0 as ::core::ffi::c_int;
    }
    return 1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_write(
    mut cmdfn: Option<unsafe extern "C" fn(*mut tty, *const tty_ctx) -> ()>,
    mut ctx: *mut tty_ctx,
) {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut state: ::core::ffi::c_int = 0;
    if (*ctx).set_client_cb.is_none() {
        return;
    }
    c = clients.tqh_first;
    while !c.is_null() {
        if tty_client_ready(ctx, c) != 0 {
            state = (*ctx).set_client_cb.expect("non-null function pointer")(ctx, c);
            if state == -1 as ::core::ffi::c_int {
                break;
            }
            if state != 0 as ::core::ffi::c_int {
                cmdfn.expect("non-null function pointer")(&raw mut (*c).tty, ctx);
            }
        }
        c = (*c).entry.tqe_next;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_insertcharacter(
    mut tty: *mut tty,
    mut ctx: *const tty_ctx,
) {
    let mut c: *mut client = (*tty).client;
    if (*ctx).flags & TTY_CTX_WINDOW_BIGGER != 0
        || !((*ctx).xoff == 0 as ::core::ffi::c_int && (*ctx).sx >= (*tty).sx)
        || tty_fake_bce(tty, &raw const (*ctx).defaults, (*ctx).bg) != 0
        || tty_term_has((*tty).term, tty_code_code::TTYC_ICH) == 0
            && tty_term_has((*tty).term, tty_code_code::TTYC_ICH1) == 0
        || (*c).overlay_check.is_some()
    {
        tty_draw_pane(tty, ctx, (*ctx).ocy);
        return;
    }
    tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);
    tty_cursor_pane(tty, ctx, (*ctx).ocx, (*ctx).ocy);
    tty_emulate_repeat(
        tty,
        tty_code_code::TTYC_ICH,
        tty_code_code::TTYC_ICH1,
        (*ctx).c2rust_unnamed.n,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_deletecharacter(
    mut tty: *mut tty,
    mut ctx: *const tty_ctx,
) {
    let mut c: *mut client = (*tty).client;
    if (*ctx).flags & TTY_CTX_WINDOW_BIGGER != 0
        || !((*ctx).xoff == 0 as ::core::ffi::c_int && (*ctx).sx >= (*tty).sx)
        || tty_fake_bce(tty, &raw const (*ctx).defaults, (*ctx).bg) != 0
        || tty_term_has((*tty).term, tty_code_code::TTYC_DCH) == 0
            && tty_term_has((*tty).term, tty_code_code::TTYC_DCH1) == 0
        || (*c).overlay_check.is_some()
    {
        tty_draw_pane(tty, ctx, (*ctx).ocy);
        return;
    }
    tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);
    tty_cursor_pane(tty, ctx, (*ctx).ocx, (*ctx).ocy);
    tty_emulate_repeat(
        tty,
        tty_code_code::TTYC_DCH,
        tty_code_code::TTYC_DCH1,
        (*ctx).c2rust_unnamed.n,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_clearcharacter(
    mut tty: *mut tty,
    mut ctx: *const tty_ctx,
) {
    tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);
    tty_clear_pane_line(
        tty,
        ctx,
        (*ctx).ocy,
        (*ctx).ocx,
        (*ctx).c2rust_unnamed.n,
        (*ctx).bg,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_insertline(mut tty: *mut tty, mut ctx: *const tty_ctx) {
    let mut c: *mut client = (*tty).client;
    if (*ctx).flags & TTY_CTX_WINDOW_BIGGER != 0
        || !((*ctx).xoff == 0 as ::core::ffi::c_int && (*ctx).sx >= (*tty).sx)
        || tty_fake_bce(tty, &raw const (*ctx).defaults, (*ctx).bg) != 0
        || tty_term_has((*tty).term, tty_code_code::TTYC_CSR) == 0
        || tty_term_has((*tty).term, tty_code_code::TTYC_IL1) == 0
        || (*ctx).sx == 1 as u_int || (*ctx).sy == 1 as u_int
        || (*c).overlay_check.is_some()
    {
        tty_redraw_region(tty, ctx);
        return;
    }
    tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);
    tty_region_pane(tty, ctx, (*ctx).orupper, (*ctx).orlower);
    tty_margin_off(tty);
    tty_cursor_pane(tty, ctx, (*ctx).ocx, (*ctx).ocy);
    tty_emulate_repeat(
        tty,
        tty_code_code::TTYC_IL,
        tty_code_code::TTYC_IL1,
        (*ctx).c2rust_unnamed.n,
    );
    (*tty).cy = UINT_MAX as u_int;
    (*tty).cx = (*tty).cy;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_deleteline(mut tty: *mut tty, mut ctx: *const tty_ctx) {
    let mut c: *mut client = (*tty).client;
    if (*ctx).flags & TTY_CTX_WINDOW_BIGGER != 0
        || !((*ctx).xoff == 0 as ::core::ffi::c_int && (*ctx).sx >= (*tty).sx)
        || tty_fake_bce(tty, &raw const (*ctx).defaults, (*ctx).bg) != 0
        || tty_term_has((*tty).term, tty_code_code::TTYC_CSR) == 0
        || tty_term_has((*tty).term, tty_code_code::TTYC_DL1) == 0
        || (*ctx).sx == 1 as u_int || (*ctx).sy == 1 as u_int
        || (*c).overlay_check.is_some()
    {
        tty_redraw_region(tty, ctx);
        return;
    }
    tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);
    tty_region_pane(tty, ctx, (*ctx).orupper, (*ctx).orlower);
    tty_margin_off(tty);
    tty_cursor_pane(tty, ctx, (*ctx).ocx, (*ctx).ocy);
    tty_emulate_repeat(
        tty,
        tty_code_code::TTYC_DL,
        tty_code_code::TTYC_DL1,
        (*ctx).c2rust_unnamed.n,
    );
    (*tty).cy = UINT_MAX as u_int;
    (*tty).cx = (*tty).cy;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_clearline(mut tty: *mut tty, mut ctx: *const tty_ctx) {
    tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);
    tty_clear_pane_line(tty, ctx, (*ctx).ocy, 0 as u_int, (*ctx).sx, (*ctx).bg);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_clearendofline(
    mut tty: *mut tty,
    mut ctx: *const tty_ctx,
) {
    let mut nx: u_int = (*ctx).sx.wrapping_sub((*ctx).ocx);
    tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);
    tty_clear_pane_line(tty, ctx, (*ctx).ocy, (*ctx).ocx, nx, (*ctx).bg);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_clearstartofline(
    mut tty: *mut tty,
    mut ctx: *const tty_ctx,
) {
    tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);
    tty_clear_pane_line(
        tty,
        ctx,
        (*ctx).ocy,
        0 as u_int,
        (*ctx).ocx.wrapping_add(1 as u_int),
        (*ctx).bg,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_reverseindex(
    mut tty: *mut tty,
    mut ctx: *const tty_ctx,
) {
    let mut c: *mut client = (*tty).client;
    if (*ctx).ocy != (*ctx).orupper {
        return;
    }
    if (*ctx).flags & TTY_CTX_WINDOW_BIGGER != 0
        || !((*ctx).xoff == 0 as ::core::ffi::c_int && (*ctx).sx >= (*tty).sx)
            && (*(*tty).term).flags & TERM_DECSLRM == 0
        || tty_fake_bce(tty, &raw const (*ctx).defaults, 8 as u_int) != 0
        || tty_term_has((*tty).term, tty_code_code::TTYC_CSR) == 0
        || tty_term_has((*tty).term, tty_code_code::TTYC_RI) == 0
            && tty_term_has((*tty).term, tty_code_code::TTYC_RIN) == 0
        || (*ctx).sx == 1 as u_int || (*ctx).sy == 1 as u_int
        || (*c).overlay_check.is_some()
    {
        tty_redraw_region(tty, ctx);
        return;
    }
    tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);
    tty_region_pane(tty, ctx, (*ctx).orupper, (*ctx).orlower);
    tty_margin_pane(tty, ctx);
    tty_cursor_pane(tty, ctx, (*ctx).ocx, (*ctx).orupper);
    if tty_term_has((*tty).term, tty_code_code::TTYC_RI) != 0 {
        tty_putcode(tty, tty_code_code::TTYC_RI);
    } else {
        tty_putcode_i(tty, tty_code_code::TTYC_RIN, 1 as ::core::ffi::c_int);
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_linefeed(mut tty: *mut tty, mut ctx: *const tty_ctx) {
    let mut c: *mut client = (*tty).client;
    if (*ctx).ocy != (*ctx).orlower {
        return;
    }
    if (*ctx).flags & TTY_CTX_WINDOW_BIGGER != 0
        || !((*ctx).xoff == 0 as ::core::ffi::c_int && (*ctx).sx >= (*tty).sx)
            && (*(*tty).term).flags & TERM_DECSLRM == 0
        || tty_fake_bce(tty, &raw const (*ctx).defaults, 8 as u_int) != 0
        || tty_term_has((*tty).term, tty_code_code::TTYC_CSR) == 0
        || (*ctx).sx == 1 as u_int || (*ctx).sy == 1 as u_int
        || (*c).overlay_check.is_some()
    {
        tty_redraw_region(tty, ctx);
        return;
    }
    tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);
    tty_region_pane(tty, ctx, (*ctx).orupper, (*ctx).orlower);
    tty_margin_pane(tty, ctx);
    if ((*ctx).xoff as u_int).wrapping_add((*ctx).ocx) > (*tty).rright {
        if (*(*tty).term).flags & TERM_DECSLRM == 0 {
            tty_cursor(tty, 0 as u_int, ((*ctx).yoff as u_int).wrapping_add((*ctx).ocy));
        } else {
            tty_cursor(
                tty,
                (*tty).rright,
                ((*ctx).yoff as u_int).wrapping_add((*ctx).ocy),
            );
        }
    } else {
        tty_cursor_pane(tty, ctx, (*ctx).ocx, (*ctx).ocy);
    }
    tty_putc(tty, '\n' as u_char);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_scrollup(mut tty: *mut tty, mut ctx: *const tty_ctx) {
    let mut c: *mut client = (*tty).client;
    let mut i: u_int = 0;
    if (*ctx).flags & TTY_CTX_WINDOW_BIGGER != 0
        || !((*ctx).xoff == 0 as ::core::ffi::c_int && (*ctx).sx >= (*tty).sx)
            && (*(*tty).term).flags & TERM_DECSLRM == 0
        || tty_fake_bce(tty, &raw const (*ctx).defaults, 8 as u_int) != 0
        || tty_term_has((*tty).term, tty_code_code::TTYC_CSR) == 0
        || (*ctx).sx == 1 as u_int || (*ctx).sy == 1 as u_int
        || (*c).overlay_check.is_some()
    {
        tty_redraw_region(tty, ctx);
        return;
    }
    tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);
    tty_region_pane(tty, ctx, (*ctx).orupper, (*ctx).orlower);
    tty_margin_pane(tty, ctx);
    if (*ctx).c2rust_unnamed.n == 1 as u_int
        || tty_term_has((*tty).term, tty_code_code::TTYC_INDN) == 0
    {
        if (*(*tty).term).flags & TERM_DECSLRM == 0 {
            tty_cursor(tty, 0 as u_int, (*tty).rlower);
        } else {
            tty_cursor(tty, (*tty).rright, (*tty).rlower);
        }
        i = 0 as u_int;
        while i < (*ctx).c2rust_unnamed.n {
            tty_putc(tty, '\n' as u_char);
            i = i.wrapping_add(1);
        }
    } else {
        if (*tty).cy == UINT_MAX {
            tty_cursor(tty, 0 as u_int, 0 as u_int);
        } else {
            tty_cursor(tty, 0 as u_int, (*tty).cy);
        }
        tty_putcode_i(
            tty,
            tty_code_code::TTYC_INDN,
            (*ctx).c2rust_unnamed.n as ::core::ffi::c_int,
        );
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_scrolldown(mut tty: *mut tty, mut ctx: *const tty_ctx) {
    let mut i: u_int = 0;
    let mut c: *mut client = (*tty).client;
    if (*ctx).flags & TTY_CTX_WINDOW_BIGGER != 0
        || !((*ctx).xoff == 0 as ::core::ffi::c_int && (*ctx).sx >= (*tty).sx)
            && (*(*tty).term).flags & TERM_DECSLRM == 0
        || tty_fake_bce(tty, &raw const (*ctx).defaults, 8 as u_int) != 0
        || tty_term_has((*tty).term, tty_code_code::TTYC_CSR) == 0
        || tty_term_has((*tty).term, tty_code_code::TTYC_RI) == 0
            && tty_term_has((*tty).term, tty_code_code::TTYC_RIN) == 0
        || (*ctx).sx == 1 as u_int || (*ctx).sy == 1 as u_int
        || (*c).overlay_check.is_some()
    {
        tty_redraw_region(tty, ctx);
        return;
    }
    tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);
    tty_region_pane(tty, ctx, (*ctx).orupper, (*ctx).orlower);
    tty_margin_pane(tty, ctx);
    tty_cursor_pane(tty, ctx, (*ctx).ocx, (*ctx).orupper);
    if tty_term_has((*tty).term, tty_code_code::TTYC_RIN) != 0 {
        tty_putcode_i(
            tty,
            tty_code_code::TTYC_RIN,
            (*ctx).c2rust_unnamed.n as ::core::ffi::c_int,
        );
    } else {
        i = 0 as u_int;
        while i < (*ctx).c2rust_unnamed.n {
            tty_putcode(tty, tty_code_code::TTYC_RI);
            i = i.wrapping_add(1);
        }
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_clearendofscreen(
    mut tty: *mut tty,
    mut ctx: *const tty_ctx,
) {
    let mut px: u_int = 0;
    let mut py: u_int = 0;
    let mut nx: u_int = 0;
    let mut ny: u_int = 0;
    tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);
    tty_region_pane(tty, ctx, 0 as u_int, (*ctx).sy.wrapping_sub(1 as u_int));
    tty_margin_off(tty);
    px = 0 as u_int;
    nx = (*ctx).sx;
    py = (*ctx).ocy.wrapping_add(1 as u_int);
    ny = (*ctx).sy.wrapping_sub((*ctx).ocy).wrapping_sub(1 as u_int);
    tty_clear_pane_area(tty, ctx, py, ny, px, nx, (*ctx).bg);
    px = (*ctx).ocx;
    nx = (*ctx).sx.wrapping_sub((*ctx).ocx);
    py = (*ctx).ocy;
    tty_clear_pane_line(tty, ctx, py, px, nx, (*ctx).bg);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_clearstartofscreen(
    mut tty: *mut tty,
    mut ctx: *const tty_ctx,
) {
    let mut px: u_int = 0;
    let mut py: u_int = 0;
    let mut nx: u_int = 0;
    let mut ny: u_int = 0;
    tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);
    tty_region_pane(tty, ctx, 0 as u_int, (*ctx).sy.wrapping_sub(1 as u_int));
    tty_margin_off(tty);
    px = 0 as u_int;
    nx = (*ctx).sx;
    py = 0 as u_int;
    ny = (*ctx).ocy;
    tty_clear_pane_area(tty, ctx, py, ny, px, nx, (*ctx).bg);
    px = 0 as u_int;
    nx = (*ctx).ocx.wrapping_add(1 as u_int);
    py = (*ctx).ocy;
    tty_clear_pane_line(tty, ctx, py, px, nx, (*ctx).bg);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_clearscreen(
    mut tty: *mut tty,
    mut ctx: *const tty_ctx,
) {
    let mut px: u_int = 0;
    let mut py: u_int = 0;
    let mut nx: u_int = 0;
    let mut ny: u_int = 0;
    tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);
    tty_region_pane(tty, ctx, 0 as u_int, (*ctx).sy.wrapping_sub(1 as u_int));
    tty_margin_off(tty);
    px = 0 as u_int;
    nx = (*ctx).sx;
    py = 0 as u_int;
    ny = (*ctx).sy;
    tty_clear_pane_area(tty, ctx, py, ny, px, nx, (*ctx).bg);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_alignmenttest(
    mut tty: *mut tty,
    mut ctx: *const tty_ctx,
) {
    let mut c: *mut client = (*tty).client;
    let mut i: u_int = 0;
    let mut j: u_int = 0;
    if (*ctx).flags & TTY_CTX_WINDOW_BIGGER != 0 || (*c).overlay_check.is_some() {
        (*ctx).redraw_cb.expect("non-null function pointer")(ctx);
        return;
    }
    tty_attributes(tty, &raw const grid_default_cell, &raw const (*ctx).style_ctx);
    tty_region_pane(tty, ctx, 0 as u_int, (*ctx).sy.wrapping_sub(1 as u_int));
    tty_margin_off(tty);
    j = 0 as u_int;
    while j < (*ctx).sy {
        tty_cursor_pane(tty, ctx, 0 as u_int, j);
        i = 0 as u_int;
        while i < (*ctx).sx {
            tty_putc(tty, 'E' as u_char);
            i = i.wrapping_add(1);
        }
        j = j.wrapping_add(1);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_cell(mut tty: *mut tty, mut ctx: *const tty_ctx) {
    let mut gcp: *const grid_cell = (*ctx).cell;
    let mut s: *mut screen = (*ctx).s;
    let mut r: *mut visible_ranges = ::core::ptr::null_mut::<visible_ranges>();
    let mut px: u_int = 0;
    let mut py: u_int = 0;
    let mut i: u_int = 0;
    let mut vis: u_int = 0 as u_int;
    px = ((*ctx).xoff as u_int).wrapping_add((*ctx).ocx).wrapping_sub((*ctx).wox);
    py = ((*ctx).yoff as u_int).wrapping_add((*ctx).ocy).wrapping_sub((*ctx).woy);
    if tty_is_visible(tty, ctx, (*ctx).ocx, (*ctx).ocy, 1 as u_int, 1 as u_int) == 0 {
        return;
    }
    if (*gcp).data.width as ::core::ffi::c_int == 1 as ::core::ffi::c_int
        && tty_check_overlay(tty, px, py) == 0
    {
        return;
    }
    if (*gcp).data.width as ::core::ffi::c_int > 1 as ::core::ffi::c_int {
        r = tty_check_overlay_range(tty, px, py, (*gcp).data.width as u_int);
        i = 0 as u_int;
        while i < (*r).used {
            vis = vis.wrapping_add((*(*r).ranges.offset(i as isize)).nx);
            i = i.wrapping_add(1);
        }
        if vis < (*gcp).data.width as u_int {
            tty_draw_line(
                tty,
                s,
                (*s).cx,
                (*s).cy,
                (*gcp).data.width as u_int,
                px,
                py,
                &raw const (*ctx).style_ctx,
            );
            return;
        }
    }
    if ((*ctx).xoff as u_int).wrapping_add((*ctx).ocx).wrapping_sub((*ctx).wox)
        > (*tty).sx.wrapping_sub(1 as u_int) && (*ctx).ocy == (*ctx).orlower
        && ((*ctx).xoff == 0 as ::core::ffi::c_int && (*ctx).sx >= (*tty).sx)
    {
        tty_region_pane(tty, ctx, (*ctx).orupper, (*ctx).orlower);
    }
    tty_margin_off(tty);
    if (*ctx).flags & TTY_CTX_CELL_INVALIDATE != 0 {
        tty_invalidate(tty);
    }
    tty_cursor_pane_unless_wrap(tty, ctx, (*ctx).ocx, (*ctx).ocy);
    tty_cell(tty, (*ctx).cell, &raw const (*ctx).style_ctx);
    if (*ctx).flags & TTY_CTX_CELL_INVALIDATE != 0 {
        tty_invalidate(tty);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_cells(mut tty: *mut tty, mut ctx: *const tty_ctx) {
    let mut r: *mut visible_ranges = ::core::ptr::null_mut::<visible_ranges>();
    let mut ri: *mut visible_range = ::core::ptr::null_mut::<visible_range>();
    let mut i: u_int = 0;
    let mut px: u_int = 0;
    let mut py: u_int = 0;
    let mut cx: u_int = 0;
    let mut cp: *const ::core::ffi::c_char = (*ctx).c2rust_unnamed.data.data;
    let mut n: size_t = (*ctx).c2rust_unnamed.data.size;
    if tty_is_visible(tty, ctx, (*ctx).ocx, (*ctx).ocy, n as u_int, 1 as u_int) == 0 {
        return;
    }
    if (*ctx).flags & TTY_CTX_WINDOW_BIGGER != 0
        && (((*ctx).xoff as u_int).wrapping_add((*ctx).ocx) < (*ctx).wox
            || (((*ctx).xoff as u_int).wrapping_add((*ctx).ocx) as size_t)
                .wrapping_add(n) > (*ctx).wox.wrapping_add((*ctx).wsx) as size_t)
    {
        if !(*ctx).flags & TTY_CTX_WRAPPED != 0
            || !((*ctx).xoff == 0 as ::core::ffi::c_int && (*ctx).sx >= (*tty).sx)
            || (*(*tty).term).flags & TERM_NOAM != 0
            || ((*ctx).xoff as u_int).wrapping_add((*ctx).ocx) != 0 as u_int
            || ((*ctx).yoff as u_int).wrapping_add((*ctx).ocy)
                != (*tty).cy.wrapping_add(1 as u_int) || (*tty).cx < (*tty).sx
            || (*tty).cy == (*tty).rlower
        {
            tty_draw_pane(tty, ctx, (*ctx).ocy);
        } else {
            (*ctx).redraw_cb.expect("non-null function pointer")(ctx);
        }
        return;
    }
    tty_margin_off(tty);
    tty_cursor_pane_unless_wrap(tty, ctx, (*ctx).ocx, (*ctx).ocy);
    tty_attributes(tty, (*ctx).cell, &raw const (*ctx).style_ctx);
    px = ((*ctx).xoff as u_int).wrapping_add((*ctx).ocx).wrapping_sub((*ctx).wox);
    py = ((*ctx).yoff as u_int).wrapping_add((*ctx).ocy).wrapping_sub((*ctx).woy);
    r = tty_check_overlay_range(tty, px, py, n as u_int);
    i = 0 as u_int;
    while i < (*r).used {
        ri = (*r).ranges.offset(i as isize);
        if (*ri).nx != 0 as u_int {
            cx = (*ri).px.wrapping_sub((*ctx).xoff as u_int).wrapping_add((*ctx).wox);
            tty_cursor_pane_unless_wrap(tty, ctx, cx, (*ctx).ocy);
            tty_putn(
                tty,
                cp.offset((*ri).px as isize).offset(-(px as isize))
                    as *const ::core::ffi::c_void,
                (*ri).nx as size_t,
                (*ri).nx,
            );
        }
        i = i.wrapping_add(1);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_setselection(
    mut tty: *mut tty,
    mut ctx: *const tty_ctx,
) {
    tty_set_selection(
        tty,
        (*ctx).c2rust_unnamed.sel.clip,
        (*ctx).c2rust_unnamed.sel.data,
        (*ctx).c2rust_unnamed.sel.size,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_set_selection(
    mut tty: *mut tty,
    mut clip: *const ::core::ffi::c_char,
    mut buf: *const ::core::ffi::c_char,
    mut len: size_t,
) {
    let mut encoded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut size: size_t = 0;
    if !(*tty).flags & TTY_STARTED != 0 {
        return;
    }
    if tty_term_has((*tty).term, tty_code_code::TTYC_MS) == 0 {
        return;
    }
    size = (4 as size_t)
        .wrapping_mul(len.wrapping_add(2 as size_t).wrapping_div(3 as size_t))
        .wrapping_add(1 as size_t);
    encoded = xmalloc(size) as *mut ::core::ffi::c_char;
    __b64_ntop(buf as *const ::core::ffi::c_uchar, len, encoded, size);
    (*tty).flags |= TTY_NOBLOCK;
    tty_putcode_ss(tty, tty_code_code::TTYC_MS, clip, encoded);
    free(encoded as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_rawstring(mut tty: *mut tty, mut ctx: *const tty_ctx) {
    (*tty).flags |= TTY_NOBLOCK;
    tty_add(tty, (*ctx).c2rust_unnamed.data.data, (*ctx).c2rust_unnamed.data.size);
    tty_invalidate(tty);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_syncstart(mut tty: *mut tty, mut ctx: *const tty_ctx) {
    let mut c: *mut client = (*tty).client;
    if (*ctx).flags & TTY_CTX_OVERLAY_SYNC != 0 && (*ctx).flags & TTY_CTX_SYNC != 0 {
        tty_sync_start(tty);
    } else if !(*ctx).flags & TTY_CTX_OVERLAY_SYNC != 0 {
        if (*ctx).flags & TTY_CTX_SYNC != 0 || (*c).overlay_draw.is_some() {
            tty_sync_start(tty);
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cell(
    mut tty: *mut tty,
    mut gc: *const grid_cell,
    mut style_ctx: *const tty_style_ctx,
) {
    let mut gcp: *const grid_cell = ::core::ptr::null::<grid_cell>();
    if (*(*tty).term).flags & TERM_NOAM != 0
        && (*tty).cy == (*tty).sy.wrapping_sub(1 as u_int)
        && (*tty).cx == (*tty).sx.wrapping_sub(1 as u_int)
    {
        return;
    }
    if (*gc).flags as ::core::ffi::c_int & GRID_FLAG_PADDING != 0 {
        return;
    }
    if tty_check_overlay(tty, (*tty).cx, (*tty).cy) == 0 {
        return;
    }
    gcp = tty_check_codeset(tty, gc);
    tty_attributes(tty, gcp, style_ctx);
    if (*gcp).data.size as ::core::ffi::c_int == 1 as ::core::ffi::c_int {
        if (*(&raw const (*gcp).data.data as *const u_char) as ::core::ffi::c_int)
            < 0x20 as ::core::ffi::c_int
            || *(&raw const (*gcp).data.data as *const u_char) as ::core::ffi::c_int
                == 0x7f as ::core::ffi::c_int
        {
            return;
        }
        tty_putc(tty, *(&raw const (*gcp).data.data as *const u_char));
        return;
    }
    tty_putn(
        tty,
        &raw const (*gcp).data.data as *const u_char as *const ::core::ffi::c_void,
        (*gcp).data.size as size_t,
        (*gcp).data.width as u_int,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_reset(mut tty: *mut tty) {
    let mut gc: *mut grid_cell = &raw mut (*tty).cell;
    if grid_cells_equal(gc, &raw const grid_default_cell) == 0 {
        if (*gc).link != 0 as u_int {
            tty_putcode_ss(
                tty,
                tty_code_code::TTYC_HLS,
                b"\0".as_ptr() as *const ::core::ffi::c_char,
                b"\0".as_ptr() as *const ::core::ffi::c_char,
            );
        }
        if (*gc).attr as ::core::ffi::c_int & GRID_ATTR_CHARSET != 0
            && tty_acs_needed(tty) != 0
        {
            tty_putcode(tty, tty_code_code::TTYC_RMACS);
        }
        tty_putcode(tty, tty_code_code::TTYC_SGR0);
        memcpy(
            gc as *mut ::core::ffi::c_void,
            &raw const grid_default_cell as *const ::core::ffi::c_void,
            ::core::mem::size_of::<grid_cell>(),
        );
    }
    memcpy(
        &raw mut (*tty).last_cell as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_invalidate(mut tty: *mut tty) {
    memcpy(
        &raw mut (*tty).cell as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    memcpy(
        &raw mut (*tty).last_cell as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    (*tty).cy = UINT_MAX as u_int;
    (*tty).cx = (*tty).cy;
    (*tty).rleft = UINT_MAX as u_int;
    (*tty).rupper = (*tty).rleft;
    (*tty).rright = UINT_MAX as u_int;
    (*tty).rlower = (*tty).rright;
    if (*tty).flags & TTY_STARTED != 0 {
        if (*(*tty).term).flags & TERM_DECSLRM != 0 {
            tty_putcode(tty, tty_code_code::TTYC_ENMG);
        }
        tty_putcode(tty, tty_code_code::TTYC_SGR0);
        (*tty).mode = ALL_MODES;
        tty_update_mode(tty, MODE_CURSOR, ::core::ptr::null_mut::<screen>());
        tty_cursor(tty, 0 as u_int, 0 as u_int);
        tty_region_off(tty);
        tty_margin_off(tty);
    } else {
        (*tty).mode = MODE_CURSOR;
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_region_off(mut tty: *mut tty) {
    tty_region(tty, 0 as u_int, (*tty).sy.wrapping_sub(1 as u_int));
}
unsafe extern "C" fn tty_region_pane(
    mut tty: *mut tty,
    mut ctx: *const tty_ctx,
    mut rupper: u_int,
    mut rlower: u_int,
) {
    tty_region(
        tty,
        ((*ctx).yoff as u_int).wrapping_add(rupper).wrapping_sub((*ctx).woy),
        ((*ctx).yoff as u_int).wrapping_add(rlower).wrapping_sub((*ctx).woy),
    );
}
unsafe extern "C" fn tty_region(
    mut tty: *mut tty,
    mut rupper: u_int,
    mut rlower: u_int,
) {
    if (*tty).rlower == rlower && (*tty).rupper == rupper {
        return;
    }
    if tty_term_has((*tty).term, tty_code_code::TTYC_CSR) == 0 {
        return;
    }
    (*tty).rupper = rupper;
    (*tty).rlower = rlower;
    if (*tty).cx >= (*tty).sx {
        if (*tty).cy == UINT_MAX {
            tty_cursor(tty, 0 as u_int, 0 as u_int);
        } else {
            tty_cursor(tty, 0 as u_int, (*tty).cy);
        }
    }
    tty_putcode_ii(
        tty,
        tty_code_code::TTYC_CSR,
        (*tty).rupper as ::core::ffi::c_int,
        (*tty).rlower as ::core::ffi::c_int,
    );
    (*tty).cy = UINT_MAX as u_int;
    (*tty).cx = (*tty).cy;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_margin_off(mut tty: *mut tty) {
    tty_margin(tty, 0 as u_int, (*tty).sx.wrapping_sub(1 as u_int));
}
unsafe extern "C" fn tty_margin_pane(mut tty: *mut tty, mut ctx: *const tty_ctx) {
    let mut l: ::core::ffi::c_int = 0;
    let mut r: ::core::ffi::c_int = 0;
    l = ((*ctx).xoff as u_int).wrapping_sub((*ctx).wox) as ::core::ffi::c_int;
    r = ((*ctx).xoff as u_int)
        .wrapping_add((*ctx).sx)
        .wrapping_sub(1 as u_int)
        .wrapping_sub((*ctx).wox) as ::core::ffi::c_int;
    if l < 0 as ::core::ffi::c_int {
        l = 0 as ::core::ffi::c_int;
    }
    if l > (*ctx).wsx as ::core::ffi::c_int {
        l = (*ctx).wsx as ::core::ffi::c_int;
    }
    if r < 0 as ::core::ffi::c_int {
        r = 0 as ::core::ffi::c_int;
    }
    if r > (*ctx).wsx as ::core::ffi::c_int {
        r = (*ctx).wsx as ::core::ffi::c_int;
    }
    tty_margin(tty, l as u_int, r as u_int);
}
unsafe extern "C" fn tty_margin(mut tty: *mut tty, mut rleft: u_int, mut rright: u_int) {
    if (*(*tty).term).flags & TERM_DECSLRM == 0 {
        return;
    }
    if (*tty).rleft == rleft && (*tty).rright == rright {
        return;
    }
    tty_putcode_ii(
        tty,
        tty_code_code::TTYC_CSR,
        (*tty).rupper as ::core::ffi::c_int,
        (*tty).rlower as ::core::ffi::c_int,
    );
    (*tty).rleft = rleft;
    (*tty).rright = rright;
    if rleft == 0 as u_int && rright == (*tty).sx.wrapping_sub(1 as u_int) {
        tty_putcode(tty, tty_code_code::TTYC_CLMG);
    } else {
        tty_putcode_ii(
            tty,
            tty_code_code::TTYC_CMG,
            rleft as ::core::ffi::c_int,
            rright as ::core::ffi::c_int,
        );
    }
    (*tty).cy = UINT_MAX as u_int;
    (*tty).cx = (*tty).cy;
}
unsafe extern "C" fn tty_cursor_pane_unless_wrap(
    mut tty: *mut tty,
    mut ctx: *const tty_ctx,
    mut cx: u_int,
    mut cy: u_int,
) {
    if !(*ctx).flags & TTY_CTX_WRAPPED != 0
        || !((*ctx).xoff == 0 as ::core::ffi::c_int && (*ctx).sx >= (*tty).sx)
        || (*(*tty).term).flags & TERM_NOAM != 0
        || ((*ctx).xoff as u_int).wrapping_add(cx) != 0 as u_int
        || ((*ctx).yoff as u_int).wrapping_add(cy) != (*tty).cy.wrapping_add(1 as u_int)
        || (*tty).cx < (*tty).sx || (*tty).cy == (*tty).rlower
    {
        tty_cursor_pane(tty, ctx, cx, cy);
    } else {
        log_debug(
            b"%s: will wrap at %u,%u\0".as_ptr() as *const ::core::ffi::c_char,
            b"tty_cursor_pane_unless_wrap\0".as_ptr() as *const ::core::ffi::c_char,
            (*tty).cx,
            (*tty).cy,
        );
    };
}
unsafe extern "C" fn tty_cursor_pane(
    mut tty: *mut tty,
    mut ctx: *const tty_ctx,
    mut cx: u_int,
    mut cy: u_int,
) {
    tty_cursor(
        tty,
        ((*ctx).xoff as u_int).wrapping_add(cx).wrapping_sub((*ctx).wox),
        ((*ctx).yoff as u_int).wrapping_add(cy).wrapping_sub((*ctx).woy),
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cursor(mut tty: *mut tty, mut cx: u_int, mut cy: u_int) {
    let mut term: *mut tty_term = (*tty).term;
    let mut thisx: u_int = 0;
    let mut thisy: u_int = 0;
    let mut change: ::core::ffi::c_int = 0;
    if (*tty).flags & TTY_BLOCK != 0 {
        return;
    }
    thisx = (*tty).cx;
    thisy = (*tty).cy;
    if cx == thisx && cy == thisy && cx == (*tty).sx {
        return;
    }
    if cx > (*tty).sx.wrapping_sub(1 as u_int) {
        log_debug(
            b"%s: x too big %u > %u\0".as_ptr() as *const ::core::ffi::c_char,
            b"tty_cursor\0".as_ptr() as *const ::core::ffi::c_char,
            cx,
            (*tty).sx.wrapping_sub(1 as u_int),
        );
        cx = (*tty).sx.wrapping_sub(1 as u_int);
    }
    if cx == thisx && cy == thisy {
        return;
    }
    '_out: {
        if thisx <= (*tty).sx.wrapping_sub(1 as u_int) {
            if cx == 0 as u_int && cy == 0 as u_int
                && tty_term_has(term, tty_code_code::TTYC_HOME) != 0
            {
                tty_putcode(tty, tty_code_code::TTYC_HOME);
                break '_out;
            } else if cx == 0 as u_int && cy == thisy.wrapping_add(1 as u_int)
                && thisy != (*tty).rlower
                && ((*(*tty).term).flags & TERM_DECSLRM == 0
                    || (*tty).rleft == 0 as u_int)
            {
                tty_putc(tty, '\r' as u_char);
                tty_putc(tty, '\n' as u_char);
                break '_out;
            } else if cy == thisy {
                if cx == 0 as u_int
                    && ((*(*tty).term).flags & TERM_DECSLRM == 0
                        || (*tty).rleft == 0 as u_int)
                {
                    tty_putc(tty, '\r' as u_char);
                    break '_out;
                } else if cx == thisx.wrapping_sub(1 as u_int)
                    && tty_term_has(term, tty_code_code::TTYC_CUB1) != 0
                {
                    tty_putcode(tty, tty_code_code::TTYC_CUB1);
                    break '_out;
                } else if cx == thisx.wrapping_add(1 as u_int)
                    && tty_term_has(term, tty_code_code::TTYC_CUF1) != 0
                {
                    tty_putcode(tty, tty_code_code::TTYC_CUF1);
                    break '_out;
                } else {
                    change = thisx.wrapping_sub(cx) as ::core::ffi::c_int;
                    if abs(change) as u_int > cx
                        && tty_term_has(term, tty_code_code::TTYC_HPA) != 0
                    {
                        tty_putcode_i(
                            tty,
                            tty_code_code::TTYC_HPA,
                            cx as ::core::ffi::c_int,
                        );
                        break '_out;
                    } else if change > 0 as ::core::ffi::c_int
                        && tty_term_has(term, tty_code_code::TTYC_CUB) != 0
                        && (*(*tty).term).flags & TERM_DECSLRM == 0
                    {
                        if change == 2 as ::core::ffi::c_int
                            && tty_term_has(term, tty_code_code::TTYC_CUB1) != 0
                        {
                            tty_putcode(tty, tty_code_code::TTYC_CUB1);
                            tty_putcode(tty, tty_code_code::TTYC_CUB1);
                            break '_out;
                        } else {
                            tty_putcode_i(tty, tty_code_code::TTYC_CUB, change);
                            break '_out;
                        }
                    } else if change < 0 as ::core::ffi::c_int
                        && tty_term_has(term, tty_code_code::TTYC_CUF) != 0
                        && (*(*tty).term).flags & TERM_DECSLRM == 0
                    {
                        tty_putcode_i(tty, tty_code_code::TTYC_CUF, -change);
                        break '_out;
                    }
                }
            } else if cx == thisx {
                if thisy != (*tty).rupper && cy == thisy.wrapping_sub(1 as u_int)
                    && tty_term_has(term, tty_code_code::TTYC_CUU1) != 0
                {
                    tty_putcode(tty, tty_code_code::TTYC_CUU1);
                    break '_out;
                } else if thisy != (*tty).rlower && cy == thisy.wrapping_add(1 as u_int)
                    && tty_term_has(term, tty_code_code::TTYC_CUD1) != 0
                {
                    tty_putcode(tty, tty_code_code::TTYC_CUD1);
                    break '_out;
                } else {
                    change = thisy.wrapping_sub(cy) as ::core::ffi::c_int;
                    if abs(change) as u_int > cy
                        || change < 0 as ::core::ffi::c_int
                            && cy.wrapping_sub(change as u_int) > (*tty).rlower
                        || change > 0 as ::core::ffi::c_int
                            && cy.wrapping_sub(change as u_int) < (*tty).rupper
                    {
                        if tty_term_has(term, tty_code_code::TTYC_VPA) != 0 {
                            tty_putcode_i(
                                tty,
                                tty_code_code::TTYC_VPA,
                                cy as ::core::ffi::c_int,
                            );
                            break '_out;
                        }
                    } else if change > 0 as ::core::ffi::c_int
                        && tty_term_has(term, tty_code_code::TTYC_CUU) != 0
                    {
                        tty_putcode_i(tty, tty_code_code::TTYC_CUU, change);
                        break '_out;
                    } else if change < 0 as ::core::ffi::c_int
                        && tty_term_has(term, tty_code_code::TTYC_CUD) != 0
                    {
                        tty_putcode_i(tty, tty_code_code::TTYC_CUD, -change);
                        break '_out;
                    }
                }
            }
        }
        tty_putcode_ii(
            tty,
            tty_code_code::TTYC_CUP,
            cy as ::core::ffi::c_int,
            cx as ::core::ffi::c_int,
        );
    }
    (*tty).cx = cx;
    (*tty).cy = cy;
}
unsafe extern "C" fn tty_hyperlink(
    mut tty: *mut tty,
    mut gc: *const grid_cell,
    mut hl: *mut hyperlinks,
) {
    let mut uri: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut id: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    if (*gc).link == (*tty).cell.link {
        return;
    }
    (*tty).cell.link = (*gc).link;
    if hl.is_null() {
        return;
    }
    if (*gc).link == 0 as u_int
        || hyperlinks_get(
            hl,
            (*gc).link,
            &raw mut uri,
            ::core::ptr::null_mut::<*const ::core::ffi::c_char>(),
            &raw mut id,
        ) == 0
    {
        tty_putcode_ss(
            tty,
            tty_code_code::TTYC_HLS,
            b"\0".as_ptr() as *const ::core::ffi::c_char,
            b"\0".as_ptr() as *const ::core::ffi::c_char,
        );
    } else {
        tty_putcode_ss(tty, tty_code_code::TTYC_HLS, id, uri);
    };
}
unsafe extern "C" fn tty_dim_default_colour(
    mut tty: *mut tty,
    mut c: ::core::ffi::c_int,
    mut foreground: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut theme: client_theme = client_theme::THEME_UNKNOWN;
    if !(c == 8 as ::core::ffi::c_int || c == 9 as ::core::ffi::c_int) {
        return c;
    }
    if foreground != 0 && (*tty).fg != -1 as ::core::ffi::c_int {
        return (*tty).fg;
    }
    if foreground == 0 && (*tty).bg != -1 as ::core::ffi::c_int {
        return (*tty).bg;
    }
    theme = (*(*tty).client).theme;
    if theme.0 == client_theme::THEME_DARK.0 {
        return if foreground != 0 {
            7 as ::core::ffi::c_int
        } else {
            0 as ::core::ffi::c_int
        };
    }
    if theme.0 == client_theme::THEME_LIGHT.0 {
        return if foreground != 0 {
            0 as ::core::ffi::c_int
        } else {
            7 as ::core::ffi::c_int
        };
    }
    return c;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_attributes(
    mut tty: *mut tty,
    mut gc: *const grid_cell,
    mut style_ctx: *const tty_style_ctx,
) {
    let mut tc: *mut grid_cell = &raw mut (*tty).cell;
    let mut gc2: grid_cell = grid_cell {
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
    let mut palette: *mut colour_palette = ::core::ptr::null_mut::<colour_palette>();
    let mut changed: ::core::ffi::c_int = 0;
    if style_ctx.is_null() {
        style_ctx = &raw mut tty_default_style_ctx;
    }
    palette = (*style_ctx).palette;
    memcpy(
        &raw mut gc2 as *mut ::core::ffi::c_void,
        gc as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    if !((*gc).flags as ::core::ffi::c_int) & GRID_FLAG_NOPALETTE != 0 {
        if gc2.fg == 8 as ::core::ffi::c_int {
            gc2.fg = (*(*style_ctx).defaults).fg;
        }
        if gc2.bg == 8 as ::core::ffi::c_int {
            gc2.bg = (*(*style_ctx).defaults).bg;
        }
        if !palette.is_null() {
            changed = colour_palette_get(palette, gc2.fg);
            if changed != -1 as ::core::ffi::c_int {
                gc2.fg = changed;
            }
            changed = colour_palette_get(palette, gc2.bg);
            if changed != -1 as ::core::ffi::c_int {
                gc2.bg = changed;
            }
        }
    }
    gc2.fg = tty_map_theme_colour(tty, gc2.fg);
    gc2.bg = tty_map_theme_colour(tty, gc2.bg);
    gc2.us = tty_map_theme_colour(tty, gc2.us);
    if (*style_ctx).dim != 0 as u_int {
        gc2.fg = tty_dim_default_colour(tty, gc2.fg, 1 as ::core::ffi::c_int);
        gc2.bg = tty_dim_default_colour(tty, gc2.bg, 0 as ::core::ffi::c_int);
        changed = colour_dim(gc2.fg, (*style_ctx).dim);
        if changed != -1 as ::core::ffi::c_int {
            gc2.fg = changed;
        }
        changed = colour_dim(gc2.bg, (*style_ctx).dim);
        if changed != -1 as ::core::ffi::c_int {
            gc2.bg = changed;
        }
    }
    if gc2.attr as ::core::ffi::c_int == (*tty).last_cell.attr as ::core::ffi::c_int
        && gc2.fg == (*tty).last_cell.fg && gc2.bg == (*tty).last_cell.bg
        && gc2.us == (*tty).last_cell.us && gc2.link == (*tty).last_cell.link
    {
        return;
    }
    if tty_term_has((*tty).term, tty_code_code::TTYC_SETAB) == 0 {
        if gc2.attr as ::core::ffi::c_int & GRID_ATTR_REVERSE != 0 {
            if gc2.fg != 7 as ::core::ffi::c_int
                && !(gc2.fg == 8 as ::core::ffi::c_int
                    || gc2.fg == 9 as ::core::ffi::c_int)
            {
                gc2.attr = (gc2.attr as ::core::ffi::c_int & !GRID_ATTR_REVERSE)
                    as u_short;
            }
        } else if gc2.bg != 0 as ::core::ffi::c_int
            && !(gc2.bg == 8 as ::core::ffi::c_int || gc2.bg == 9 as ::core::ffi::c_int)
        {
            gc2.attr = (gc2.attr as ::core::ffi::c_int | GRID_ATTR_REVERSE) as u_short;
        }
    }
    tty_check_fg(tty, palette, &raw mut gc2);
    tty_check_bg(tty, palette, &raw mut gc2);
    tty_check_us(tty, palette, &raw mut gc2);
    if (*tc).attr as ::core::ffi::c_int & !(gc2.attr as ::core::ffi::c_int) != 0
        || (*tc).us != gc2.us && gc2.us == 0 as ::core::ffi::c_int
    {
        tty_reset(tty);
    }
    tty_colours(tty, &raw mut gc2);
    changed = gc2.attr as ::core::ffi::c_int & !((*tc).attr as ::core::ffi::c_int);
    (*tc).attr = gc2.attr;
    if changed & GRID_ATTR_BRIGHT != 0 {
        tty_putcode(tty, tty_code_code::TTYC_BOLD);
    }
    if changed & GRID_ATTR_DIM != 0 {
        tty_putcode(tty, tty_code_code::TTYC_DIM);
    }
    if changed & GRID_ATTR_ITALICS != 0 {
        tty_set_italics(tty);
    }
    if changed & GRID_ATTR_ALL_UNDERSCORE != 0 {
        if changed & GRID_ATTR_UNDERSCORE != 0 {
            tty_putcode(tty, tty_code_code::TTYC_SMUL);
        } else if changed & GRID_ATTR_UNDERSCORE_2 != 0 {
            tty_putcode_i(tty, tty_code_code::TTYC_SMULX, 2 as ::core::ffi::c_int);
        } else if changed & GRID_ATTR_UNDERSCORE_3 != 0 {
            tty_putcode_i(tty, tty_code_code::TTYC_SMULX, 3 as ::core::ffi::c_int);
        } else if changed & GRID_ATTR_UNDERSCORE_4 != 0 {
            tty_putcode_i(tty, tty_code_code::TTYC_SMULX, 4 as ::core::ffi::c_int);
        } else if changed & GRID_ATTR_UNDERSCORE_5 != 0 {
            tty_putcode_i(tty, tty_code_code::TTYC_SMULX, 5 as ::core::ffi::c_int);
        }
    }
    if changed & GRID_ATTR_BLINK != 0 {
        tty_putcode(tty, tty_code_code::TTYC_BLINK);
    }
    if changed & GRID_ATTR_REVERSE != 0 {
        if tty_term_has((*tty).term, tty_code_code::TTYC_REV) != 0 {
            tty_putcode(tty, tty_code_code::TTYC_REV);
        } else if tty_term_has((*tty).term, tty_code_code::TTYC_SMSO) != 0 {
            tty_putcode(tty, tty_code_code::TTYC_SMSO);
        }
    }
    if changed & GRID_ATTR_HIDDEN != 0 {
        tty_putcode(tty, tty_code_code::TTYC_INVIS);
    }
    if changed & GRID_ATTR_STRIKETHROUGH != 0 {
        tty_putcode(tty, tty_code_code::TTYC_SMXX);
    }
    if changed & GRID_ATTR_OVERLINE != 0 {
        tty_putcode(tty, tty_code_code::TTYC_SMOL);
    }
    if changed & GRID_ATTR_CHARSET != 0 && tty_acs_needed(tty) != 0 {
        tty_putcode(tty, tty_code_code::TTYC_SMACS);
    }
    tty_hyperlink(tty, gc, (*style_ctx).hyperlinks);
    memcpy(
        &raw mut (*tty).last_cell as *mut ::core::ffi::c_void,
        &raw mut gc2 as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
}
unsafe extern "C" fn tty_colours(mut tty: *mut tty, mut gc: *const grid_cell) {
    let mut tc: *mut grid_cell = &raw mut (*tty).cell;
    if (*gc).fg == (*tc).fg && (*gc).bg == (*tc).bg && (*gc).us == (*tc).us {
        return;
    }
    if (*gc).fg == 8 as ::core::ffi::c_int || (*gc).fg == 9 as ::core::ffi::c_int
        || ((*gc).bg == 8 as ::core::ffi::c_int || (*gc).bg == 9 as ::core::ffi::c_int)
    {
        if tty_term_flag((*tty).term, tty_code_code::TTYC_AX) == 0 {
            tty_reset(tty);
        } else {
            if ((*gc).fg == 8 as ::core::ffi::c_int
                || (*gc).fg == 9 as ::core::ffi::c_int)
                && !((*tc).fg == 8 as ::core::ffi::c_int
                    || (*tc).fg == 9 as ::core::ffi::c_int)
            {
                tty_puts(tty, b"\x1B[39m\0".as_ptr() as *const ::core::ffi::c_char);
                (*tc).fg = (*gc).fg;
            }
            if ((*gc).bg == 8 as ::core::ffi::c_int
                || (*gc).bg == 9 as ::core::ffi::c_int)
                && !((*tc).bg == 8 as ::core::ffi::c_int
                    || (*tc).bg == 9 as ::core::ffi::c_int)
            {
                tty_puts(tty, b"\x1B[49m\0".as_ptr() as *const ::core::ffi::c_char);
                (*tc).bg = (*gc).bg;
            }
        }
    }
    if !((*gc).fg == 8 as ::core::ffi::c_int || (*gc).fg == 9 as ::core::ffi::c_int)
        && (*gc).fg != (*tc).fg
    {
        tty_colours_fg(tty, gc);
    }
    if !((*gc).bg == 8 as ::core::ffi::c_int || (*gc).bg == 9 as ::core::ffi::c_int)
        && (*gc).bg != (*tc).bg
    {
        tty_colours_bg(tty, gc);
    }
    if (*gc).us != (*tc).us {
        tty_colours_us(tty, gc);
    }
}
unsafe extern "C" fn tty_map_theme_colour(
    mut tty: *mut tty,
    mut colour: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut n: u_int = 0;
    let mut m: ::core::ffi::c_int = 0;
    if !colour & COLOUR_FLAG_THEME != 0 {
        return colour;
    }
    n = (colour & 0xff as ::core::ffi::c_int) as u_int;
    if n >= COLOUR_THEME_COUNT as u_int {
        return 8 as ::core::ffi::c_int;
    }
    if tty.is_null()
        || {
            c = (*tty).client as *mut client;
            c.is_null()
        }
    {
        return 8 as ::core::ffi::c_int;
    }
    m = (*c).theme_colours[n as usize];
    if m == -1 as ::core::ffi::c_int || m & COLOUR_FLAG_THEME != 0 {
        return 8 as ::core::ffi::c_int;
    }
    return m;
}
unsafe extern "C" fn tty_check_fg(
    mut tty: *mut tty,
    mut palette: *mut colour_palette,
    mut gc: *mut grid_cell,
) {
    let mut r: u_char = 0;
    let mut g: u_char = 0;
    let mut b: u_char = 0;
    let mut colours: u_int = 0;
    let mut c: ::core::ffi::c_int = 0;
    if !((*gc).flags as ::core::ffi::c_int) & GRID_FLAG_NOPALETTE != 0 {
        c = (*gc).fg;
        if c < 8 as ::core::ffi::c_int
            && (*gc).attr as ::core::ffi::c_int & GRID_ATTR_BRIGHT != 0
            && tty_term_has((*tty).term, tty_code_code::TTYC_NOBR) == 0
        {
            c += 90 as ::core::ffi::c_int;
        }
        c = colour_palette_get(palette, c);
        if c != -1 as ::core::ffi::c_int {
            (*gc).fg = c;
        }
    }
    (*gc).fg = tty_map_theme_colour(tty, (*gc).fg);
    if (*gc).fg & COLOUR_FLAG_RGB != 0 {
        if (*(*tty).term).flags & TERM_RGBCOLOURS != 0 {
            return;
        }
        colour_split_rgb((*gc).fg, &raw mut r, &raw mut g, &raw mut b);
        (*gc).fg = colour_find_rgb(r, g, b);
    }
    if (*(*tty).term).flags & TERM_256COLOURS != 0 {
        colours = 256 as u_int;
    } else {
        colours = tty_term_number((*tty).term, tty_code_code::TTYC_COLORS) as u_int;
    }
    if (*gc).fg & COLOUR_FLAG_256 != 0 {
        if colours >= 256 as u_int {
            return;
        }
        (*gc).fg = colour_256to16((*gc).fg);
        if !(*gc).fg & 8 as ::core::ffi::c_int != 0 {
            return;
        }
        (*gc).fg &= 7 as ::core::ffi::c_int;
        if colours >= 16 as u_int {
            (*gc).fg += 90 as ::core::ffi::c_int;
        } else if (*gc).fg == 0 as ::core::ffi::c_int
            && (*gc).bg == 0 as ::core::ffi::c_int
        {
            (*gc).fg = 7 as ::core::ffi::c_int;
        } else if (*gc).fg == 7 as ::core::ffi::c_int
            && (*gc).bg == 7 as ::core::ffi::c_int
        {
            (*gc).fg = 0 as ::core::ffi::c_int;
        }
        return;
    }
    if (*gc).fg >= 90 as ::core::ffi::c_int && (*gc).fg <= 97 as ::core::ffi::c_int
        && colours < 16 as u_int
    {
        (*gc).fg -= 90 as ::core::ffi::c_int;
        (*gc).attr = ((*gc).attr as ::core::ffi::c_int | GRID_ATTR_BRIGHT) as u_short;
    }
}
unsafe extern "C" fn tty_check_bg(
    mut tty: *mut tty,
    mut palette: *mut colour_palette,
    mut gc: *mut grid_cell,
) {
    let mut r: u_char = 0;
    let mut g: u_char = 0;
    let mut b: u_char = 0;
    let mut colours: u_int = 0;
    let mut c: ::core::ffi::c_int = 0;
    if !((*gc).flags as ::core::ffi::c_int) & GRID_FLAG_NOPALETTE != 0 {
        c = colour_palette_get(palette, (*gc).bg);
        if c != -1 as ::core::ffi::c_int {
            (*gc).bg = c;
        }
    }
    (*gc).bg = tty_map_theme_colour(tty, (*gc).bg);
    if (*gc).bg & COLOUR_FLAG_RGB != 0 {
        if (*(*tty).term).flags & TERM_RGBCOLOURS != 0 {
            return;
        }
        colour_split_rgb((*gc).bg, &raw mut r, &raw mut g, &raw mut b);
        (*gc).bg = colour_find_rgb(r, g, b);
    }
    if (*(*tty).term).flags & TERM_256COLOURS != 0 {
        colours = 256 as u_int;
    } else {
        colours = tty_term_number((*tty).term, tty_code_code::TTYC_COLORS) as u_int;
    }
    if (*gc).bg & COLOUR_FLAG_256 != 0 {
        if colours >= 256 as u_int {
            return;
        }
        (*gc).bg = colour_256to16((*gc).bg);
        if !(*gc).bg & 8 as ::core::ffi::c_int != 0 {
            return;
        }
        (*gc).bg &= 7 as ::core::ffi::c_int;
        if colours >= 16 as u_int {
            (*gc).bg += 90 as ::core::ffi::c_int;
        }
        return;
    }
    if (*gc).bg >= 90 as ::core::ffi::c_int && (*gc).bg <= 97 as ::core::ffi::c_int
        && colours < 16 as u_int
    {
        (*gc).bg -= 90 as ::core::ffi::c_int;
    }
}
unsafe extern "C" fn tty_check_us(
    mut tty: *mut tty,
    mut palette: *mut colour_palette,
    mut gc: *mut grid_cell,
) {
    let mut c: ::core::ffi::c_int = 0;
    if !((*gc).flags as ::core::ffi::c_int) & GRID_FLAG_NOPALETTE != 0 {
        c = colour_palette_get(palette, (*gc).us);
        if c != -1 as ::core::ffi::c_int {
            (*gc).us = c;
        }
    }
    (*gc).us = tty_map_theme_colour(tty, (*gc).us);
    if tty_term_has((*tty).term, tty_code_code::TTYC_SETULC1) == 0 {
        c = colour_force_rgb((*gc).us);
        if c == -1 as ::core::ffi::c_int {
            (*gc).us = 8 as ::core::ffi::c_int;
        } else {
            (*gc).us = c;
        }
    }
}
unsafe extern "C" fn tty_colours_fg(mut tty: *mut tty, mut gc: *const grid_cell) {
    let mut tc: *mut grid_cell = &raw mut (*tty).cell;
    let mut s: [::core::ffi::c_char; 32] = [0; 32];
    if (*tty).cell.fg >= 90 as ::core::ffi::c_int
        && (*tty).cell.bg <= 97 as ::core::ffi::c_int
        && ((*gc).fg < 90 as ::core::ffi::c_int || (*gc).fg > 97 as ::core::ffi::c_int)
    {
        tty_reset(tty);
    }
    if (*gc).fg & COLOUR_FLAG_RGB != 0 || (*gc).fg & COLOUR_FLAG_256 != 0 {
        if tty_try_colour(tty, (*gc).fg, b"38\0".as_ptr() as *const ::core::ffi::c_char)
            != 0 as ::core::ffi::c_int
        {
            return;
        }
    } else if (*gc).fg >= 90 as ::core::ffi::c_int
        && (*gc).fg <= 97 as ::core::ffi::c_int
    {
        if (*(*tty).term).flags & TERM_256COLOURS != 0 {
            xsnprintf(
                &raw mut s as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 32]>(),
                b"\x1B[%dm\0".as_ptr() as *const ::core::ffi::c_char,
                (*gc).fg,
            );
            tty_puts(tty, &raw mut s as *mut ::core::ffi::c_char);
        } else {
            tty_putcode_i(
                tty,
                tty_code_code::TTYC_SETAF,
                (*gc).fg - 90 as ::core::ffi::c_int + 8 as ::core::ffi::c_int,
            );
        }
    } else {
        tty_putcode_i(tty, tty_code_code::TTYC_SETAF, (*gc).fg);
    }
    (*tc).fg = (*gc).fg;
}
unsafe extern "C" fn tty_colours_bg(mut tty: *mut tty, mut gc: *const grid_cell) {
    let mut tc: *mut grid_cell = &raw mut (*tty).cell;
    let mut s: [::core::ffi::c_char; 32] = [0; 32];
    if (*gc).bg & COLOUR_FLAG_RGB != 0 || (*gc).bg & COLOUR_FLAG_256 != 0 {
        if tty_try_colour(tty, (*gc).bg, b"48\0".as_ptr() as *const ::core::ffi::c_char)
            != 0 as ::core::ffi::c_int
        {
            return;
        }
    } else if (*gc).bg >= 90 as ::core::ffi::c_int
        && (*gc).bg <= 97 as ::core::ffi::c_int
    {
        if (*(*tty).term).flags & TERM_256COLOURS != 0 {
            xsnprintf(
                &raw mut s as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 32]>(),
                b"\x1B[%dm\0".as_ptr() as *const ::core::ffi::c_char,
                (*gc).bg + 10 as ::core::ffi::c_int,
            );
            tty_puts(tty, &raw mut s as *mut ::core::ffi::c_char);
        } else {
            tty_putcode_i(
                tty,
                tty_code_code::TTYC_SETAB,
                (*gc).bg - 90 as ::core::ffi::c_int + 8 as ::core::ffi::c_int,
            );
        }
    } else {
        tty_putcode_i(tty, tty_code_code::TTYC_SETAB, (*gc).bg);
    }
    (*tc).bg = (*gc).bg;
}
unsafe extern "C" fn tty_colours_us(mut tty: *mut tty, mut gc: *const grid_cell) {
    let mut tc: *mut grid_cell = &raw mut (*tty).cell;
    let mut c: u_int = 0;
    let mut r: u_char = 0;
    let mut g: u_char = 0;
    let mut b: u_char = 0;
    if (*gc).us == 8 as ::core::ffi::c_int || (*gc).us == 9 as ::core::ffi::c_int {
        tty_putcode(tty, tty_code_code::TTYC_OL);
    } else {
        if !(*gc).us & COLOUR_FLAG_RGB != 0 {
            c = (*gc).us as u_int;
            if !c & COLOUR_FLAG_256 as u_int != 0
                && (c >= 90 as u_int && c <= 97 as u_int)
            {
                c = c.wrapping_sub(82 as u_int);
            }
            tty_putcode_i(
                tty,
                tty_code_code::TTYC_SETULC1,
                (c & !COLOUR_FLAG_256 as u_int) as ::core::ffi::c_int,
            );
            return;
        }
        colour_split_rgb((*gc).us, &raw mut r, &raw mut g, &raw mut b);
        c = (65536 as ::core::ffi::c_int * r as ::core::ffi::c_int
            + 256 as ::core::ffi::c_int * g as ::core::ffi::c_int
            + b as ::core::ffi::c_int) as u_int;
        if tty_term_has((*tty).term, tty_code_code::TTYC_SETULC) != 0 {
            tty_putcode_i(tty, tty_code_code::TTYC_SETULC, c as ::core::ffi::c_int);
        } else if tty_term_has((*tty).term, tty_code_code::TTYC_SETAL) != 0
            && tty_term_has((*tty).term, tty_code_code::TTYC_RGB) != 0
        {
            tty_putcode_i(tty, tty_code_code::TTYC_SETAL, c as ::core::ffi::c_int);
        }
    }
    (*tc).us = (*gc).us;
}
unsafe extern "C" fn tty_try_colour(
    mut tty: *mut tty,
    mut colour: ::core::ffi::c_int,
    mut r#type: *const ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut r: u_char = 0;
    let mut g: u_char = 0;
    let mut b: u_char = 0;
    if colour & COLOUR_FLAG_256 != 0 {
        if *r#type as ::core::ffi::c_int == '3' as ::core::ffi::c_int
            && tty_term_has((*tty).term, tty_code_code::TTYC_SETAF) != 0
        {
            tty_putcode_i(
                tty,
                tty_code_code::TTYC_SETAF,
                colour & 0xff as ::core::ffi::c_int,
            );
        } else if tty_term_has((*tty).term, tty_code_code::TTYC_SETAB) != 0 {
            tty_putcode_i(
                tty,
                tty_code_code::TTYC_SETAB,
                colour & 0xff as ::core::ffi::c_int,
            );
        }
        return 0 as ::core::ffi::c_int;
    }
    if colour & COLOUR_FLAG_RGB != 0 {
        colour_split_rgb(
            colour & 0xffffff as ::core::ffi::c_int,
            &raw mut r,
            &raw mut g,
            &raw mut b,
        );
        if *r#type as ::core::ffi::c_int == '3' as ::core::ffi::c_int
            && tty_term_has((*tty).term, tty_code_code::TTYC_SETRGBF) != 0
        {
            tty_putcode_iii(
                tty,
                tty_code_code::TTYC_SETRGBF,
                r as ::core::ffi::c_int,
                g as ::core::ffi::c_int,
                b as ::core::ffi::c_int,
            );
        } else if tty_term_has((*tty).term, tty_code_code::TTYC_SETRGBB) != 0 {
            tty_putcode_iii(
                tty,
                tty_code_code::TTYC_SETRGBB,
                r as ::core::ffi::c_int,
                g as ::core::ffi::c_int,
                b as ::core::ffi::c_int,
            );
        }
        return 0 as ::core::ffi::c_int;
    }
    return -1 as ::core::ffi::c_int;
}
unsafe extern "C" fn tty_window_default_style(
    mut gc: *mut grid_cell,
    mut wp: *mut window_pane,
) {
    memcpy(
        gc as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    (*gc).fg = (*wp).palette.fg;
    (*gc).bg = (*wp).palette.bg;
}
unsafe extern "C" fn tty_style_changed(mut wp: *mut window_pane) {
    let mut oo: *mut options = (*wp).options;
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut sy: *mut style = ::core::ptr::null_mut::<style>();
    log_debug(b"%%%u: style changed\0".as_ptr() as *const ::core::ffi::c_char, (*wp).id);
    (*wp).flags &= !PANE_STYLECHANGED;
    ft = format_create(
        ::core::ptr::null_mut::<client>(),
        ::core::ptr::null_mut::<cmdq_item>(),
        (FORMAT_PANE | (*wp).id) as ::core::ffi::c_int,
        FORMAT_NOJOBS,
    );
    format_defaults(
        ft,
        ::core::ptr::null_mut::<client>(),
        ::core::ptr::null_mut::<session>(),
        ::core::ptr::null_mut::<winlink>(),
        wp,
    );
    tty_window_default_style(&raw mut (*wp).cached_active_gc, wp);
    sy = style_add(
        &raw mut (*wp).cached_active_gc,
        oo,
        b"window-active-style\0".as_ptr() as *const ::core::ffi::c_char,
        ft,
    );
    (*wp).cached_active_dim = (*sy).dim as u_int;
    tty_window_default_style(&raw mut (*wp).cached_gc, wp);
    sy = style_add(
        &raw mut (*wp).cached_gc,
        oo,
        b"window-style\0".as_ptr() as *const ::core::ffi::c_char,
        ft,
    );
    (*wp).cached_dim = (*sy).dim as u_int;
    format_free(ft);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_default_colours(
    mut gc: *mut grid_cell,
    mut wp: *mut window_pane,
    mut dim: *mut u_int,
) {
    if (*wp).flags & PANE_STYLECHANGED != 0 {
        tty_style_changed(wp);
    }
    memcpy(
        gc as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    if wp == (*(*wp).window).active
        && (*wp).cached_active_gc.fg != 8 as ::core::ffi::c_int
    {
        (*gc).fg = (*wp).cached_active_gc.fg;
    } else {
        (*gc).fg = (*wp).cached_gc.fg;
    }
    if wp == (*(*wp).window).active
        && (*wp).cached_active_gc.bg != 8 as ::core::ffi::c_int
    {
        (*gc).bg = (*wp).cached_active_gc.bg;
    } else {
        (*gc).bg = (*wp).cached_gc.bg;
    }
    if !dim.is_null() {
        if wp == (*(*wp).window).active {
            *dim = (*wp).cached_active_dim;
        } else {
            *dim = (*wp).cached_dim;
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_default_attributes(
    mut tty: *mut tty,
    mut bg: u_int,
    mut style_ctx: *const tty_style_ctx,
) {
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
    memcpy(
        &raw mut gc as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    gc.bg = bg as ::core::ffi::c_int;
    tty_attributes(tty, &raw mut gc, style_ctx);
}
unsafe extern "C" fn tty_clipboard_query_callback(
    mut fd: ::core::ffi::c_int,
    mut events: ::core::ffi::c_short,
    mut data: *mut ::core::ffi::c_void,
) {
    let mut tty: *mut tty = data as *mut tty;
    (*tty).flags &= !TTY_OSC52QUERY;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_clipboard_query(mut tty: *mut tty) {
    let mut tv: timeval = timeval {
        tv_sec: TTY_QUERY_TIMEOUT as __time_t,
        tv_usec: 0,
    };
    if (*tty).flags & TTY_STARTED != 0 && !(*tty).flags & TTY_OSC52QUERY != 0 {
        tty_putcode_ss(
            tty,
            tty_code_code::TTYC_MS,
            b"\0".as_ptr() as *const ::core::ffi::c_char,
            b"?\0".as_ptr() as *const ::core::ffi::c_char,
        );
        (*tty).flags |= TTY_OSC52QUERY;
        event_add(&raw mut (*tty).clipboard_timer, &raw mut tv);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_set_progress_bar(
    mut tty: *mut tty,
    mut pb: *mut progress_bar,
) {
    if tty_term_has((*tty).term, tty_code_code::TTYC_SPB) != 0 {
        tty_putcode_ii(
            tty,
            tty_code_code::TTYC_SPB,
            (*pb).state.0 as ::core::ffi::c_int,
            (*pb).progress,
        );
    }
}
pub const __INT_MAX__: ::core::ffi::c_int = 2147483647 as ::core::ffi::c_int;
