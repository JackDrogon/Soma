use ::c2rust_bitfields;
use ::libc;
unsafe extern "C" {
    pub type sockaddr_x25;
    pub type sockaddr_ns;
    pub type sockaddr_iso;
    pub type sockaddr_ipx;
    pub type sockaddr_inarp;
    pub type sockaddr_eon;
    pub type sockaddr_dl;
    pub type sockaddr_ax25;
    pub type sockaddr_at;
    pub type _IO_wide_data;
    pub type _IO_codecvt;
    pub type _IO_marker;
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
    pub type tmuxproc;
    unsafe fn socket(
        __domain: ::core::ffi::c_int,
        __type: ::core::ffi::c_int,
        __protocol: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn connect(
        __fd: ::core::ffi::c_int,
        __addr: __CONST_SOCKADDR_ARG,
        __len: socklen_t,
    ) -> ::core::ffi::c_int;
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
    unsafe fn strlen(__s: *const ::core::ffi::c_char) -> size_t;
    unsafe fn strerror(__errnum: ::core::ffi::c_int) -> *mut ::core::ffi::c_char;
    unsafe fn strsignal(__sig: ::core::ffi::c_int) -> *mut ::core::ffi::c_char;
    unsafe fn strlcpy(
        __dest: *mut ::core::ffi::c_char,
        __src: *const ::core::ffi::c_char,
        __n: size_t,
    ) -> usize;
    unsafe fn kill(__pid: __pid_t, __sig: ::core::ffi::c_int) -> ::core::ffi::c_int;
    unsafe fn sigemptyset(__set: *mut sigset_t) -> ::core::ffi::c_int;
    unsafe fn sigaction(
        __sig: ::core::ffi::c_int,
        __act: *const sigaction,
        __oact: *mut sigaction,
    ) -> ::core::ffi::c_int;
    unsafe fn close(__fd: ::core::ffi::c_int) -> ::core::ffi::c_int;
    unsafe fn closefrom(__lowfd: ::core::ffi::c_int);
    unsafe fn dup(__fd: ::core::ffi::c_int) -> ::core::ffi::c_int;
    static mut environ: *mut *mut ::core::ffi::c_char;
    unsafe fn execl(
        __path: *const ::core::ffi::c_char,
        __arg: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    unsafe fn getpid() -> __pid_t;
    unsafe fn getppid() -> __pid_t;
    unsafe fn ttyname(__fd: ::core::ffi::c_int) -> *mut ::core::ffi::c_char;
    unsafe fn isatty(__fd: ::core::ffi::c_int) -> ::core::ffi::c_int;
    unsafe fn unlink(__name: *const ::core::ffi::c_char) -> ::core::ffi::c_int;
    unsafe fn waitpid(
        __pid: __pid_t,
        __stat_loc: *mut ::core::ffi::c_int,
        __options: ::core::ffi::c_int,
    ) -> __pid_t;
    unsafe fn open(
        __file: *const ::core::ffi::c_char,
        __oflag: ::core::ffi::c_int,
        ...
    ) -> ::core::ffi::c_int;
    unsafe fn flock(
        __fd: ::core::ffi::c_int,
        __operation: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn __errno_location() -> *mut ::core::ffi::c_int;
    unsafe fn getenv(__name: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn setenv(
        __name: *const ::core::ffi::c_char,
        __value: *const ::core::ffi::c_char,
        __replace: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn system(__command: *const ::core::ffi::c_char) -> ::core::ffi::c_int;
    static mut stdout: *mut FILE;
    static mut stderr: *mut FILE;
    unsafe fn fflush(__stream: *mut FILE) -> ::core::ffi::c_int;
    unsafe fn fprintf(
        __stream: *mut FILE,
        __format: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    unsafe fn printf(__format: *const ::core::ffi::c_char, ...) -> ::core::ffi::c_int;
    unsafe fn cfgetospeed(__termios_p: *const termios) -> speed_t;
    unsafe fn cfgetispeed(__termios_p: *const termios) -> speed_t;
    unsafe fn cfsetospeed(
        __termios_p: *mut termios,
        __speed: speed_t,
    ) -> ::core::ffi::c_int;
    unsafe fn cfsetispeed(
        __termios_p: *mut termios,
        __speed: speed_t,
    ) -> ::core::ffi::c_int;
    unsafe fn tcgetattr(
        __fd: ::core::ffi::c_int,
        __termios_p: *mut termios,
    ) -> ::core::ffi::c_int;
    unsafe fn tcsetattr(
        __fd: ::core::ffi::c_int,
        __optional_actions: ::core::ffi::c_int,
        __termios_p: *const termios,
    ) -> ::core::ffi::c_int;
    unsafe fn cfmakeraw(__termios_p: *mut termios);
    unsafe fn free(__ptr: *mut ::core::ffi::c_void);
    unsafe fn xmalloc(_: size_t) -> *mut ::core::ffi::c_void;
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
    static mut global_s_options: *mut options;
    static mut global_w_options: *mut options;
    static mut global_environ: *mut environ;
    static mut socket_path: *const ::core::ffi::c_char;
    static mut shell_command: *const ::core::ffi::c_char;
    static mut ptm_fd: ::core::ffi::c_int;
    unsafe fn setblocking(_: ::core::ffi::c_int, _: ::core::ffi::c_int);
    unsafe fn shell_argv0(
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn find_cwd() -> *const ::core::ffi::c_char;
    unsafe fn find_home() -> *const ::core::ffi::c_char;
    unsafe fn proc_send(
        _: *mut tmuxpeer,
        _: msgtype,
        _: ::core::ffi::c_int,
        _: *const ::core::ffi::c_void,
        _: size_t,
    ) -> ::core::ffi::c_int;
    unsafe fn proc_start(_: *const ::core::ffi::c_char) -> *mut tmuxproc;
    unsafe fn proc_loop(
        _: *mut tmuxproc,
        _: Option<unsafe extern "C" fn() -> ::core::ffi::c_int>,
    );
    unsafe fn proc_exit(_: *mut tmuxproc);
    unsafe fn proc_set_signals(
        _: *mut tmuxproc,
        _: Option<unsafe extern "C" fn(::core::ffi::c_int) -> ()>,
    );
    unsafe fn proc_clear_signals(_: *mut tmuxproc, _: ::core::ffi::c_int);
    unsafe fn proc_add_peer(
        _: *mut tmuxproc,
        _: ::core::ffi::c_int,
        _: Option<unsafe extern "C" fn(*mut imsg, *mut ::core::ffi::c_void) -> ()>,
        _: *mut ::core::ffi::c_void,
    ) -> *mut tmuxpeer;
    unsafe fn proc_flush_peer(_: *mut tmuxpeer);
    unsafe fn options_free(_: *mut options);
    unsafe fn environ_free(_: *mut environ);
    unsafe fn tty_term_read_list(
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
        _: *mut *mut *mut ::core::ffi::c_char,
        _: *mut u_int,
        _: *mut *mut ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
    unsafe fn tty_term_free_list(_: *mut *mut ::core::ffi::c_char, _: u_int);
    unsafe fn args_from_vector(
        _: ::core::ffi::c_int,
        _: *mut *mut ::core::ffi::c_char,
    ) -> *mut args_value;
    unsafe fn args_free_values(_: *mut args_value, _: u_int);
    unsafe fn cmd_pack_argv(
        _: ::core::ffi::c_int,
        _: *mut *mut ::core::ffi::c_char,
        _: *mut ::core::ffi::c_char,
        _: size_t,
    ) -> ::core::ffi::c_int;
    unsafe fn cmd_list_free(_: *mut cmd_list);
    unsafe fn cmd_list_any_have(
        _: *mut cmd_list,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn cmd_parse_from_arguments(
        _: *mut args_value,
        _: u_int,
        _: *mut cmd_parse_input,
    ) -> *mut cmd_parse_result;
    unsafe fn file_write_left(_: *mut client_files) -> ::core::ffi::c_int;
    unsafe fn file_write_open(
        _: *mut client_files,
        _: *mut tmuxpeer,
        _: *mut imsg,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
        _: client_file_cb,
        _: *mut ::core::ffi::c_void,
    );
    unsafe fn file_write_data(_: *mut client_files, _: *mut imsg);
    unsafe fn file_write_close(_: *mut client_files, _: *mut imsg);
    unsafe fn file_read_open(
        _: *mut client_files,
        _: *mut tmuxpeer,
        _: *mut imsg,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
        _: client_file_cb,
        _: *mut ::core::ffi::c_void,
    );
    unsafe fn file_read_cancel(_: *mut client_files, _: *mut imsg);
    unsafe fn server_start(
        _: *mut tmuxproc,
        _: uint64_t,
        _: *mut event_base,
        _: ::core::ffi::c_int,
        _: *mut ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
    unsafe fn control_wait_exit(_: ::core::ffi::c_int);
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
    unsafe fn fatal(_: *const ::core::ffi::c_char, ...) -> !;
    unsafe fn fatalx(_: *const ::core::ffi::c_char, ...) -> !;
}
pub type __u_char = ::core::ffi::c_uchar;
pub type __u_short = ::core::ffi::c_ushort;
pub type __u_int = ::core::ffi::c_uint;
pub type __uint32_t = u32;
pub type __uint64_t = u64;
pub type __uid_t = ::core::ffi::c_uint;
pub type __off_t = ::core::ffi::c_long;
pub type __off64_t = ::core::ffi::c_long;
pub type __pid_t = ::core::ffi::c_int;
pub type __clock_t = ::core::ffi::c_long;
pub type __time_t = ::core::ffi::c_long;
pub type __suseconds_t = ::core::ffi::c_long;
pub type __socklen_t = ::core::ffi::c_uint;
pub type u_char = __u_char;
pub type u_short = __u_short;
pub type u_int = __u_int;
pub type pid_t = __pid_t;
pub type ssize_t = isize;
pub type time_t = __time_t;
pub type size_t = usize;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct __sigset_t {
    pub __val: [::core::ffi::c_ulong; 16],
}
pub type sigset_t = __sigset_t;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct timeval {
    pub tv_sec: __time_t,
    pub tv_usec: __suseconds_t,
}
pub type socklen_t = __socklen_t;
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct __socket_type(pub ::core::ffi::c_uint);
impl __socket_type {
    pub const SOCK_STREAM: Self = Self(1);
    pub const SOCK_DGRAM: Self = Self(2);
    pub const SOCK_RAW: Self = Self(3);
    pub const SOCK_RDM: Self = Self(4);
    pub const SOCK_SEQPACKET: Self = Self(5);
    pub const SOCK_DCCP: Self = Self(6);
    pub const SOCK_PACKET: Self = Self(10);
    pub const SOCK_CLOEXEC: Self = Self(524288);
    pub const SOCK_NONBLOCK: Self = Self(2048);
}
pub type sa_family_t = ::core::ffi::c_ushort;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct sockaddr {
    pub sa_family: sa_family_t,
    pub sa_data: [::core::ffi::c_char; 14],
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct sockaddr_un {
    pub sun_family: sa_family_t,
    pub sun_path: [::core::ffi::c_char; 108],
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct sockaddr_in6 {
    pub sin6_family: sa_family_t,
    pub sin6_port: in_port_t,
    pub sin6_flowinfo: uint32_t,
    pub sin6_addr: in6_addr,
    pub sin6_scope_id: uint32_t,
}
pub type uint32_t = u32;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct in6_addr {
    pub __in6_u: C2Rust_Unnamed,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed {
    pub __u6_addr8: [uint8_t; 16],
    pub __u6_addr16: [uint16_t; 8],
    pub __u6_addr32: [uint32_t; 4],
}
pub type uint16_t = u16;
pub type uint8_t = u8;
pub type in_port_t = uint16_t;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct sockaddr_in {
    pub sin_family: sa_family_t,
    pub sin_port: in_port_t,
    pub sin_addr: in_addr,
    pub sin_zero: [::core::ffi::c_uchar; 8],
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct in_addr {
    pub s_addr: in_addr_t,
}
pub type in_addr_t = uint32_t;
#[derive(Copy, Clone)]
#[repr(C)]
pub union __CONST_SOCKADDR_ARG {
    pub __sockaddr__: *const sockaddr,
    pub __sockaddr_at__: *const sockaddr_at,
    pub __sockaddr_ax25__: *const sockaddr_ax25,
    pub __sockaddr_dl__: *const sockaddr_dl,
    pub __sockaddr_eon__: *const sockaddr_eon,
    pub __sockaddr_in__: *const sockaddr_in,
    pub __sockaddr_in6__: *const sockaddr_in6,
    pub __sockaddr_inarp__: *const sockaddr_inarp,
    pub __sockaddr_ipx__: *const sockaddr_ipx,
    pub __sockaddr_iso__: *const sockaddr_iso,
    pub __sockaddr_ns__: *const sockaddr_ns,
    pub __sockaddr_un__: *const sockaddr_un,
    pub __sockaddr_x25__: *const sockaddr_x25,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union sigval {
    pub sival_int: ::core::ffi::c_int,
    pub sival_ptr: *mut ::core::ffi::c_void,
}
pub type __sigval_t = sigval;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct siginfo_t {
    pub si_signo: ::core::ffi::c_int,
    pub si_errno: ::core::ffi::c_int,
    pub si_code: ::core::ffi::c_int,
    pub __pad0: ::core::ffi::c_int,
    pub _sifields: C2Rust_Unnamed_0,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed_0 {
    pub _pad: [::core::ffi::c_int; 28],
    pub _kill: C2Rust_Unnamed_9,
    pub _timer: C2Rust_Unnamed_8,
    pub _rt: C2Rust_Unnamed_7,
    pub _sigchld: C2Rust_Unnamed_6,
    pub _sigfault: C2Rust_Unnamed_3,
    pub _sigpoll: C2Rust_Unnamed_2,
    pub _sigsys: C2Rust_Unnamed_1,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_1 {
    pub _call_addr: *mut ::core::ffi::c_void,
    pub _syscall: ::core::ffi::c_int,
    pub _arch: ::core::ffi::c_uint,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_2 {
    pub si_band: ::core::ffi::c_long,
    pub si_fd: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_3 {
    pub si_addr: *mut ::core::ffi::c_void,
    pub si_addr_lsb: ::core::ffi::c_short,
    pub _bounds: C2Rust_Unnamed_4,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed_4 {
    pub _addr_bnd: C2Rust_Unnamed_5,
    pub _pkey: __uint32_t,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_5 {
    pub _lower: *mut ::core::ffi::c_void,
    pub _upper: *mut ::core::ffi::c_void,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_6 {
    pub si_pid: __pid_t,
    pub si_uid: __uid_t,
    pub si_status: ::core::ffi::c_int,
    pub si_utime: __clock_t,
    pub si_stime: __clock_t,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_7 {
    pub si_pid: __pid_t,
    pub si_uid: __uid_t,
    pub si_sigval: __sigval_t,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_8 {
    pub si_tid: ::core::ffi::c_int,
    pub si_overrun: ::core::ffi::c_int,
    pub si_sigval: __sigval_t,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_9 {
    pub si_pid: __pid_t,
    pub si_uid: __uid_t,
}
pub type __sighandler_t = Option<unsafe extern "C" fn(::core::ffi::c_int) -> ()>;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct sigaction {
    pub __sigaction_handler: C2Rust_Unnamed_10,
    pub sa_mask: __sigset_t,
    pub sa_flags: ::core::ffi::c_int,
    pub sa_restorer: Option<unsafe extern "C" fn() -> ()>,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed_10 {
    pub sa_handler: __sighandler_t,
    pub sa_sigaction: Option<
        unsafe extern "C" fn(
            ::core::ffi::c_int,
            *mut siginfo_t,
            *mut ::core::ffi::c_void,
        ) -> (),
    >,
}
#[derive(Copy, Clone, ::c2rust_bitfields::BitfieldStruct)]
#[repr(C)]
pub struct _IO_FILE {
    pub _flags: ::core::ffi::c_int,
    pub _IO_read_ptr: *mut ::core::ffi::c_char,
    pub _IO_read_end: *mut ::core::ffi::c_char,
    pub _IO_read_base: *mut ::core::ffi::c_char,
    pub _IO_write_base: *mut ::core::ffi::c_char,
    pub _IO_write_ptr: *mut ::core::ffi::c_char,
    pub _IO_write_end: *mut ::core::ffi::c_char,
    pub _IO_buf_base: *mut ::core::ffi::c_char,
    pub _IO_buf_end: *mut ::core::ffi::c_char,
    pub _IO_save_base: *mut ::core::ffi::c_char,
    pub _IO_backup_base: *mut ::core::ffi::c_char,
    pub _IO_save_end: *mut ::core::ffi::c_char,
    pub _markers: *mut _IO_marker,
    pub _chain: *mut _IO_FILE,
    pub _fileno: ::core::ffi::c_int,
    #[bitfield(name = "_flags2", ty = "::core::ffi::c_int", bits = "0..=23")]
    pub _flags2: [u8; 3],
    pub _short_backupbuf: [::core::ffi::c_char; 1],
    pub _old_offset: __off_t,
    pub _cur_column: ::core::ffi::c_ushort,
    pub _vtable_offset: ::core::ffi::c_schar,
    pub _shortbuf: [::core::ffi::c_char; 1],
    pub _lock: *mut ::core::ffi::c_void,
    pub _offset: __off64_t,
    pub _codecvt: *mut _IO_codecvt,
    pub _wide_data: *mut _IO_wide_data,
    pub _freeres_list: *mut _IO_FILE,
    pub _freeres_buf: *mut ::core::ffi::c_void,
    pub _prevchain: *mut *mut _IO_FILE,
    pub _mode: ::core::ffi::c_int,
    pub _unused3: ::core::ffi::c_int,
    pub _total_written: __uint64_t,
    pub _unused2: [::core::ffi::c_char; 8],
}
pub type _IO_lock_t = ();
pub type FILE = _IO_FILE;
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
    pub c2rust_unnamed: C2Rust_Unnamed_12,
    pub c2rust_unnamed_0: C2Rust_Unnamed_11,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed_11 {
    pub __ospeed: speed_t,
    pub c_ospeed: speed_t,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed_12 {
    pub __ispeed: speed_t,
    pub c_ispeed: speed_t,
}
pub type uint64_t = u64;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct event {
    pub ev_evcallback: event_callback,
    pub ev_timeout_pos: C2Rust_Unnamed_18,
    pub ev_fd: ::core::ffi::c_int,
    pub ev_base: *mut event_base,
    pub ev_: C2Rust_Unnamed_13,
    pub ev_events: ::core::ffi::c_short,
    pub ev_res: ::core::ffi::c_short,
    pub ev_timeout: timeval,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed_13 {
    pub ev_io: C2Rust_Unnamed_16,
    pub ev_signal: C2Rust_Unnamed_14,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_14 {
    pub ev_signal_next: C2Rust_Unnamed_15,
    pub ev_ncalls: ::core::ffi::c_short,
    pub ev_pncalls: *mut ::core::ffi::c_short,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_15 {
    pub le_next: *mut event,
    pub le_prev: *mut *mut event,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_16 {
    pub ev_io_next: C2Rust_Unnamed_17,
    pub ev_timeout: timeval,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_17 {
    pub le_next: *mut event,
    pub le_prev: *mut *mut event,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed_18 {
    pub ev_next_with_common_timeout: C2Rust_Unnamed_19,
    pub min_heap_idx: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_19 {
    pub tqe_next: *mut event,
    pub tqe_prev: *mut *mut event,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct event_callback {
    pub evcb_active_next: C2Rust_Unnamed_21,
    pub evcb_flags: ::core::ffi::c_short,
    pub evcb_pri: uint8_t,
    pub evcb_closure: uint8_t,
    pub evcb_cb_union: C2Rust_Unnamed_20,
    pub evcb_arg: *mut ::core::ffi::c_void,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed_20 {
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
pub struct C2Rust_Unnamed_21 {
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
pub struct ibuf {
    pub entry: C2Rust_Unnamed_22,
    pub buf: *mut ::core::ffi::c_uchar,
    pub size: size_t,
    pub max: size_t,
    pub wpos: size_t,
    pub rpos: size_t,
    pub fd: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_22 {
    pub tqe_next: *mut ibuf,
    pub tqe_prev: *mut *mut ibuf,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct imsg_hdr {
    pub r#type: uint32_t,
    pub len: uint32_t,
    pub peerid: uint32_t,
    pub pid: uint32_t,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct imsg {
    pub hdr: imsg_hdr,
    pub data: *mut ::core::ffi::c_void,
    pub buf: *mut ibuf,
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
pub struct msg_command {
    pub argc: ::core::ffi::c_int,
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
    pub exit_type: C2Rust_Unnamed_46,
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
    pub entry: C2Rust_Unnamed_23,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_23 {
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
    pub entry: C2Rust_Unnamed_24,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_24 {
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
    pub c2rust_unnamed: C2Rust_Unnamed_25,
    pub flags: u_char,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed_25 {
    pub offset: u_int,
    pub data: C2Rust_Unnamed_26,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_26 {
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
    pub gentry: C2Rust_Unnamed_28,
    pub entry: C2Rust_Unnamed_27,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_27 {
    pub rbe_left: *mut session,
    pub rbe_right: *mut session,
    pub rbe_parent: *mut session,
    pub rbe_color: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_28 {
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
    pub entry: C2Rust_Unnamed_31,
    pub wentry: C2Rust_Unnamed_30,
    pub sentry: C2Rust_Unnamed_29,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_29 {
    pub tqe_next: *mut winlink,
    pub tqe_prev: *mut *mut winlink,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_30 {
    pub tqe_next: *mut winlink,
    pub tqe_prev: *mut *mut winlink,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_31 {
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
    pub alerts_entry: C2Rust_Unnamed_34,
    pub options: *mut options,
    pub references: u_int,
    pub winlinks: C2Rust_Unnamed_33,
    pub entry: C2Rust_Unnamed_32,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_32 {
    pub rbe_left: *mut window,
    pub rbe_right: *mut window,
    pub rbe_parent: *mut window,
    pub rbe_color: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_33 {
    pub tqh_first: *mut winlink,
    pub tqh_last: *mut *mut winlink,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_34 {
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
    pub entry: C2Rust_Unnamed_35,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_35 {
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
    pub modes: C2Rust_Unnamed_40,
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
    pub entry: C2Rust_Unnamed_39,
    pub sentry: C2Rust_Unnamed_38,
    pub zentry: C2Rust_Unnamed_37,
    pub tree_entry: C2Rust_Unnamed_36,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_36 {
    pub rbe_left: *mut window_pane,
    pub rbe_right: *mut window_pane,
    pub rbe_parent: *mut window_pane,
    pub rbe_color: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_37 {
    pub tqe_next: *mut window_pane,
    pub tqe_prev: *mut *mut window_pane,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_38 {
    pub tqe_next: *mut window_pane,
    pub tqe_prev: *mut *mut window_pane,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_39 {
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
pub struct C2Rust_Unnamed_40 {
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
    pub entry: C2Rust_Unnamed_41,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_41 {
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
    pub entry: C2Rust_Unnamed_42,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_42 {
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
    pub entry: C2Rust_Unnamed_43,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_43 {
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
    pub entry: C2Rust_Unnamed_44,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_44 {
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
    pub entry: C2Rust_Unnamed_45,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_45 {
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
pub struct C2Rust_Unnamed_46(pub ::core::ffi::c_uint);
impl C2Rust_Unnamed_46 {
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
    pub entry: C2Rust_Unnamed_47,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_47 {
    pub le_next: *mut tty_term,
    pub le_prev: *mut *mut tty_term,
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
    pub c2rust_unnamed: C2Rust_Unnamed_49,
    pub cached: *mut ::core::ffi::c_char,
    pub entry: C2Rust_Unnamed_48,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_48 {
    pub tqe_next: *mut args_value,
    pub tqe_prev: *mut *mut args_value,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed_49 {
    pub string: *mut ::core::ffi::c_char,
    pub cmdlist: *mut cmd_list,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct cmd_parse_status(pub ::core::ffi::c_uint);
impl cmd_parse_status {
    pub const CMD_PARSE_ERROR: Self = Self(0);
    pub const CMD_PARSE_SUCCESS: Self = Self(1);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd_parse_result {
    pub status: cmd_parse_status,
    pub cmdlist: *mut cmd_list,
    pub error: *mut ::core::ffi::c_char,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd_parse_input {
    pub flags: ::core::ffi::c_int,
    pub file: *const ::core::ffi::c_char,
    pub line: u_int,
    pub item: *mut cmdq_item,
    pub c: *mut client,
    pub fs: cmd_find_state,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct C2Rust_Unnamed_50(pub ::core::ffi::c_uint);
impl C2Rust_Unnamed_50 {
    pub const CLIENT_EXIT_NONE: Self = Self(0);
    pub const CLIENT_EXIT_DETACHED: Self = Self(1);
    pub const CLIENT_EXIT_DETACHED_HUP: Self = Self(2);
    pub const CLIENT_EXIT_LOST_TTY: Self = Self(3);
    pub const CLIENT_EXIT_TERMINATED: Self = Self(4);
    pub const CLIENT_EXIT_LOST_SERVER: Self = Self(5);
    pub const CLIENT_EXIT_EXITED: Self = Self(6);
    pub const CLIENT_EXIT_SERVER_EXITED: Self = Self(7);
    pub const CLIENT_EXIT_MESSAGE_PROVIDED: Self = Self(8);
}
pub const SIG_DFL: __sighandler_t = None;
pub const SIGTERM: ::core::ffi::c_int = 15;
pub const SIGHUP: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const PF_LOCAL: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const PF_UNIX: ::core::ffi::c_int = PF_LOCAL;
pub const AF_UNIX: ::core::ffi::c_int = PF_UNIX;
pub const WNOHANG: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const SIGTSTP: ::core::ffi::c_int = 20 as ::core::ffi::c_int;
pub const SIGCONT: ::core::ffi::c_int = 18;
pub const SIGCHLD: ::core::ffi::c_int = 17 as ::core::ffi::c_int;
pub const SIGWINCH: ::core::ffi::c_int = 28;
pub const SA_RESTART: ::core::ffi::c_int = 0x10000000 as ::core::ffi::c_int;
pub const STDIN_FILENO: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const STDOUT_FILENO: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const STDERR_FILENO: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const ENAMETOOLONG: ::core::ffi::c_int = 36 as ::core::ffi::c_int;
pub const ECONNREFUSED: ::core::ffi::c_int = 111 as ::core::ffi::c_int;
pub const WAIT_ANY: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
pub const O_WRONLY: ::core::ffi::c_int = 0o1 as ::core::ffi::c_int;
pub const O_CREAT: ::core::ffi::c_int = 0o100 as ::core::ffi::c_int;
pub const LOCK_EX: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const LOCK_NB: ::core::ffi::c_int = 4 as ::core::ffi::c_int;
pub const ENOENT: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const EINTR: ::core::ffi::c_int = 4 as ::core::ffi::c_int;
pub const ECHILD: ::core::ffi::c_int = 10 as ::core::ffi::c_int;
pub const EAGAIN: ::core::ffi::c_int = 11 as ::core::ffi::c_int;
pub const VTIME: ::core::ffi::c_int = 5 as ::core::ffi::c_int;
pub const VMIN: ::core::ffi::c_int = 6 as ::core::ffi::c_int;
pub const ICRNL: ::core::ffi::c_int = 0o400 as ::core::ffi::c_int;
pub const IXANY: ::core::ffi::c_int = 0o4000 as ::core::ffi::c_int;
pub const OPOST: ::core::ffi::c_int = 0o1 as ::core::ffi::c_int;
pub const ONLCR: ::core::ffi::c_int = 0o4 as ::core::ffi::c_int;
pub const CS8: ::core::ffi::c_int = 0o60 as ::core::ffi::c_int;
pub const CREAD: ::core::ffi::c_int = 0o200 as ::core::ffi::c_int;
pub const HUPCL: ::core::ffi::c_int = 0o2000 as ::core::ffi::c_int;
pub const TCSANOW: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const TCSAFLUSH: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const NULL: *mut ::core::ffi::c_void = ::core::ptr::null_mut::<
    ::core::ffi::c_void,
>();
pub const IMSG_HEADER_SIZE: usize = ::core::mem::size_of::<imsg_hdr>();
pub const MAX_IMSGSIZE: ::core::ffi::c_int = 16384 as ::core::ffi::c_int;
pub const PROTOCOL_VERSION: ::core::ffi::c_int = 8 as ::core::ffi::c_int;
pub const CMD_STARTSERVER: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const CLIENT_LOGIN: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const CLIENT_NOSTARTSERVER: ::core::ffi::c_int = 0x1000 as ::core::ffi::c_int;
pub const CLIENT_CONTROL: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const CLIENT_CONTROLCONTROL: ::core::ffi::c_int = 0x4000 as ::core::ffi::c_int;
pub const CLIENT_STARTSERVER: ::core::ffi::c_int = 0x10000000 as ::core::ffi::c_int;
pub const CLIENT_CONTROL_WAITEXIT: ::core::ffi::c_ulonglong = 0x200000000
    as ::core::ffi::c_ulonglong;
pub const CLIENT_WRITE_ACK: ::core::ffi::c_ulonglong = 0x4000000000
    as ::core::ffi::c_ulonglong;
static mut client_proc: *mut tmuxproc = ::core::ptr::null_mut::<tmuxproc>();
static mut client_peer: *mut tmuxpeer = ::core::ptr::null_mut::<tmuxpeer>();
static mut client_flags: uint64_t = 0;
static mut client_suspended: ::core::ffi::c_int = 0;
static mut client_exitreason: C2Rust_Unnamed_50 = C2Rust_Unnamed_50::CLIENT_EXIT_NONE;
static mut client_exitflag: ::core::ffi::c_int = 0;
static mut client_exitval: ::core::ffi::c_int = 0;
static mut client_exittype: msgtype = msgtype(0);
static mut client_exitsession: *const ::core::ffi::c_char = ::core::ptr::null::<
    ::core::ffi::c_char,
>();
static mut client_exitmessage: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
    ::core::ffi::c_char,
>();
static mut client_execshell: *const ::core::ffi::c_char = ::core::ptr::null::<
    ::core::ffi::c_char,
>();
static mut client_execcmd: *const ::core::ffi::c_char = ::core::ptr::null::<
    ::core::ffi::c_char,
>();
static mut client_attached: ::core::ffi::c_int = 0;
static mut client_files: client_files = client_files {
    rbh_root: ::core::ptr::null_mut::<client_file>(),
};
unsafe extern "C" fn client_get_lock(
    mut lockfile: *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut lockfd: ::core::ffi::c_int = 0;
    log_debug(b"lock file is %s\0".as_ptr() as *const ::core::ffi::c_char, lockfile);
    lockfd = open(lockfile, O_WRONLY | O_CREAT, 0o600 as ::core::ffi::c_int);
    if lockfd == -1 as ::core::ffi::c_int {
        log_debug(
            b"open failed: %s\0".as_ptr() as *const ::core::ffi::c_char,
            strerror(*__errno_location()),
        );
        return -1 as ::core::ffi::c_int;
    }
    if flock(lockfd, LOCK_EX | LOCK_NB) == -1 as ::core::ffi::c_int {
        log_debug(
            b"flock failed: %s\0".as_ptr() as *const ::core::ffi::c_char,
            strerror(*__errno_location()),
        );
        if *__errno_location() != EAGAIN {
            return lockfd;
        }
        while flock(lockfd, LOCK_EX) == -1 as ::core::ffi::c_int
            && *__errno_location() == EINTR
        {}
        close(lockfd);
        return -2 as ::core::ffi::c_int;
    }
    log_debug(b"flock succeeded\0".as_ptr() as *const ::core::ffi::c_char);
    return lockfd;
}
unsafe extern "C" fn client_connect(
    mut base: *mut event_base,
    mut path: *const ::core::ffi::c_char,
    mut flags: uint64_t,
) -> ::core::ffi::c_int {
    let mut sa: sockaddr_un = sockaddr_un {
        sun_family: 0,
        sun_path: [0; 108],
    };
    let mut size: size_t = 0;
    let mut fd: ::core::ffi::c_int = 0;
    let mut lockfd: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
    let mut locked: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut lockfile: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    memset(
        &raw mut sa as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<sockaddr_un>(),
    );
    sa.sun_family = AF_UNIX as sa_family_t;
    size = strlcpy(
        &raw mut sa.sun_path as *mut ::core::ffi::c_char,
        path,
        ::core::mem::size_of::<[::core::ffi::c_char; 108]>(),
    ) as size_t;
    if size >= ::core::mem::size_of::<[::core::ffi::c_char; 108]>() {
        *__errno_location() = ENAMETOOLONG;
        return -1 as ::core::ffi::c_int;
    }
    log_debug(b"socket is %s\0".as_ptr() as *const ::core::ffi::c_char, path);
    '_failed: {
        loop {
            fd = socket(
                AF_UNIX,
                __socket_type::SOCK_STREAM.0 as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
            );
            if fd == -1 as ::core::ffi::c_int {
                return -1 as ::core::ffi::c_int;
            }
            log_debug(b"trying connect\0".as_ptr() as *const ::core::ffi::c_char);
            if connect(
                fd,
                __CONST_SOCKADDR_ARG {
                    __sockaddr__: &raw mut sa as *mut sockaddr as *const sockaddr,
                },
                ::core::mem::size_of::<sockaddr_un>() as socklen_t,
            ) != -1 as ::core::ffi::c_int
            {
                break;
            }
            log_debug(
                b"connect failed: %s\0".as_ptr() as *const ::core::ffi::c_char,
                strerror(*__errno_location()),
            );
            if *__errno_location() != ECONNREFUSED && *__errno_location() != ENOENT {
                break '_failed;
            }
            if flags & CLIENT_NOSTARTSERVER as uint64_t != 0 {
                break '_failed;
            }
            if !flags & CLIENT_STARTSERVER as uint64_t != 0 {
                break '_failed;
            }
            close(fd);
            if locked == 0 {
                xasprintf(
                    &raw mut lockfile,
                    b"%s.lock\0".as_ptr() as *const ::core::ffi::c_char,
                    path,
                );
                lockfd = client_get_lock(lockfile);
                if lockfd < 0 as ::core::ffi::c_int {
                    log_debug(
                        b"didn't get lock (%d)\0".as_ptr() as *const ::core::ffi::c_char,
                        lockfd,
                    );
                    free(lockfile as *mut ::core::ffi::c_void);
                    lockfile = ::core::ptr::null_mut::<::core::ffi::c_char>();
                    if lockfd == -2 as ::core::ffi::c_int {
                        continue;
                    }
                }
                log_debug(
                    b"got lock (%d)\0".as_ptr() as *const ::core::ffi::c_char,
                    lockfd,
                );
                locked = 1 as ::core::ffi::c_int;
            } else {
                if lockfd >= 0 as ::core::ffi::c_int
                    && unlink(path) != 0 as ::core::ffi::c_int
                    && *__errno_location() != ENOENT
                {
                    free(lockfile as *mut ::core::ffi::c_void);
                    close(lockfd);
                    return -1 as ::core::ffi::c_int;
                }
                fd = server_start(client_proc, flags, base, lockfd, lockfile);
                break;
            }
        }
        if locked != 0 && lockfd >= 0 as ::core::ffi::c_int {
            free(lockfile as *mut ::core::ffi::c_void);
            close(lockfd);
        }
        setblocking(fd, 0 as ::core::ffi::c_int);
        return fd;
    }
    if locked != 0 {
        free(lockfile as *mut ::core::ffi::c_void);
        close(lockfd);
    }
    close(fd);
    return -1 as ::core::ffi::c_int;
}
unsafe extern "C" fn client_exit_message() -> *const ::core::ffi::c_char {
    static mut msg: [::core::ffi::c_char; 256] = [0; 256];
    match client_exitreason {
        C2Rust_Unnamed_50::CLIENT_EXIT_DETACHED => {
            if !client_exitsession.is_null() {
                xsnprintf(
                    &raw mut msg as *mut ::core::ffi::c_char,
                    ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
                    b"detached (from session %s)\0".as_ptr()
                        as *const ::core::ffi::c_char,
                    client_exitsession,
                );
                return &raw mut msg as *mut ::core::ffi::c_char;
            }
            return b"detached\0".as_ptr() as *const ::core::ffi::c_char;
        }
        C2Rust_Unnamed_50::CLIENT_EXIT_DETACHED_HUP => {
            if !client_exitsession.is_null() {
                xsnprintf(
                    &raw mut msg as *mut ::core::ffi::c_char,
                    ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
                    b"detached and SIGHUP (from session %s)\0".as_ptr()
                        as *const ::core::ffi::c_char,
                    client_exitsession,
                );
                return &raw mut msg as *mut ::core::ffi::c_char;
            }
            return b"detached and SIGHUP\0".as_ptr() as *const ::core::ffi::c_char;
        }
        C2Rust_Unnamed_50::CLIENT_EXIT_LOST_TTY => {
            return b"lost tty\0".as_ptr() as *const ::core::ffi::c_char;
        }
        C2Rust_Unnamed_50::CLIENT_EXIT_TERMINATED => {
            return b"terminated\0".as_ptr() as *const ::core::ffi::c_char;
        }
        C2Rust_Unnamed_50::CLIENT_EXIT_LOST_SERVER => {
            return b"server exited unexpectedly\0".as_ptr() as *const ::core::ffi::c_char;
        }
        C2Rust_Unnamed_50::CLIENT_EXIT_EXITED => {
            return b"exited\0".as_ptr() as *const ::core::ffi::c_char;
        }
        C2Rust_Unnamed_50::CLIENT_EXIT_SERVER_EXITED => {
            return b"server exited\0".as_ptr() as *const ::core::ffi::c_char;
        }
        C2Rust_Unnamed_50::CLIENT_EXIT_MESSAGE_PROVIDED => return client_exitmessage,
        C2Rust_Unnamed_50::CLIENT_EXIT_NONE | _ => {}
    }
    return b"unknown reason\0".as_ptr() as *const ::core::ffi::c_char;
}
unsafe extern "C" fn client_exit() {
    if file_write_left(&raw mut client_files) == 0 {
        proc_exit(client_proc);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn client_main(
    mut base: *mut event_base,
    mut argc: ::core::ffi::c_int,
    mut argv: *mut *mut ::core::ffi::c_char,
    mut flags: uint64_t,
    mut feat: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut pr: *mut cmd_parse_result = ::core::ptr::null_mut::<cmd_parse_result>();
    let mut data: *mut msg_command = ::core::ptr::null_mut::<msg_command>();
    let mut fd: ::core::ffi::c_int = 0;
    let mut i: ::core::ffi::c_int = 0;
    let mut ttynam: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut termname: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut cwd: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut ppid: pid_t = 0;
    let mut msg: msgtype = msgtype(0);
    let mut tio: termios = termios {
        c_iflag: 0,
        c_oflag: 0,
        c_cflag: 0,
        c_lflag: 0,
        c_line: 0,
        c_cc: [0; 32],
        c2rust_unnamed: C2Rust_Unnamed_12 { __ispeed: 0 },
        c2rust_unnamed_0: C2Rust_Unnamed_11 { __ospeed: 0 },
    };
    let mut saved_tio: termios = termios {
        c_iflag: 0,
        c_oflag: 0,
        c_cflag: 0,
        c_lflag: 0,
        c_line: 0,
        c_cc: [0; 32],
        c2rust_unnamed: C2Rust_Unnamed_12 { __ispeed: 0 },
        c2rust_unnamed_0: C2Rust_Unnamed_11 { __ospeed: 0 },
    };
    let mut size: size_t = 0;
    let mut caps: *mut *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        *mut ::core::ffi::c_char,
    >();
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut ncaps: u_int = 0 as u_int;
    let mut values: *mut args_value = ::core::ptr::null_mut::<args_value>();
    if !shell_command.is_null() {
        msg = msgtype::MSG_SHELL;
        flags |= CLIENT_STARTSERVER as uint64_t;
    } else if argc == 0 as ::core::ffi::c_int {
        msg = msgtype::MSG_COMMAND;
        flags |= CLIENT_STARTSERVER as uint64_t;
    } else {
        msg = msgtype::MSG_COMMAND;
        values = args_from_vector(argc, argv);
        pr = cmd_parse_from_arguments(
            values,
            argc as u_int,
            ::core::ptr::null_mut::<cmd_parse_input>(),
        );
        if (*pr).status.0 == cmd_parse_status::CMD_PARSE_SUCCESS.0 {
            if cmd_list_any_have((*pr).cmdlist, CMD_STARTSERVER) != 0 {
                flags |= CLIENT_STARTSERVER as uint64_t;
            }
            cmd_list_free((*pr).cmdlist);
        } else {
            free((*pr).error as *mut ::core::ffi::c_void);
        }
        args_free_values(values, argc as u_int);
        free(values as *mut ::core::ffi::c_void);
    }
    client_proc = proc_start(b"client\0".as_ptr() as *const ::core::ffi::c_char);
    proc_set_signals(
        client_proc,
        Some(client_signal as unsafe extern "C" fn(::core::ffi::c_int) -> ()),
    );
    client_flags = (flags as ::core::ffi::c_ulonglong | CLIENT_WRITE_ACK) as uint64_t;
    log_debug(
        b"flags are %#llx\0".as_ptr() as *const ::core::ffi::c_char,
        client_flags as ::core::ffi::c_ulonglong,
    );
    fd = client_connect(base, socket_path, client_flags);
    if fd == -1 as ::core::ffi::c_int {
        if *__errno_location() == ECONNREFUSED {
            fprintf(
                stderr,
                b"no server running on %s\n\0".as_ptr() as *const ::core::ffi::c_char,
                socket_path,
            );
        } else {
            fprintf(
                stderr,
                b"error connecting to %s (%s)\n\0".as_ptr()
                    as *const ::core::ffi::c_char,
                socket_path,
                strerror(*__errno_location()),
            );
        }
        return 1 as ::core::ffi::c_int;
    }
    client_peer = proc_add_peer(
        client_proc,
        fd,
        Some(
            client_dispatch
                as unsafe extern "C" fn(*mut imsg, *mut ::core::ffi::c_void) -> (),
        ),
        NULL,
    );
    cwd = find_cwd();
    if cwd.is_null()
        && {
            cwd = find_home();
            cwd.is_null()
        }
    {
        cwd = b"/\0".as_ptr() as *const ::core::ffi::c_char;
    }
    ttynam = ttyname(STDIN_FILENO);
    if ttynam.is_null() {
        ttynam = b"\0".as_ptr() as *const ::core::ffi::c_char;
    }
    termname = getenv(b"TERM\0".as_ptr() as *const ::core::ffi::c_char);
    if termname.is_null() {
        termname = b"\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if 0 as ::core::ffi::c_int != 0 as ::core::ffi::c_int {
        fatal(b"pledge failed\0".as_ptr() as *const ::core::ffi::c_char);
    }
    if isatty(STDIN_FILENO) != 0
        && *termname as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
        && tty_term_read_list(
            termname,
            STDIN_FILENO,
            &raw mut caps,
            &raw mut ncaps,
            &raw mut cause,
        ) != 0 as ::core::ffi::c_int
    {
        fprintf(stderr, b"%s\n\0".as_ptr() as *const ::core::ffi::c_char, cause);
        free(cause as *mut ::core::ffi::c_void);
        return 1 as ::core::ffi::c_int;
    }
    if ptm_fd != -1 as ::core::ffi::c_int {
        close(ptm_fd);
    }
    options_free(global_options);
    options_free(global_s_options);
    options_free(global_w_options);
    environ_free(global_environ);
    if client_flags & CLIENT_CONTROLCONTROL as uint64_t != 0 {
        if tcgetattr(STDIN_FILENO, &raw mut saved_tio) != 0 as ::core::ffi::c_int {
            fprintf(
                stderr,
                b"tcgetattr failed: %s\n\0".as_ptr() as *const ::core::ffi::c_char,
                strerror(*__errno_location()),
            );
            return 1 as ::core::ffi::c_int;
        }
        cfmakeraw(&raw mut tio);
        tio.c_iflag = (ICRNL | IXANY) as tcflag_t;
        tio.c_oflag = (OPOST | ONLCR) as tcflag_t;
        tio.c_cflag = (CREAD | CS8 | HUPCL) as tcflag_t;
        tio.c_cc[VMIN as usize] = 1 as cc_t;
        tio.c_cc[VTIME as usize] = 0 as cc_t;
        cfsetispeed(&raw mut tio, cfgetispeed(&raw mut saved_tio as *const termios));
        cfsetospeed(&raw mut tio, cfgetospeed(&raw mut saved_tio as *const termios));
        tcsetattr(STDIN_FILENO, TCSANOW, &raw mut tio as *const termios);
    }
    client_send_identify(ttynam, termname, caps, ncaps, cwd, feat);
    tty_term_free_list(caps, ncaps);
    proc_flush_peer(client_peer);
    if msg.0 == msgtype::MSG_COMMAND.0 {
        size = 0 as size_t;
        i = 0 as ::core::ffi::c_int;
        while i < argc {
            size = size
                .wrapping_add(
                    strlen(*argv.offset(i as isize)).wrapping_add(1 as size_t),
                );
            i += 1;
        }
        if size
            > (MAX_IMSGSIZE as usize).wrapping_sub(::core::mem::size_of::<msg_command>())
        {
            fprintf(
                stderr,
                b"command too long\n\0".as_ptr() as *const ::core::ffi::c_char,
            );
            return 1 as ::core::ffi::c_int;
        }
        data = xmalloc(::core::mem::size_of::<msg_command>().wrapping_add(size))
            as *mut msg_command;
        (*data).argc = argc;
        if cmd_pack_argv(
            argc,
            argv,
            data.offset(1 as ::core::ffi::c_int as isize) as *mut ::core::ffi::c_char,
            size,
        ) != 0 as ::core::ffi::c_int
        {
            fprintf(
                stderr,
                b"command too long\n\0".as_ptr() as *const ::core::ffi::c_char,
            );
            free(data as *mut ::core::ffi::c_void);
            return 1 as ::core::ffi::c_int;
        }
        size = (size as ::core::ffi::c_ulong)
            .wrapping_add(::core::mem::size_of::<msg_command>() as ::core::ffi::c_ulong)
            as size_t;
        if proc_send(
            client_peer,
            msg,
            -1 as ::core::ffi::c_int,
            data as *const ::core::ffi::c_void,
            size,
        ) != 0 as ::core::ffi::c_int
        {
            fprintf(
                stderr,
                b"failed to send command\n\0".as_ptr() as *const ::core::ffi::c_char,
            );
            free(data as *mut ::core::ffi::c_void);
            return 1 as ::core::ffi::c_int;
        }
        free(data as *mut ::core::ffi::c_void);
    } else if msg.0 == msgtype::MSG_SHELL.0 {
        proc_send(
            client_peer,
            msg,
            -1 as ::core::ffi::c_int,
            ::core::ptr::null::<::core::ffi::c_void>(),
            0 as size_t,
        );
    }
    proc_loop(client_proc, None);
    if client_exittype.0 == msgtype::MSG_EXEC.0 {
        if client_flags & CLIENT_CONTROLCONTROL as uint64_t != 0 {
            tcsetattr(STDOUT_FILENO, TCSAFLUSH, &raw mut saved_tio as *const termios);
        }
        client_exec(client_execshell, client_execcmd);
    }
    if client_attached != 0 {
        if client_exitreason.0 != C2Rust_Unnamed_50::CLIENT_EXIT_NONE.0 {
            printf(
                b"[%s]\n\0".as_ptr() as *const ::core::ffi::c_char,
                client_exit_message(),
            );
        }
        ppid = getppid() as pid_t;
        if client_exittype.0 == msgtype::MSG_DETACHKILL.0
            && ppid > 1 as ::core::ffi::c_int
        {
            kill(ppid, SIGHUP);
        }
    } else if client_flags & CLIENT_CONTROL as uint64_t != 0 {
        if client_exitreason.0 != C2Rust_Unnamed_50::CLIENT_EXIT_NONE.0 {
            printf(
                b"%%exit %s\n\0".as_ptr() as *const ::core::ffi::c_char,
                client_exit_message(),
            );
        } else {
            printf(b"%%exit\n\0".as_ptr() as *const ::core::ffi::c_char);
        }
        fflush(stdout);
        if client_flags as ::core::ffi::c_ulonglong & CLIENT_CONTROL_WAITEXIT != 0 {
            control_wait_exit(STDIN_FILENO);
        }
        if client_flags & CLIENT_CONTROLCONTROL as uint64_t != 0 {
            printf(b"\x1B\\\0".as_ptr() as *const ::core::ffi::c_char);
            fflush(stdout);
            tcsetattr(STDOUT_FILENO, TCSAFLUSH, &raw mut saved_tio as *const termios);
        }
    } else if client_exitreason.0 != C2Rust_Unnamed_50::CLIENT_EXIT_NONE.0 {
        fprintf(
            stderr,
            b"%s\n\0".as_ptr() as *const ::core::ffi::c_char,
            client_exit_message(),
        );
    }
    setblocking(STDIN_FILENO, 1 as ::core::ffi::c_int);
    setblocking(STDOUT_FILENO, 1 as ::core::ffi::c_int);
    setblocking(STDERR_FILENO, 1 as ::core::ffi::c_int);
    return client_exitval;
}
unsafe extern "C" fn client_send_identify(
    mut ttynam: *const ::core::ffi::c_char,
    mut termname: *const ::core::ffi::c_char,
    mut caps: *mut *mut ::core::ffi::c_char,
    mut ncaps: u_int,
    mut cwd: *const ::core::ffi::c_char,
    mut feat: ::core::ffi::c_int,
) {
    let mut ss: *mut *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        *mut ::core::ffi::c_char,
    >();
    let mut sslen: size_t = 0;
    let mut fd: ::core::ffi::c_int = 0;
    let mut flags: uint64_t = client_flags;
    let mut pid: pid_t = 0;
    let mut i: u_int = 0;
    proc_send(
        client_peer,
        msgtype::MSG_IDENTIFY_LONGFLAGS,
        -1 as ::core::ffi::c_int,
        &raw mut flags as *const ::core::ffi::c_void,
        ::core::mem::size_of::<uint64_t>(),
    );
    proc_send(
        client_peer,
        msgtype::MSG_IDENTIFY_LONGFLAGS,
        -1 as ::core::ffi::c_int,
        &raw mut client_flags as *const ::core::ffi::c_void,
        ::core::mem::size_of::<uint64_t>(),
    );
    proc_send(
        client_peer,
        msgtype::MSG_IDENTIFY_TERM,
        -1 as ::core::ffi::c_int,
        termname as *const ::core::ffi::c_void,
        strlen(termname).wrapping_add(1 as size_t),
    );
    proc_send(
        client_peer,
        msgtype::MSG_IDENTIFY_FEATURES,
        -1 as ::core::ffi::c_int,
        &raw mut feat as *const ::core::ffi::c_void,
        ::core::mem::size_of::<::core::ffi::c_int>(),
    );
    proc_send(
        client_peer,
        msgtype::MSG_IDENTIFY_TTYNAME,
        -1 as ::core::ffi::c_int,
        ttynam as *const ::core::ffi::c_void,
        strlen(ttynam).wrapping_add(1 as size_t),
    );
    proc_send(
        client_peer,
        msgtype::MSG_IDENTIFY_CWD,
        -1 as ::core::ffi::c_int,
        cwd as *const ::core::ffi::c_void,
        strlen(cwd).wrapping_add(1 as size_t),
    );
    i = 0 as u_int;
    while i < ncaps {
        proc_send(
            client_peer,
            msgtype::MSG_IDENTIFY_TERMINFO,
            -1 as ::core::ffi::c_int,
            *caps.offset(i as isize) as *const ::core::ffi::c_void,
            strlen(*caps.offset(i as isize)).wrapping_add(1 as size_t),
        );
        i = i.wrapping_add(1);
    }
    fd = dup(STDIN_FILENO);
    if fd == -1 as ::core::ffi::c_int {
        fatal(b"dup failed\0".as_ptr() as *const ::core::ffi::c_char);
    }
    proc_send(
        client_peer,
        msgtype::MSG_IDENTIFY_STDIN,
        fd,
        ::core::ptr::null::<::core::ffi::c_void>(),
        0 as size_t,
    );
    fd = dup(STDOUT_FILENO);
    if fd == -1 as ::core::ffi::c_int {
        fatal(b"dup failed\0".as_ptr() as *const ::core::ffi::c_char);
    }
    proc_send(
        client_peer,
        msgtype::MSG_IDENTIFY_STDOUT,
        fd,
        ::core::ptr::null::<::core::ffi::c_void>(),
        0 as size_t,
    );
    pid = getpid() as pid_t;
    proc_send(
        client_peer,
        msgtype::MSG_IDENTIFY_CLIENTPID,
        -1 as ::core::ffi::c_int,
        &raw mut pid as *const ::core::ffi::c_void,
        ::core::mem::size_of::<pid_t>(),
    );
    ss = environ;
    while !(*ss).is_null() {
        sslen = strlen(*ss).wrapping_add(1 as size_t);
        if sslen <= (MAX_IMSGSIZE as usize).wrapping_sub(IMSG_HEADER_SIZE) {
            proc_send(
                client_peer,
                msgtype::MSG_IDENTIFY_ENVIRON,
                -1 as ::core::ffi::c_int,
                *ss as *const ::core::ffi::c_void,
                sslen,
            );
        }
        ss = ss.offset(1);
    }
    proc_send(
        client_peer,
        msgtype::MSG_IDENTIFY_DONE,
        -1 as ::core::ffi::c_int,
        ::core::ptr::null::<::core::ffi::c_void>(),
        0 as size_t,
    );
}
unsafe extern "C" fn client_exec(
    mut shell: *const ::core::ffi::c_char,
    mut shellcmd: *const ::core::ffi::c_char,
) -> ! {
    let mut argv0: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    log_debug(
        b"shell %s, command %s\0".as_ptr() as *const ::core::ffi::c_char,
        shell,
        shellcmd,
    );
    argv0 = shell_argv0(
        shell,
        (client_flags & CLIENT_LOGIN as uint64_t != 0) as ::core::ffi::c_int,
    );
    setenv(
        b"SHELL\0".as_ptr() as *const ::core::ffi::c_char,
        shell,
        1 as ::core::ffi::c_int,
    );
    proc_clear_signals(client_proc, 1 as ::core::ffi::c_int);
    setblocking(STDIN_FILENO, 1 as ::core::ffi::c_int);
    setblocking(STDOUT_FILENO, 1 as ::core::ffi::c_int);
    setblocking(STDERR_FILENO, 1 as ::core::ffi::c_int);
    closefrom(STDERR_FILENO + 1 as ::core::ffi::c_int);
    execl(
        shell,
        argv0,
        b"-c\0".as_ptr() as *const ::core::ffi::c_char,
        shellcmd,
        NULL as *mut ::core::ffi::c_char,
    );
    fatal(b"execl failed\0".as_ptr() as *const ::core::ffi::c_char);
}
unsafe extern "C" fn client_signal(mut sig: ::core::ffi::c_int) {
    let mut sigact: sigaction = sigaction {
        __sigaction_handler: C2Rust_Unnamed_10 {
            sa_handler: None,
        },
        sa_mask: __sigset_t { __val: [0; 16] },
        sa_flags: 0,
        sa_restorer: None,
    };
    let mut status: ::core::ffi::c_int = 0;
    let mut pid: pid_t = 0;
    log_debug(
        b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"client_signal\0".as_ptr() as *const ::core::ffi::c_char,
        strsignal(sig),
    );
    if sig == SIGCHLD {
        loop {
            pid = waitpid(WAIT_ANY, &raw mut status, WNOHANG) as pid_t;
            if pid == 0 as ::core::ffi::c_int {
                break;
            }
            if pid != -1 as ::core::ffi::c_int {
                continue;
            }
            if *__errno_location() == ECHILD {
                break;
            }
            log_debug(
                b"waitpid failed: %s\0".as_ptr() as *const ::core::ffi::c_char,
                strerror(*__errno_location()),
            );
        }
    } else if client_attached == 0 {
        if sig == SIGTERM || sig == SIGHUP {
            proc_exit(client_proc);
        }
    } else {
        match sig {
            SIGHUP => {
                client_exitreason = C2Rust_Unnamed_50::CLIENT_EXIT_LOST_TTY;
                client_exitval = 1 as ::core::ffi::c_int;
                proc_send(
                    client_peer,
                    msgtype::MSG_EXITING,
                    -1 as ::core::ffi::c_int,
                    ::core::ptr::null::<::core::ffi::c_void>(),
                    0 as size_t,
                );
            }
            SIGTERM => {
                if client_suspended == 0 {
                    client_exitreason = C2Rust_Unnamed_50::CLIENT_EXIT_TERMINATED;
                }
                client_exitval = 1 as ::core::ffi::c_int;
                proc_send(
                    client_peer,
                    msgtype::MSG_EXITING,
                    -1 as ::core::ffi::c_int,
                    ::core::ptr::null::<::core::ffi::c_void>(),
                    0 as size_t,
                );
            }
            SIGWINCH => {
                proc_send(
                    client_peer,
                    msgtype::MSG_RESIZE,
                    -1 as ::core::ffi::c_int,
                    ::core::ptr::null::<::core::ffi::c_void>(),
                    0 as size_t,
                );
            }
            SIGCONT => {
                memset(
                    &raw mut sigact as *mut ::core::ffi::c_void,
                    0 as ::core::ffi::c_int,
                    ::core::mem::size_of::<sigaction>(),
                );
                sigemptyset(&raw mut sigact.sa_mask);
                sigact.sa_flags = SA_RESTART;
                sigact.__sigaction_handler.sa_handler = ::core::mem::transmute::<
                    ::libc::intptr_t,
                    __sighandler_t,
                >(1 as ::core::ffi::c_int as ::libc::intptr_t);
                if sigaction(
                    SIGTSTP,
                    &raw mut sigact,
                    ::core::ptr::null_mut::<sigaction>(),
                ) != 0 as ::core::ffi::c_int
                {
                    fatal(b"sigaction failed\0".as_ptr() as *const ::core::ffi::c_char);
                }
                proc_send(
                    client_peer,
                    msgtype::MSG_WAKEUP,
                    -1 as ::core::ffi::c_int,
                    ::core::ptr::null::<::core::ffi::c_void>(),
                    0 as size_t,
                );
                client_suspended = 0 as ::core::ffi::c_int;
            }
            _ => {}
        }
    };
}
unsafe extern "C" fn client_file_check_cb(
    mut c: *mut client,
    mut path: *const ::core::ffi::c_char,
    mut error: ::core::ffi::c_int,
    mut closed: ::core::ffi::c_int,
    mut buffer: *mut evbuffer,
    mut data: *mut ::core::ffi::c_void,
) {
    if client_exitflag != 0 {
        client_exit();
    }
}
unsafe extern "C" fn client_dispatch(
    mut imsg: *mut imsg,
    mut arg: *mut ::core::ffi::c_void,
) {
    if imsg.is_null() {
        if client_exitflag == 0 {
            client_exitreason = C2Rust_Unnamed_50::CLIENT_EXIT_LOST_SERVER;
            client_exitval = 1 as ::core::ffi::c_int;
        }
        proc_exit(client_proc);
        return;
    }
    if client_attached != 0 {
        client_dispatch_attached(imsg);
    } else {
        client_dispatch_wait(imsg);
    };
}
unsafe extern "C" fn client_dispatch_exit_message(
    mut data: *mut ::core::ffi::c_char,
    mut datalen: size_t,
) {
    let mut retval: ::core::ffi::c_int = 0;
    if datalen < ::core::mem::size_of::<::core::ffi::c_int>() && datalen != 0 as size_t {
        fatalx(b"bad MSG_EXIT size\0".as_ptr() as *const ::core::ffi::c_char);
    }
    if datalen >= ::core::mem::size_of::<::core::ffi::c_int>() {
        memcpy(
            &raw mut retval as *mut ::core::ffi::c_void,
            data as *const ::core::ffi::c_void,
            ::core::mem::size_of::<::core::ffi::c_int>(),
        );
        client_exitval = retval;
    }
    if datalen > ::core::mem::size_of::<::core::ffi::c_int>() {
        datalen = (datalen as ::core::ffi::c_ulong)
            .wrapping_sub(
                ::core::mem::size_of::<::core::ffi::c_int>() as ::core::ffi::c_ulong,
            ) as size_t;
        data = data.offset(::core::mem::size_of::<::core::ffi::c_int>() as isize);
        client_exitmessage = xmalloc(datalen) as *mut ::core::ffi::c_char;
        memcpy(
            client_exitmessage as *mut ::core::ffi::c_void,
            data as *const ::core::ffi::c_void,
            datalen,
        );
        *client_exitmessage.offset(datalen.wrapping_sub(1 as size_t) as isize) = '\0'
            as ::core::ffi::c_char;
        client_exitreason = C2Rust_Unnamed_50::CLIENT_EXIT_MESSAGE_PROVIDED;
    }
}
unsafe extern "C" fn client_dispatch_wait(mut imsg: *mut imsg) {
    let mut data: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut datalen: ssize_t = 0;
    static mut pledge_applied: ::core::ffi::c_int = 0;
    if pledge_applied == 0 {
        if 0 as ::core::ffi::c_int != 0 as ::core::ffi::c_int {
            fatal(b"pledge failed\0".as_ptr() as *const ::core::ffi::c_char);
        }
        pledge_applied = 1 as ::core::ffi::c_int;
    }
    data = (*imsg).data as *mut ::core::ffi::c_char;
    datalen = ((*imsg).hdr.len as usize).wrapping_sub(IMSG_HEADER_SIZE) as ssize_t;
    match (*imsg).hdr.r#type {
        203 | 210 => {
            client_dispatch_exit_message(data, datalen as size_t);
            client_exitflag = 1 as ::core::ffi::c_int;
            client_exit();
        }
        207 => {
            if datalen != 0 as ssize_t {
                fatalx(b"bad MSG_READY size\0".as_ptr() as *const ::core::ffi::c_char);
            }
            client_attached = 1 as ::core::ffi::c_int;
            proc_send(
                client_peer,
                msgtype::MSG_RESIZE,
                -1 as ::core::ffi::c_int,
                ::core::ptr::null::<::core::ffi::c_void>(),
                0 as size_t,
            );
        }
        12 => {
            if datalen != 0 as ssize_t {
                fatalx(b"bad MSG_VERSION size\0".as_ptr() as *const ::core::ffi::c_char);
            }
            fprintf(
                stderr,
                b"protocol version mismatch (client %d, server %u)\n\0".as_ptr()
                    as *const ::core::ffi::c_char,
                PROTOCOL_VERSION,
                (*imsg).hdr.peerid & 0xff as uint32_t,
            );
            client_exitval = 1 as ::core::ffi::c_int;
            proc_exit(client_proc);
        }
        218 => {
            if datalen as usize != ::core::mem::size_of::<uint64_t>() {
                fatalx(b"bad MSG_FLAGS string\0".as_ptr() as *const ::core::ffi::c_char);
            }
            memcpy(
                &raw mut client_flags as *mut ::core::ffi::c_void,
                data as *const ::core::ffi::c_void,
                ::core::mem::size_of::<uint64_t>(),
            );
            log_debug(
                b"new flags are %#llx\0".as_ptr() as *const ::core::ffi::c_char,
                client_flags as ::core::ffi::c_ulonglong,
            );
        }
        209 => {
            if datalen == 0 as ssize_t
                || *data.offset(datalen - 1 as ssize_t) as ::core::ffi::c_int
                    != '\0' as ::core::ffi::c_int
            {
                fatalx(b"bad MSG_SHELL string\0".as_ptr() as *const ::core::ffi::c_char);
            }
            client_exec(data, shell_command);
        }
        201 | 202 => {
            proc_send(
                client_peer,
                msgtype::MSG_EXITING,
                -1 as ::core::ffi::c_int,
                ::core::ptr::null::<::core::ffi::c_void>(),
                0 as size_t,
            );
        }
        204 => {
            proc_exit(client_proc);
        }
        300 => {
            file_read_open(
                &raw mut client_files,
                client_peer,
                imsg,
                1 as ::core::ffi::c_int,
                (client_flags & CLIENT_CONTROL as uint64_t == 0) as ::core::ffi::c_int,
                Some(
                    client_file_check_cb
                        as unsafe extern "C" fn(
                            *mut client,
                            *const ::core::ffi::c_char,
                            ::core::ffi::c_int,
                            ::core::ffi::c_int,
                            *mut evbuffer,
                            *mut ::core::ffi::c_void,
                        ) -> (),
                ),
                NULL,
            );
        }
        307 => {
            file_read_cancel(&raw mut client_files, imsg);
        }
        303 => {
            file_write_open(
                &raw mut client_files,
                client_peer,
                imsg,
                1 as ::core::ffi::c_int,
                (client_flags & CLIENT_CONTROL as uint64_t == 0) as ::core::ffi::c_int,
                Some(
                    client_file_check_cb
                        as unsafe extern "C" fn(
                            *mut client,
                            *const ::core::ffi::c_char,
                            ::core::ffi::c_int,
                            ::core::ffi::c_int,
                            *mut evbuffer,
                            *mut ::core::ffi::c_void,
                        ) -> (),
                ),
                NULL,
            );
        }
        304 => {
            file_write_data(&raw mut client_files, imsg);
        }
        306 => {
            file_write_close(&raw mut client_files, imsg);
        }
        211 | 212 | 213 => {
            fprintf(
                stderr,
                b"server version is too old for client\n\0".as_ptr()
                    as *const ::core::ffi::c_char,
            );
            proc_exit(client_proc);
        }
        _ => {
            log_debug(
                b"unknown message type %u\0".as_ptr() as *const ::core::ffi::c_char,
                (*imsg).hdr.r#type,
            );
        }
    };
}
unsafe extern "C" fn client_dispatch_attached(mut imsg: *mut imsg) {
    let mut sigact: sigaction = sigaction {
        __sigaction_handler: C2Rust_Unnamed_10 {
            sa_handler: None,
        },
        sa_mask: __sigset_t { __val: [0; 16] },
        sa_flags: 0,
        sa_restorer: None,
    };
    let mut data: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut datalen: ssize_t = 0;
    data = (*imsg).data as *mut ::core::ffi::c_char;
    datalen = ((*imsg).hdr.len as usize).wrapping_sub(IMSG_HEADER_SIZE) as ssize_t;
    match (*imsg).hdr.r#type {
        218 => {
            if datalen as usize != ::core::mem::size_of::<uint64_t>() {
                fatalx(b"bad MSG_FLAGS string\0".as_ptr() as *const ::core::ffi::c_char);
            }
            memcpy(
                &raw mut client_flags as *mut ::core::ffi::c_void,
                data as *const ::core::ffi::c_void,
                ::core::mem::size_of::<uint64_t>(),
            );
            log_debug(
                b"new flags are %#llx\0".as_ptr() as *const ::core::ffi::c_char,
                client_flags as ::core::ffi::c_ulonglong,
            );
        }
        201 | 202 => {
            if datalen == 0 as ssize_t
                || *data.offset(datalen - 1 as ssize_t) as ::core::ffi::c_int
                    != '\0' as ::core::ffi::c_int
            {
                fatalx(
                    b"bad MSG_DETACH string\0".as_ptr() as *const ::core::ffi::c_char,
                );
            }
            client_exitsession = xstrdup(data);
            client_exittype = msgtype((*imsg).hdr.r#type as ::core::ffi::c_uint);
            if (*imsg).hdr.r#type
                == msgtype::MSG_DETACHKILL.0 as ::core::ffi::c_int as uint32_t
            {
                client_exitreason = C2Rust_Unnamed_50::CLIENT_EXIT_DETACHED_HUP;
            } else {
                client_exitreason = C2Rust_Unnamed_50::CLIENT_EXIT_DETACHED;
            }
            proc_send(
                client_peer,
                msgtype::MSG_EXITING,
                -1 as ::core::ffi::c_int,
                ::core::ptr::null::<::core::ffi::c_void>(),
                0 as size_t,
            );
        }
        217 => {
            if datalen == 0 as ssize_t
                || *data.offset(datalen - 1 as ssize_t) as ::core::ffi::c_int
                    != '\0' as ::core::ffi::c_int
                || strlen(data).wrapping_add(1 as size_t) == datalen as size_t
            {
                fatalx(b"bad MSG_EXEC string\0".as_ptr() as *const ::core::ffi::c_char);
            }
            client_execcmd = xstrdup(data);
            client_execshell = xstrdup(
                data
                    .offset(strlen(data) as isize)
                    .offset(1 as ::core::ffi::c_int as isize),
            );
            client_exittype = msgtype((*imsg).hdr.r#type as ::core::ffi::c_uint);
            proc_send(
                client_peer,
                msgtype::MSG_EXITING,
                -1 as ::core::ffi::c_int,
                ::core::ptr::null::<::core::ffi::c_void>(),
                0 as size_t,
            );
        }
        203 => {
            client_dispatch_exit_message(data, datalen as size_t);
            if client_exitreason.0 == C2Rust_Unnamed_50::CLIENT_EXIT_NONE.0 {
                client_exitreason = C2Rust_Unnamed_50::CLIENT_EXIT_EXITED;
            }
            proc_send(
                client_peer,
                msgtype::MSG_EXITING,
                -1 as ::core::ffi::c_int,
                ::core::ptr::null::<::core::ffi::c_void>(),
                0 as size_t,
            );
        }
        204 => {
            if datalen != 0 as ssize_t {
                fatalx(b"bad MSG_EXITED size\0".as_ptr() as *const ::core::ffi::c_char);
            }
            proc_exit(client_proc);
        }
        210 => {
            if datalen != 0 as ssize_t {
                fatalx(
                    b"bad MSG_SHUTDOWN size\0".as_ptr() as *const ::core::ffi::c_char,
                );
            }
            proc_send(
                client_peer,
                msgtype::MSG_EXITING,
                -1 as ::core::ffi::c_int,
                ::core::ptr::null::<::core::ffi::c_void>(),
                0 as size_t,
            );
            client_exitreason = C2Rust_Unnamed_50::CLIENT_EXIT_SERVER_EXITED;
            client_exitval = 1 as ::core::ffi::c_int;
        }
        214 => {
            if datalen != 0 as ssize_t {
                fatalx(b"bad MSG_SUSPEND size\0".as_ptr() as *const ::core::ffi::c_char);
            }
            memset(
                &raw mut sigact as *mut ::core::ffi::c_void,
                0 as ::core::ffi::c_int,
                ::core::mem::size_of::<sigaction>(),
            );
            sigemptyset(&raw mut sigact.sa_mask);
            sigact.sa_flags = SA_RESTART;
            sigact.__sigaction_handler.sa_handler = SIG_DFL;
            if sigaction(SIGTSTP, &raw mut sigact, ::core::ptr::null_mut::<sigaction>())
                != 0 as ::core::ffi::c_int
            {
                fatal(b"sigaction failed\0".as_ptr() as *const ::core::ffi::c_char);
            }
            client_suspended = 1 as ::core::ffi::c_int;
            kill(getpid(), SIGTSTP);
        }
        206 => {
            if datalen == 0 as ssize_t
                || *data.offset(datalen - 1 as ssize_t) as ::core::ffi::c_int
                    != '\0' as ::core::ffi::c_int
            {
                fatalx(b"bad MSG_LOCK string\0".as_ptr() as *const ::core::ffi::c_char);
            }
            system(data);
            proc_send(
                client_peer,
                msgtype::MSG_UNLOCK,
                -1 as ::core::ffi::c_int,
                ::core::ptr::null::<::core::ffi::c_void>(),
                0 as size_t,
            );
        }
        _ => {
            log_debug(
                b"unknown message type %u\0".as_ptr() as *const ::core::ffi::c_char,
                (*imsg).hdr.r#type,
            );
        }
    };
}
