//! Existing C2Rust C-runtime-family declarations, shared for the fixed Linux
//! x86_64 baseline. Layouts and signatures are retained from the generated
//! modules. Functions are provided by the system libc or the translated
//! compatibility modules as identified below.
#![allow(unsafe_code)]
#![allow(non_camel_case_types)]

use std::ptr;

unsafe extern "C" {
    pub type _IO_wide_data;
    pub type _IO_codecvt;
    pub type _IO_marker;
    pub type dirent;
    pub type re_dfa_t;
}

pub type __u_int = ::core::ffi::c_uint;
pub type __uint32_t = u32;
pub type __uint64_t = u64;
pub type __dev_t = ::core::ffi::c_ulong;
pub type __uid_t = ::core::ffi::c_uint;
pub type __gid_t = ::core::ffi::c_uint;
pub type __ino_t = ::core::ffi::c_ulong;
pub type __mode_t = ::core::ffi::c_uint;
pub type __nlink_t = ::core::ffi::c_ulong;
pub type __off_t = ::core::ffi::c_long;
pub type __off64_t = ::core::ffi::c_long;
pub type __pid_t = ::core::ffi::c_int;
pub type __clock_t = ::core::ffi::c_long;
pub type __time_t = ::core::ffi::c_long;
pub type __suseconds_t = ::core::ffi::c_long;
pub type __clockid_t = ::core::ffi::c_int;
pub type __blksize_t = ::core::ffi::c_long;
pub type __blkcnt_t = ::core::ffi::c_long;
pub type __syscall_slong_t = ::core::ffi::c_long;
pub type __size_t = usize;
pub type u_int = __u_int;
pub type pid_t = __pid_t;
pub type time_t = __time_t;
pub type clockid_t = __clockid_t;
pub type size_t = usize;
pub type intptr_t = ::core::ffi::c_long;
pub type wchar_t = ::core::ffi::c_int;
pub type nfds_t = ::core::ffi::c_ulong;
pub type nl_item = ::core::ffi::c_int;
pub type cc_t = ::core::ffi::c_uchar;
pub type speed_t = ::core::ffi::c_uint;
pub type tcflag_t = ::core::ffi::c_uint;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct __socket_type(pub ::core::ffi::c_uint);

impl __socket_type {
    pub const SOCK_STREAM: Self = Self(1);
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct LanginfoItem(pub ::core::ffi::c_uint);

impl LanginfoItem {
    pub const CODESET: Self = Self(14);
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct timeval {
    pub tv_sec: __time_t,
    pub tv_usec: __suseconds_t,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct timespec {
    pub tv_sec: __time_t,
    pub tv_nsec: __syscall_slong_t,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct winsize {
    pub ws_row: ::core::ffi::c_ushort,
    pub ws_col: ::core::ffi::c_ushort,
    pub ws_xpixel: ::core::ffi::c_ushort,
    pub ws_ypixel: ::core::ffi::c_ushort,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub union termios_output_speed {
    pub __ospeed: speed_t,
    pub c_ospeed: speed_t,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub union termios_input_speed {
    pub __ispeed: speed_t,
    pub c_ispeed: speed_t,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct termios {
    pub c_iflag: tcflag_t,
    pub c_oflag: tcflag_t,
    pub c_cflag: tcflag_t,
    pub c_lflag: tcflag_t,
    pub c_line: cc_t,
    pub c_cc: [cc_t; 32],
    pub c2rust_unnamed: termios_input_speed,
    pub c2rust_unnamed_0: termios_output_speed,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct stat {
    pub st_dev: __dev_t,
    pub st_ino: __ino_t,
    pub st_nlink: __nlink_t,
    pub st_mode: __mode_t,
    pub st_uid: __uid_t,
    pub st_gid: __gid_t,
    pub __pad0: ::core::ffi::c_int,
    pub st_rdev: __dev_t,
    pub st_size: __off_t,
    pub st_blksize: __blksize_t,
    pub st_blocks: __blkcnt_t,
    pub st_atim: timespec,
    pub st_mtim: timespec,
    pub st_ctim: timespec,
    pub __glibc_reserved: [__syscall_slong_t; 3],
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct passwd {
    pub pw_name: *mut ::core::ffi::c_char,
    pub pw_passwd: *mut ::core::ffi::c_char,
    pub pw_uid: __uid_t,
    pub pw_gid: __gid_t,
    pub pw_gecos: *mut ::core::ffi::c_char,
    pub pw_dir: *mut ::core::ffi::c_char,
    pub pw_shell: *mut ::core::ffi::c_char,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct group {
    pub gr_name: *mut ::core::ffi::c_char,
    pub gr_passwd: *mut ::core::ffi::c_char,
    pub gr_gid: __gid_t,
    pub gr_mem: *mut *mut ::core::ffi::c_char,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct pollfd {
    pub fd: ::core::ffi::c_int,
    pub events: ::core::ffi::c_short,
    pub revents: ::core::ffi::c_short,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct tm {
    pub tm_sec: ::core::ffi::c_int,
    pub tm_min: ::core::ffi::c_int,
    pub tm_hour: ::core::ffi::c_int,
    pub tm_mday: ::core::ffi::c_int,
    pub tm_mon: ::core::ffi::c_int,
    pub tm_year: ::core::ffi::c_int,
    pub tm_wday: ::core::ffi::c_int,
    pub tm_yday: ::core::ffi::c_int,
    pub tm_isdst: ::core::ffi::c_int,
    pub tm_gmtoff: ::core::ffi::c_long,
    pub tm_zone: *const ::core::ffi::c_char,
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
pub struct siginfo_kill_fields {
    pub si_pid: __pid_t,
    pub si_uid: __uid_t,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct siginfo_timer_fields {
    pub si_tid: ::core::ffi::c_int,
    pub si_overrun: ::core::ffi::c_int,
    pub si_sigval: __sigval_t,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct siginfo_rt_fields {
    pub si_pid: __pid_t,
    pub si_uid: __uid_t,
    pub si_sigval: __sigval_t,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct siginfo_sigchld_fields {
    pub si_pid: __pid_t,
    pub si_uid: __uid_t,
    pub si_status: ::core::ffi::c_int,
    pub si_utime: __clock_t,
    pub si_stime: __clock_t,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct siginfo_addr_bounds {
    pub _lower: *mut ::core::ffi::c_void,
    pub _upper: *mut ::core::ffi::c_void,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub union siginfo_fault_bounds {
    pub _addr_bnd: siginfo_addr_bounds,
    pub _pkey: __uint32_t,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct siginfo_sigfault_fields {
    pub si_addr: *mut ::core::ffi::c_void,
    pub si_addr_lsb: ::core::ffi::c_short,
    pub _bounds: siginfo_fault_bounds,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct siginfo_sigpoll_fields {
    pub si_band: ::core::ffi::c_long,
    pub si_fd: ::core::ffi::c_int,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct siginfo_sigsys_fields {
    pub _call_addr: *mut ::core::ffi::c_void,
    pub _syscall: ::core::ffi::c_int,
    pub _arch: ::core::ffi::c_uint,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub union siginfo_fields {
    pub _pad: [::core::ffi::c_int; 28],
    pub _kill: siginfo_kill_fields,
    pub _timer: siginfo_timer_fields,
    pub _rt: siginfo_rt_fields,
    pub _sigchld: siginfo_sigchld_fields,
    pub _sigfault: siginfo_sigfault_fields,
    pub _sigpoll: siginfo_sigpoll_fields,
    pub _sigsys: siginfo_sigsys_fields,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct siginfo_t {
    pub si_signo: ::core::ffi::c_int,
    pub si_errno: ::core::ffi::c_int,
    pub si_code: ::core::ffi::c_int,
    pub __pad0: ::core::ffi::c_int,
    pub _sifields: siginfo_fields,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct __sigset_t {
    pub __val: [::core::ffi::c_ulong; 16],
}
pub type sigset_t = __sigset_t;
pub type __sighandler_t = Option<unsafe extern "C" fn(::core::ffi::c_int) -> ()>;

#[derive(Copy, Clone)]
#[repr(C)]
pub union sigaction_handler {
    pub sa_handler: __sighandler_t,
    pub sa_sigaction:
        Option<unsafe extern "C" fn(::core::ffi::c_int, *mut siginfo_t, *mut ::core::ffi::c_void) -> ()>,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct sigaction {
    pub __sigaction_handler: sigaction_handler,
    pub sa_mask: __sigset_t,
    pub sa_flags: ::core::ffi::c_int,
    pub sa_restorer: Option<unsafe extern "C" fn() -> ()>,
}

#[derive(Copy, Clone)]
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
    // Packs the C _flags2 bitfield (24 bits).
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
pub type FILE = _IO_FILE;

pub type __re_long_size_t = ::core::ffi::c_ulong;
pub type reg_syntax_t = ::core::ffi::c_ulong;
pub type regoff_t = ::core::ffi::c_int;

#[derive(Copy, Clone)]
#[repr(C)]
pub struct re_pattern_buffer {
    pub buffer: *mut re_dfa_t,
    pub allocated: __re_long_size_t,
    pub used: __re_long_size_t,
    pub syntax: reg_syntax_t,
    pub fastmap: *mut ::core::ffi::c_char,
    pub translate: *mut ::core::ffi::c_uchar,
    pub re_nsub: size_t,
    // Packs can_be_null, regs_allocated, fastmap_accurate, no_sub, not_bol, not_eol, and newline_anchor.
    pub can_be_null_regs_allocated_fastmap_accurate_no_sub_not_bol_not_eol_newline_anchor: [u8; 1],
    // Preserves the trailing C padding after the packed regex bitfields.
    pub c2rust_padding: [u8; 7],
}
pub type regex_t = re_pattern_buffer;

#[derive(Copy, Clone)]
#[repr(C)]
pub struct regmatch_t {
    pub rm_so: regoff_t,
    pub rm_eo: regoff_t,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct glob_t {
    pub gl_pathc: __size_t,
    pub gl_pathv: *mut *mut ::core::ffi::c_char,
    pub gl_offs: __size_t,
    pub gl_flags: ::core::ffi::c_int,
    pub gl_closedir: Option<unsafe extern "C" fn(*mut ::core::ffi::c_void) -> ()>,
    pub gl_readdir: Option<unsafe extern "C" fn(*mut ::core::ffi::c_void) -> *mut dirent>,
    pub gl_opendir: Option<unsafe extern "C" fn(*const ::core::ffi::c_char) -> *mut ::core::ffi::c_void>,
    pub gl_lstat: Option<unsafe extern "C" fn(*const ::core::ffi::c_char, *mut stat) -> ::core::ffi::c_int>,
    pub gl_stat: Option<unsafe extern "C" fn(*const ::core::ffi::c_char, *mut stat) -> ::core::ffi::c_int>,
}

pub const NULL: *mut ::core::ffi::c_void = ptr::null_mut();

pub const SIG_DFL: __sighandler_t = None;
pub const SIGHUP: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const SIGINT: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const SIGTERM: ::core::ffi::c_int = 15 as ::core::ffi::c_int;
pub const SIGCHLD: ::core::ffi::c_int = 17 as ::core::ffi::c_int;
pub const SIGCONT: ::core::ffi::c_int = 18 as ::core::ffi::c_int;
pub const SIGTSTP: ::core::ffi::c_int = 20 as ::core::ffi::c_int;
pub const SIGTTIN: ::core::ffi::c_int = 21 as ::core::ffi::c_int;
pub const SIGTTOU: ::core::ffi::c_int = 22 as ::core::ffi::c_int;
pub const SIGWINCH: ::core::ffi::c_int = 28 as ::core::ffi::c_int;
pub const SIGUSR1: ::core::ffi::c_int = 10 as ::core::ffi::c_int;
pub const SIGUSR2: ::core::ffi::c_int = 12 as ::core::ffi::c_int;
pub const SIG_BLOCK: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const SIG_SETMASK: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const SA_RESTART: ::core::ffi::c_int = 0x10000000 as ::core::ffi::c_int;

pub const PF_UNSPEC: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const PF_LOCAL: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const PF_UNIX: ::core::ffi::c_int = PF_LOCAL;
pub const AF_UNIX: ::core::ffi::c_int = PF_UNIX;

pub const WNOHANG: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const WUNTRACED: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const WAIT_ANY: ::core::ffi::c_int = -1 as ::core::ffi::c_int;

pub const STDIN_FILENO: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const STDOUT_FILENO: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const STDERR_FILENO: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const O_WRONLY: ::core::ffi::c_int = 0o1 as ::core::ffi::c_int;
pub const O_RDWR: ::core::ffi::c_int = 0o2 as ::core::ffi::c_int;
pub const O_NONBLOCK: ::core::ffi::c_int = 0o4000 as ::core::ffi::c_int;
pub const X_OK: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const F_GETFL: ::core::ffi::c_int = 3 as ::core::ffi::c_int;
pub const F_SETFL: ::core::ffi::c_int = 4 as ::core::ffi::c_int;
pub const EOF: ::core::ffi::c_int = -1 as ::core::ffi::c_int;

pub const TIOCGWINSZ: ::core::ffi::c_int = 0x5413 as ::core::ffi::c_int;
pub const TIOCSWINSZ: ::core::ffi::c_int = 0x5414 as ::core::ffi::c_int;
pub const FIONREAD: ::core::ffi::c_int = 0x541b as ::core::ffi::c_int;
pub const TIOCGSID: ::core::ffi::c_int = 0x5429 as ::core::ffi::c_int;
pub const POLLIN: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const INFTIM: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
pub const PR_SET_NAME: ::core::ffi::c_int = 15 as ::core::ffi::c_int;

pub const GLOB_NOSPACE: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const GLOB_NOMATCH: ::core::ffi::c_int = 3 as ::core::ffi::c_int;
pub const REG_EXTENDED: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const REG_ICASE: ::core::ffi::c_int = (1 as ::core::ffi::c_int) << 1 as ::core::ffi::c_int;
pub const REG_NOSUB: ::core::ffi::c_int = (1 as ::core::ffi::c_int) << 3 as ::core::ffi::c_int;
pub const REG_NOTBOL: ::core::ffi::c_int = 1 as ::core::ffi::c_int;

pub const CLOCK_REALTIME: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const __LC_CTYPE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const __LC_TIME: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const LC_CTYPE: ::core::ffi::c_int = __LC_CTYPE;
pub const LC_TIME: ::core::ffi::c_int = __LC_TIME;

pub const PATH_MAX: ::core::ffi::c_int = 4096 as ::core::ffi::c_int;
pub const MAXPATHLEN: ::core::ffi::c_int = PATH_MAX;
const fn c_chars<const N: usize>(bytes: [u8; N]) -> [::core::ffi::c_char; N] {
    let (mut chars, mut index) = ([0; N], 0);
    while index < N {
        chars[index] = bytes[index] as ::core::ffi::c_char;
        index += 1;
    }
    chars
}
pub const _PATH_BSHELL: [::core::ffi::c_char; 8] = c_chars(*b"/bin/sh\0");
pub const _PATH_DEFPATH: [::core::ffi::c_char; 14] = c_chars(*b"/usr/bin:/bin\0");
pub const _PATH_DEV: [::core::ffi::c_char; 6] = c_chars(*b"/dev/\0");
pub const _PATH_DEVNULL: [::core::ffi::c_char; 10] = c_chars(*b"/dev/null\0");
pub const _PATH_TMP: [::core::ffi::c_char; 6] = c_chars(*b"/tmp/\0");
pub const _PATH_TTY: [::core::ffi::c_char; 9] = c_chars(*b"/dev/tty\0");
pub const _PATH_VI: [::core::ffi::c_char; 12] = c_chars(*b"/usr/bin/vi\0");

pub const ENOENT: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const EINTR: ::core::ffi::c_int = 4 as ::core::ffi::c_int;
pub const EAGAIN: ::core::ffi::c_int = 11 as ::core::ffi::c_int;
pub const ENOMEM: ::core::ffi::c_int = 12 as ::core::ffi::c_int;
pub const EINVAL: ::core::ffi::c_int = 22 as ::core::ffi::c_int;
pub const EOVERFLOW: ::core::ffi::c_int = 75 as ::core::ffi::c_int;

pub const __SCHAR_MAX__: ::core::ffi::c_int = 127 as ::core::ffi::c_int;
pub const UCHAR_MAX: ::core::ffi::c_int = __SCHAR_MAX__ * 2 as ::core::ffi::c_int + 1 as ::core::ffi::c_int;
pub const __SHRT_MAX__: ::core::ffi::c_int = 32767 as ::core::ffi::c_int;
pub const SHRT_MAX: ::core::ffi::c_int = __SHRT_MAX__;
pub const USHRT_MAX: ::core::ffi::c_int = __SHRT_MAX__ * 2 as ::core::ffi::c_int + 1 as ::core::ffi::c_int;
pub const __INT_MAX__: ::core::ffi::c_int = 2147483647 as ::core::ffi::c_int;
pub const INT_MAX: ::core::ffi::c_int = __INT_MAX__;
pub const INT_MIN: ::core::ffi::c_int = -__INT_MAX__ - 1 as ::core::ffi::c_int;
pub const UINT_MAX: ::core::ffi::c_uint = (__INT_MAX__ as ::core::ffi::c_uint) * 2 + 1;
pub const __WCHAR_MAX__: ::core::ffi::c_int = 2147483647 as ::core::ffi::c_int;
pub const __WCHAR_MAX: ::core::ffi::c_int = __WCHAR_MAX__;
pub const WCHAR_MAX: ::core::ffi::c_int = __WCHAR_MAX;
pub const INT64_MAX: ::core::ffi::c_long = 9223372036854775807 as ::core::ffi::c_long;

pub const VTIME: ::core::ffi::c_int = 5 as ::core::ffi::c_int;
pub const VMIN: ::core::ffi::c_int = 6 as ::core::ffi::c_int;
pub const VERASE: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const _POSIX_VDISABLE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const ICRNL: ::core::ffi::c_int = 0o400 as ::core::ffi::c_int;
pub const IXANY: ::core::ffi::c_int = 0o4000 as ::core::ffi::c_int;
pub const IUTF8: ::core::ffi::c_int = 0o40000 as ::core::ffi::c_int;
pub const OPOST: ::core::ffi::c_int = 0o1 as ::core::ffi::c_int;
pub const ONLCR: ::core::ffi::c_int = 0o4 as ::core::ffi::c_int;
pub const CS8: ::core::ffi::c_int = 0o60 as ::core::ffi::c_int;
pub const CREAD: ::core::ffi::c_int = 0o200 as ::core::ffi::c_int;
pub const HUPCL: ::core::ffi::c_int = 0o2000 as ::core::ffi::c_int;
pub const TCSANOW: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const TCSAFLUSH: ::core::ffi::c_int = 2 as ::core::ffi::c_int;

pub const VIS_OCTAL: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const VIS_CSTYLE: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const VIS_SP: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const VIS_TAB: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const VIS_NL: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const VIS_SAFE: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const VIS_DQ: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
pub const VIS_ALL: ::core::ffi::c_int = 0x400 as ::core::ffi::c_int;
pub const VIS_NOSLASH: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const VIS_GLOB: ::core::ffi::c_int = 0x100 as ::core::ffi::c_int;
// Transitional re-exports: compat functions now implemented as Rust over byte
// slices, with C-signature adapters until their callers are migrated.
pub(crate) use crate::platform::compat::getprogname::getprogname;

unsafe extern "C" {
    // BSD libc-compatible APIs supplied by translated modules in `src/platform/compat`.
    pub(crate) fn setproctitle(_: *const ::core::ffi::c_char, ...);

    pub(crate) fn __ctype_get_mb_cur_max() -> size_t;
    pub(crate) fn __errno_location() -> *mut ::core::ffi::c_int;
    pub(crate) fn _exit(__status: ::core::ffi::c_int) -> !;
    pub(crate) fn cfgetispeed(__termios_p: *const termios) -> speed_t;
    pub(crate) fn cfgetospeed(__termios_p: *const termios) -> speed_t;
    pub(crate) fn cfmakeraw(__termios_p: *mut termios);
    pub(crate) fn cfsetispeed(__termios_p: *mut termios, __speed: speed_t) -> ::core::ffi::c_int;
    pub(crate) fn cfsetospeed(__termios_p: *mut termios, __speed: speed_t) -> ::core::ffi::c_int;
    pub(crate) fn chdir(__path: *const ::core::ffi::c_char) -> ::core::ffi::c_int;
    pub(crate) fn clock_gettime(__clock_id: clockid_t, __tp: *mut timespec) -> ::core::ffi::c_int;
    pub(crate) fn close(__fd: ::core::ffi::c_int) -> ::core::ffi::c_int;
    pub(crate) fn closefrom(__lowfd: ::core::ffi::c_int);
    pub(crate) fn ctime_r(__timer: *const time_t, __buf: *mut ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    pub(crate) fn dup2(__fd: ::core::ffi::c_int, __fd2: ::core::ffi::c_int) -> ::core::ffi::c_int;
    pub(crate) fn exit(__status: ::core::ffi::c_int) -> !;
    pub(crate) fn fclose(__stream: *mut FILE) -> ::core::ffi::c_int;
    pub(crate) fn fcntl(__fd: ::core::ffi::c_int, __cmd: ::core::ffi::c_int, ...) -> ::core::ffi::c_int;
    pub(crate) fn fgetc(__stream: *mut FILE) -> ::core::ffi::c_int;
    pub(crate) fn fopen(
        __filename: *const ::core::ffi::c_char,
        __modes: *const ::core::ffi::c_char,
    ) -> *mut FILE;
    pub(crate) fn fork() -> __pid_t;
    pub(crate) fn forkpty(
        __amaster: *mut ::core::ffi::c_int,
        __name: *mut ::core::ffi::c_char,
        __termp: *const termios,
        __winp: *const winsize,
    ) -> ::core::ffi::c_int;
    pub(crate) fn free(__ptr: *mut ::core::ffi::c_void);
    pub(crate) fn getcwd(__buf: *mut ::core::ffi::c_char, __size: size_t) -> *mut ::core::ffi::c_char;
    pub(crate) fn getenv(__name: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    pub(crate) fn gethostname(__name: *mut ::core::ffi::c_char, __len: size_t) -> ::core::ffi::c_int;
    pub(crate) fn getpid() -> __pid_t;
    pub(crate) fn getppid() -> __pid_t;
    pub(crate) fn gettimeofday(__tv: *mut timeval, __tz: *mut ::core::ffi::c_void) -> ::core::ffi::c_int;
    pub(crate) fn glob(
        __pattern: *const ::core::ffi::c_char,
        __flags: ::core::ffi::c_int,
        __errfunc: Option<
            unsafe extern "C" fn(*const ::core::ffi::c_char, ::core::ffi::c_int) -> ::core::ffi::c_int,
        >,
        __pglob: *mut glob_t,
    ) -> ::core::ffi::c_int;
    pub(crate) fn globfree(__pglob: *mut glob_t);
    pub(crate) fn gmtime_r(__timer: *const time_t, __tp: *mut tm) -> *mut tm;
    pub(crate) fn ioctl(__fd: ::core::ffi::c_int, __request: ::core::ffi::c_ulong, ...) -> ::core::ffi::c_int;
    pub(crate) fn isatty(__fd: ::core::ffi::c_int) -> ::core::ffi::c_int;
    pub(crate) fn kill(__pid: __pid_t, __sig: ::core::ffi::c_int) -> ::core::ffi::c_int;
    pub(crate) fn localtime(__timer: *const time_t) -> *mut tm;
    pub(crate) fn localtime_r(__timer: *const time_t, __tp: *mut tm) -> *mut tm;
    pub(crate) fn malloc_trim(__pad: size_t) -> ::core::ffi::c_int;
    pub(crate) fn mbtowc(
        __pwc: *mut wchar_t,
        __s: *const ::core::ffi::c_char,
        __n: size_t,
    ) -> ::core::ffi::c_int;
    pub(crate) fn nl_langinfo(__item: nl_item) -> *mut ::core::ffi::c_char;
    pub(crate) fn open(
        __file: *const ::core::ffi::c_char,
        __oflag: ::core::ffi::c_int,
        ...
    ) -> ::core::ffi::c_int;
    pub(crate) fn poll(__fds: *mut pollfd, __nfds: nfds_t, __timeout: ::core::ffi::c_int) -> ::core::ffi::c_int;
    pub(crate) fn prctl(__option: ::core::ffi::c_int, ...) -> ::core::ffi::c_int;
    pub(crate) fn reallocarray(
        __ptr: *mut ::core::ffi::c_void,
        __nmemb: size_t,
        __size: size_t,
    ) -> *mut ::core::ffi::c_void;
    pub(crate) fn regcomp(
        __preg: *mut regex_t,
        __pattern: *const ::core::ffi::c_char,
        __cflags: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    pub(crate) fn regexec(
        __preg: *const regex_t,
        __String: *const ::core::ffi::c_char,
        __nmatch: size_t,
        __pmatch: *mut regmatch_t,
        __eflags: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    pub(crate) fn regfree(__preg: *mut regex_t);
    pub(crate) fn setlocale(
        __category: ::core::ffi::c_int,
        __locale: *const ::core::ffi::c_char,
    ) -> *mut ::core::ffi::c_char;
    pub(crate) fn setpgid(__pid: __pid_t, __pgid: __pid_t) -> ::core::ffi::c_int;

    #[link_name = "sigaction"]
    pub(crate) fn libc_sigaction(
        __sig: ::core::ffi::c_int,
        __act: *const sigaction,
        __oact: *mut sigaction,
    ) -> ::core::ffi::c_int;

    pub(crate) fn sigemptyset(__set: *mut sigset_t) -> ::core::ffi::c_int;
    pub(crate) fn sigfillset(__set: *mut sigset_t) -> ::core::ffi::c_int;
    pub(crate) fn sigprocmask(
        __how: ::core::ffi::c_int,
        __set: *const sigset_t,
        __oset: *mut sigset_t,
    ) -> ::core::ffi::c_int;
    pub(crate) fn snprintf(
        __s: *mut ::core::ffi::c_char,
        __maxlen: size_t,
        __format: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    pub(crate) fn socketpair(
        __domain: ::core::ffi::c_int,
        __type: ::core::ffi::c_int,
        __protocol: ::core::ffi::c_int,
        __fds: *mut ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    pub(crate) fn sscanf(
        __s: *const ::core::ffi::c_char,
        __format: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;

    pub(crate) fn strcasecmp(
        __s1: *const ::core::ffi::c_char,
        __s2: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
    pub(crate) fn strcspn(__s: *const ::core::ffi::c_char, __reject: *const ::core::ffi::c_char) -> usize;
    pub(crate) fn strerror(__errnum: ::core::ffi::c_int) -> *mut ::core::ffi::c_char;
    pub(crate) fn strftime(
        __s: *mut ::core::ffi::c_char,
        __maxsize: size_t,
        __format: *const ::core::ffi::c_char,
        __tp: *const tm,
    ) -> size_t;
    pub(crate) fn strlcat(
        __dest: *mut ::core::ffi::c_char,
        __src: *const ::core::ffi::c_char,
        __n: size_t,
    ) -> usize;
    pub(crate) fn strlen(__s: *const ::core::ffi::c_char) -> size_t;
    pub(crate) fn strrchr(__s: *const ::core::ffi::c_char, __c: ::core::ffi::c_int) -> *mut ::core::ffi::c_char;
    pub(crate) fn strsignal(__sig: ::core::ffi::c_int) -> *mut ::core::ffi::c_char;
    pub(crate) fn strtoull(
        __nptr: *const ::core::ffi::c_char,
        __endptr: *mut *mut ::core::ffi::c_char,
        __base: ::core::ffi::c_int,
    ) -> ::core::ffi::c_ulonglong;
    pub(crate) fn system(__command: *const ::core::ffi::c_char) -> ::core::ffi::c_int;
    pub(crate) fn tcgetattr(__fd: ::core::ffi::c_int, __termios_p: *mut termios) -> ::core::ffi::c_int;
    pub(crate) fn tcgetpgrp(__fd: ::core::ffi::c_int) -> __pid_t;
    pub(crate) fn tcsetattr(
        __fd: ::core::ffi::c_int,
        __optional_actions: ::core::ffi::c_int,
        __termios_p: *const termios,
    ) -> ::core::ffi::c_int;
    pub(crate) fn time(__timer: *mut time_t) -> time_t;
    pub(crate) fn ttyname(__fd: ::core::ffi::c_int) -> *mut ::core::ffi::c_char;
    pub(crate) fn tzset();
    pub(crate) fn vsnprintf(
        __s: *mut ::core::ffi::c_char,
        __maxlen: size_t,
        __format: *const ::core::ffi::c_char,
        __arg: ::core::ffi::VaList,
    ) -> ::core::ffi::c_int;
    pub(crate) fn waitpid(
        __pid: __pid_t,
        __stat_loc: *mut ::core::ffi::c_int,
        __options: ::core::ffi::c_int,
    ) -> __pid_t;
    pub(crate) fn wctomb(__s: *mut ::core::ffi::c_char, __wchar: wchar_t) -> ::core::ffi::c_int;
    pub(crate) fn wcwidth(__c: wchar_t) -> ::core::ffi::c_int;
}

#[cfg(test)]
mod tests {
    #![cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]

    use crate::platform::libc_bindings::{
        __sighandler_t, FILE, cc_t, glob_t, group, intptr_t, passwd, pollfd, regex_t, regmatch_t, sigaction,
        siginfo_t, sigset_t, size_t, speed_t, stat, tcflag_t, timespec, timeval, tm, winsize,
    };
    use std::fmt::Write as _;
    use std::fs;
    use std::mem::{align_of, offset_of, size_of};
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output, Stdio};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::thread;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    const COMMAND_TIMEOUT: Duration = Duration::from_secs(4);
    const KILL_GRACE: Duration = Duration::from_millis(500);
    const POLL_INTERVAL: Duration = Duration::from_millis(10);

    static NEXT_RUN_ID: AtomicU64 = AtomicU64::new(0);

    struct ProbeDir {
        path: PathBuf,
    }

    impl ProbeDir {
        fn create() -> Self {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("_ref/tmp");
            fs::create_dir_all(&root).expect("failed to create _ref/tmp for the libc ABI probe");

            let timestamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system clock is before the Unix epoch")
                .as_nanos();
            let run_id = NEXT_RUN_ID.fetch_add(1, Ordering::Relaxed);
            let path = root.join(format!("soma-libc-abi-{}-{timestamp}-{run_id}", std::process::id()));
            fs::create_dir(&path).expect("failed to create the owned libc ABI probe directory");

            Self {
                path,
            }
        }
    }

    impl Drop for ProbeDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn run_bounded(mut command: Command, description: &str) -> Output {
        command
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command
            .spawn()
            .unwrap_or_else(|error| panic!("failed to start {description}: {error}"));
        let deadline = Instant::now() + COMMAND_TIMEOUT;

        loop {
            match child.try_wait() {
                Ok(Some(_)) => {
                    return child
                        .wait_with_output()
                        .unwrap_or_else(|error| panic!("failed to collect {description} output: {error}"));
                }
                Ok(None) if Instant::now() < deadline => thread::sleep(POLL_INTERVAL),
                Ok(None) => break,
                Err(error) => panic!("failed while waiting for {description}: {error}"),
            }
        }

        let _ = child.kill();
        let kill_deadline = Instant::now() + KILL_GRACE;
        loop {
            match child.try_wait() {
                Ok(Some(_)) => {
                    let output = child
                        .wait_with_output()
                        .unwrap_or_else(|error| {
                            panic!("failed to collect timed-out {description} output: {error}")
                        });
                    panic!(
                        "{description} exceeded {COMMAND_TIMEOUT:?}\nstdout:\n{}\nstderr:\n{}",
                        String::from_utf8_lossy(&output.stdout),
                        String::from_utf8_lossy(&output.stderr)
                    );
                }
                Ok(None) if Instant::now() < kill_deadline => thread::sleep(POLL_INTERVAL),
                Ok(None) => panic!("{description} did not exit within {KILL_GRACE:?} after kill"),
                Err(error) => panic!("failed to reap timed-out {description}: {error}"),
            }
        }
    }

    fn assert_success(output: &Output, description: &str) {
        assert!(
            output
                .status
                .success(),
            "{description} failed with {}\nstdout:\n{}\nstderr:\n{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    macro_rules! abi_line {
        ($output:ident, $name:literal, $type:ty $(, $field:ident)* $(,)?) => {{
            write!(
                &mut $output,
                "{} {} {}",
                $name,
                size_of::<$type>(),
                align_of::<$type>()
            )
            .unwrap();
            $(write!(&mut $output, " {}", offset_of!($type, $field)).unwrap();)*
            $output.push('\n');
        }};
    }

    fn rust_abi() -> String {
        let mut output = String::new();

        abi_line!(output, "timeval", timeval, tv_sec, tv_usec);
        abi_line!(output, "timespec", timespec, tv_sec, tv_nsec);
        abi_line!(
            output, "tm", tm, tm_sec, tm_min, tm_hour, tm_mday, tm_mon, tm_year, tm_wday, tm_yday, tm_isdst,
            tm_gmtoff, tm_zone,
        );
        abi_line!(
            output,
            "termios",
            crate::platform::libc_bindings::termios,
            c_iflag,
            c_oflag,
            c_cflag,
            c_lflag,
            c_line,
            c_cc,
            c2rust_unnamed,
            c2rust_unnamed_0,
        );
        abi_line!(output, "winsize", winsize, ws_row, ws_col, ws_xpixel, ws_ypixel);
        abi_line!(
            output, "stat", stat, st_dev, st_ino, st_nlink, st_mode, st_uid, st_gid, st_rdev, st_size,
            st_blksize, st_blocks, st_atim, st_mtim, st_ctim,
        );
        abi_line!(output, "passwd", passwd, pw_name, pw_passwd, pw_uid, pw_gid, pw_gecos, pw_dir, pw_shell,);
        abi_line!(output, "group", group, gr_name, gr_passwd, gr_gid, gr_mem);
        abi_line!(output, "pollfd", pollfd, fd, events, revents);
        abi_line!(output, "sigset_t", sigset_t);
        abi_line!(output, "sigaction", sigaction, sa_mask, sa_flags, sa_restorer);
        abi_line!(output, "siginfo_t", siginfo_t, si_signo, si_errno, si_code);
        abi_line!(
            output,
            "FILE",
            FILE,
            _flags,
            _IO_read_ptr,
            _IO_write_ptr,
            _chain,
            _fileno,
            _old_offset,
            _lock,
            _offset,
            _mode,
        );
        abi_line!(output, "regex_t", regex_t, buffer, allocated, used, syntax, fastmap, translate, re_nsub,);
        abi_line!(output, "regmatch_t", regmatch_t, rm_so, rm_eo);
        abi_line!(
            output,
            "glob_t",
            glob_t,
            gl_pathc,
            gl_pathv,
            gl_offs,
            gl_flags,
            gl_closedir,
            gl_readdir,
            gl_opendir,
            gl_lstat,
            gl_stat,
        );
        abi_line!(output, "cc_t", cc_t);
        abi_line!(output, "speed_t", speed_t);
        abi_line!(output, "tcflag_t", tcflag_t);
        abi_line!(output, "size_t", size_t);
        writeln!(
            &mut output,
            "intptr_t {} {} {}",
            size_of::<intptr_t>(),
            align_of::<intptr_t>(),
            (intptr_t::MIN < 0) as u8,
        )
        .unwrap();
        let ignore_handler = unsafe { std::mem::transmute::<intptr_t, __sighandler_t>(1 as intptr_t) };
        let ignore_representation = unsafe { std::mem::transmute::<__sighandler_t, intptr_t>(ignore_handler) };
        writeln!(&mut output, "SIG_IGN {ignore_representation}").unwrap();

        output
    }

    mod packed_fields {
        use super::*;

        /// Given the fixed glibc FILE layout, when its packed flags are located, then they occupy
        /// three bytes immediately before the one-byte backup buffer without shifting the offset.
        #[test]
        fn file_flags_leave_the_backup_buffer_and_offset_in_place() {
            // Given
            let mut layout = String::new();

            // When
            abi_line!(layout, "FILE", FILE, _flags2, _short_backupbuf, _old_offset);

            // Then
            assert_eq!(layout, "FILE 216 8 116 119 120\n", "FILE packed layout: {layout}");
        }

        /// Given the fixed glibc regex_t layout, when its packed flags are located, then the flag
        /// byte and seven padding bytes remain after the subexpression count at the end of the struct.
        #[test]
        fn regex_flags_and_padding_keep_their_trailing_bytes() {
            // Given
            let mut layout = String::new();

            // When
            abi_line!(
                layout,
                "regex_t",
                regex_t,
                can_be_null_regs_allocated_fastmap_accurate_no_sub_not_bol_not_eol_newline_anchor,
                c2rust_padding,
            );

            // Then
            assert_eq!(layout, "regex_t 64 8 56 57\n", "regex_t packed layout: {layout}");
        }
    }

    #[test]
    fn generated_libc_layouts_match_system_glibc_headers() {
        let probe_dir = ProbeDir::create();
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/libc_abi.c");
        let binary = probe_dir
            .path
            .join("libc-abi-probe");

        let mut compile = Command::new("cc");
        compile
            .arg("-std=c11")
            .arg("-Wall")
            .arg("-Wextra")
            .arg("-Werror")
            .arg(&source)
            .arg("-o")
            .arg(&binary)
            .env("LC_ALL", "C")
            .env("LANG", "C")
            .env("TMPDIR", &probe_dir.path);
        let compile_output = run_bounded(compile, "system C compiler");
        assert_success(&compile_output, "system C compiler");

        let mut probe = Command::new(&binary);
        probe
            .current_dir(&probe_dir.path)
            .env("LC_ALL", "C")
            .env("LANG", "C");
        let probe_output = run_bounded(probe, "C ABI probe");
        assert_success(&probe_output, "C ABI probe");
        assert_eq!(probe_output.stderr, b"", "C ABI probe wrote to stderr");

        let c_abi = String::from_utf8(probe_output.stdout).expect("C ABI probe output was not UTF-8");
        assert_eq!(c_abi, rust_abi());
    }

    /// The option table spells out this platform's `_PATH_BSHELL` and `_PATH_VI` as
    /// the `default-shell` and `editor` defaults; they must stay equal.
    #[test]
    fn shell_and_editor_option_defaults_are_the_platform_paths() {
        use crate::config::options::OptionDef;
        use crate::platform::libc_bindings::{_PATH_BSHELL, _PATH_VI};

        let path_bytes = |path: &[core::ffi::c_char]| {
            let bytes: Vec<u8> = path
                .iter()
                .map(|&byte| byte as u8)
                .collect();
            bytes[..bytes.len() - 1].to_vec()
        };
        let default_of = |name: &[u8]| {
            let Some(definition) = OptionDef::find(name) else {
                panic!("{:?} is not in the option table", String::from_utf8_lossy(name));
            };
            definition
                .default_string
                .expect("a string option has a default")
        };
        assert_eq!(default_of(b"default-shell").as_bytes(), path_bytes(&_PATH_BSHELL));
        assert_eq!(default_of(b"editor").as_bytes(), path_bytes(&_PATH_VI));
    }
}
