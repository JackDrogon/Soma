unsafe extern "C" {
    pub type environ;
    pub type options;
    pub type options_entry;
    unsafe fn getptmfd() -> ::core::ffi::c_int;
    unsafe fn xreallocarray(
        _: *mut ::core::ffi::c_void,
        _: size_t,
        _: size_t,
    ) -> *mut ::core::ffi::c_void;
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn xstrndup(
        _: *const ::core::ffi::c_char,
        _: size_t,
    ) -> *mut ::core::ffi::c_char;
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
    static mut cfg_files: *mut *mut ::core::ffi::c_char;
    static mut cfg_nfiles: u_int;
    static mut cfg_quiet: ::core::ffi::c_int;
    unsafe fn options_create(_: *mut options) -> *mut options;
    unsafe fn options_default(
        _: *mut options,
        _: *const options_table_entry,
    ) -> *mut options_entry;
    unsafe fn options_set_string(
        _: *mut options,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
        _: *const ::core::ffi::c_char,
        ...
    ) -> *mut options_entry;
    unsafe fn options_set_number(
        _: *mut options,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_longlong,
    ) -> *mut options_entry;
    static options_table: [options_table_entry; 0];
    unsafe fn environ_create() -> *mut environ;
    unsafe fn environ_find(
        _: *mut environ,
        _: *const ::core::ffi::c_char,
    ) -> *mut environ_entry;
    unsafe fn environ_set(
        _: *mut environ,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
        _: *const ::core::ffi::c_char,
        ...
    );
    unsafe fn environ_put(
        _: *mut environ,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
    );
    unsafe fn tty_parse_features(
        _: *const ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        _: *mut ::core::ffi::c_int,
        _: *mut ::core::ffi::c_int,
    );
    unsafe fn client_main(
        _: ::core::ffi::c_int,
        _: *mut *mut ::core::ffi::c_char,
        _: uint64_t,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn utf8_isvalid(_: *const ::core::ffi::c_char) -> ::core::ffi::c_int;
    unsafe fn utf8_stravis(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
    ) -> size_t;
    unsafe fn log_add_level();
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
}
use crate::libc_bindings::{
    __errno_location, access, clock_gettime, environ, err, errx, exit, fcntl, fprintf, free,
    getcwd, getenv, getprogname, getpwuid, getuid, lstat, mkdir, nl_langinfo, printf, realpath,
    setlocale, stderr, stdout, strcasecmp, strcasestr, strchr, strcmp, strcspn, strerror, strncmp,
    strrchr, strsep, strstr, tzset, BSDgetopt, BSDoptarg, BSDoptind,
};
pub use crate::libc_bindings::{
    _IO_FILE, _IO_codecvt, _IO_lock_t, _IO_marker, _IO_wide_data, FILE, __blksize_t,
    __blkcnt_t, __clockid_t, __dev_t, __gid_t, __ino_t, __mode_t, __nlink_t, __off_t,
    __off64_t, __suseconds_t, __syscall_slong_t, __time_t, __u_int, __uid_t, __uint64_t,
    CLOCK_MONOTONIC, CLOCK_REALTIME, EEXIST, F_GETFL, F_SETFL, LC_CTYPE, LC_TIME,
    O_NONBLOCK, S_IRWXU, __LC_CTYPE, __LC_TIME, __S_IEXEC, __S_IFMT, __S_IREAD, __S_IWRITE,
    clockid_t, nl_item, passwd, size_t, stat, timespec, timeval, u_int, uid_t, uint64_t,
};
pub use crate::libc_bindings::LanginfoItem as C2Rust_Unnamed;

#[derive(Copy, Clone)]
#[repr(C)]
pub struct environ_entry {
    pub name: *mut ::core::ffi::c_char,
    pub value: *mut ::core::ffi::c_char,
    pub flags: ::core::ffi::c_int,
    pub entry: C2Rust_Unnamed_0,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_0 {
    pub rbe_left: *mut environ_entry,
    pub rbe_right: *mut environ_entry,
    pub rbe_parent: *mut environ_entry,
    pub rbe_color: ::core::ffi::c_int,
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
pub use crate::libc_bindings::{X_OK, _PATH_BSHELL};
pub use crate::libc_bindings::NULL;
pub use crate::libc_bindings::{VIS_CSTYLE, VIS_NL, VIS_OCTAL, VIS_TAB};
pub const TMUX_SOCK: [::core::ffi::c_char; 19] = unsafe {
    ::core::mem::transmute::<
        [u8; 19],
        [::core::ffi::c_char; 19],
    >(*b"$TMUX_TMPDIR:/tmp/\0")
};
pub const TMUX_SOCK_PERM: ::core::ffi::c_int = 7 as ::core::ffi::c_int;
pub const MODEKEY_EMACS: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const MODEKEY_VI: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const CLIENT_LOGIN: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const CLIENT_NOSTARTSERVER: ::core::ffi::c_int = 0x1000 as ::core::ffi::c_int;
pub const CLIENT_CONTROL: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const CLIENT_CONTROLCONTROL: ::core::ffi::c_int = 0x4000 as ::core::ffi::c_int;
pub const CLIENT_UTF8: ::core::ffi::c_int = 0x10000 as ::core::ffi::c_int;
pub const CLIENT_DEFAULTSOCKET: ::core::ffi::c_int = 0x8000000 as ::core::ffi::c_int;
pub const CLIENT_NOFORK: ::core::ffi::c_int = 0x40000000 as ::core::ffi::c_int;
pub const OPTIONS_TABLE_SERVER: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const OPTIONS_TABLE_SESSION: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const OPTIONS_TABLE_WINDOW: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut global_options: *mut options = ::core::ptr::null_mut::<options>();
#[unsafe(no_mangle)]
pub static mut global_s_options: *mut options = ::core::ptr::null_mut::<options>();
#[unsafe(no_mangle)]
pub static mut global_w_options: *mut options = ::core::ptr::null_mut::<options>();
#[unsafe(no_mangle)]
pub static mut global_environ: *mut environ = ::core::ptr::null_mut::<environ>();
#[unsafe(no_mangle)]
pub static mut start_time: timeval = timeval { tv_sec: 0, tv_usec: 0 };
#[unsafe(no_mangle)]
pub static mut socket_path: *const ::core::ffi::c_char = ::core::ptr::null::<
    ::core::ffi::c_char,
>();
#[unsafe(no_mangle)]
pub static mut ptm_fd: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut shell_command: *const ::core::ffi::c_char = ::core::ptr::null::<
    ::core::ffi::c_char,
>();
static mut FIND_HOME_CACHE: *const ::core::ffi::c_char = ::core::ptr::null();

#[derive(Clone, Copy)]
pub(crate) enum HomeCandidate {
    Cached(*const ::core::ffi::c_char),
    ParentEnvironment(*const ::core::ffi::c_char),
    PasswordDatabase(*const ::core::ffi::c_char),
    Missing,
}
unsafe extern "C" fn usage(mut status: ::core::ffi::c_int) -> ! {
    fprintf(
        if status != 0 { stderr } else { stdout },
        b"usage: %s [-2CDhlNuVv] [-c shell-command] [-f file] [-L socket-name]\n            [-S socket-path] [-T features] [command [flags]]\n\0"
            .as_ptr() as *const ::core::ffi::c_char,
        getprogname(),
    );
    exit(status);
}
unsafe extern "C" fn getshell() -> *const ::core::ffi::c_char {
    let mut pw: *mut passwd = ::core::ptr::null_mut::<passwd>();
    let mut shell: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    shell = getenv(b"SHELL\0".as_ptr() as *const ::core::ffi::c_char);
    if checkshell(shell) != 0 {
        return shell;
    }
    pw = getpwuid(getuid());
    if !pw.is_null() && checkshell((*pw).pw_shell) != 0 {
        return (*pw).pw_shell;
    }
    return _PATH_BSHELL.as_ptr() as *const ::core::ffi::c_char;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn checkshell(
    mut shell: *const ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    if shell.is_null() || *shell as ::core::ffi::c_int != '/' as ::core::ffi::c_int {
        return 0 as ::core::ffi::c_int;
    }
    if areshell(shell) != 0 {
        return 0 as ::core::ffi::c_int;
    }
    if access(shell, X_OK) != 0 as ::core::ffi::c_int {
        return 0 as ::core::ffi::c_int;
    }
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn areshell(
    mut shell: *const ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut progname: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut ptr: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    ptr = strrchr(shell, '/' as ::core::ffi::c_int) as *const ::core::ffi::c_char;
    if !ptr.is_null() {
        ptr = ptr.offset(1);
    } else {
        ptr = shell;
    }
    progname = getprogname();
    if *progname as ::core::ffi::c_int == '-' as ::core::ffi::c_int {
        progname = progname.offset(1);
    }
    if strcmp(ptr, progname) == 0 as ::core::ffi::c_int {
        return 1 as ::core::ffi::c_int;
    }
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn expand_path(
    mut path: *const ::core::ffi::c_char,
    mut home: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut end: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut value: *mut environ_entry = ::core::ptr::null_mut::<environ_entry>();
    if strncmp(path, b"~/\0".as_ptr() as *const ::core::ffi::c_char, 2 as size_t)
        == 0 as ::core::ffi::c_int
    {
        if home.is_null() {
            return ::core::ptr::null_mut::<::core::ffi::c_char>();
        }
        xasprintf(
            &raw mut expanded,
            b"%s%s\0".as_ptr() as *const ::core::ffi::c_char,
            home,
            path.offset(1 as ::core::ffi::c_int as isize),
        );
        return expanded;
    }
    if *path as ::core::ffi::c_int == '$' as ::core::ffi::c_int {
        end = strchr(path, '/' as ::core::ffi::c_int) as *const ::core::ffi::c_char;
        if end.is_null() {
            name = xstrdup(path.offset(1 as ::core::ffi::c_int as isize));
        } else {
            name = xstrndup(
                path.offset(1 as ::core::ffi::c_int as isize),
                (end.offset_from(path) - 1isize) as size_t,
            );
        }
        value = environ_find(global_environ, name);
        free(name as *mut ::core::ffi::c_void);
        if value.is_null() {
            return ::core::ptr::null_mut::<::core::ffi::c_char>();
        }
        if end.is_null() {
            end = b"\0".as_ptr() as *const ::core::ffi::c_char;
        }
        xasprintf(
            &raw mut expanded,
            b"%s%s\0".as_ptr() as *const ::core::ffi::c_char,
            (*value).value,
            end,
        );
        return expanded;
    }
    return xstrdup(path);
}
unsafe extern "C" fn expand_paths(
    mut s: *const ::core::ffi::c_char,
    mut paths: *mut *mut *mut ::core::ffi::c_char,
    mut n: *mut u_int,
    mut no_realpath: ::core::ffi::c_int,
) {
    let mut home: *const ::core::ffi::c_char = find_home();
    let mut copy: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut next: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut tmp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut resolved: [::core::ffi::c_char; 4096] = [0; 4096];
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut path: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut i: u_int = 0;
    *paths = ::core::ptr::null_mut::<*mut ::core::ffi::c_char>();
    *n = 0 as u_int;
    tmp = xstrdup(s);
    copy = tmp;
    loop {
        next = strsep(&raw mut tmp, b":\0".as_ptr() as *const ::core::ffi::c_char);
        if next.is_null() {
            break;
        }
        expanded = expand_path(next, home);
        if expanded.is_null() {
            log_debug(
                b"%s: invalid path: %s\0".as_ptr() as *const ::core::ffi::c_char,
                b"expand_paths\0".as_ptr() as *const ::core::ffi::c_char,
                next,
            );
        } else {
            if no_realpath != 0 {
                path = expanded;
            } else if realpath(expanded, &raw mut resolved as *mut ::core::ffi::c_char)
                .is_null()
            {
                log_debug(
                    b"%s: realpath(\"%s\") failed: %s\0".as_ptr()
                        as *const ::core::ffi::c_char,
                    b"expand_paths\0".as_ptr() as *const ::core::ffi::c_char,
                    expanded,
                    strerror(*__errno_location()),
                );
                free(expanded as *mut ::core::ffi::c_void);
                continue;
            } else {
                path = xstrdup(&raw mut resolved as *mut ::core::ffi::c_char);
                free(expanded as *mut ::core::ffi::c_void);
            }
            i = 0 as u_int;
            while i < *n {
                if strcmp(path, *(*paths).offset(i as isize)) == 0 as ::core::ffi::c_int
                {
                    break;
                }
                i = i.wrapping_add(1);
            }
            if i != *n {
                log_debug(
                    b"%s: duplicate path: %s\0".as_ptr() as *const ::core::ffi::c_char,
                    b"expand_paths\0".as_ptr() as *const ::core::ffi::c_char,
                    path,
                );
                free(path as *mut ::core::ffi::c_void);
            } else {
                *paths = xreallocarray(
                    *paths as *mut ::core::ffi::c_void,
                    (*n).wrapping_add(1 as u_int) as size_t,
                    ::core::mem::size_of::<*mut *mut ::core::ffi::c_char>(),
                ) as *mut *mut ::core::ffi::c_char;
                let c2rust_fresh0 = *n;
                *n = (*n).wrapping_add(1);
                *(*paths).offset(c2rust_fresh0 as isize) = path;
            }
        }
    }
    free(copy as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn make_label(
    mut label: *const ::core::ffi::c_char,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut paths: *mut *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        *mut ::core::ffi::c_char,
    >();
    let mut path: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut base: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut i: u_int = 0;
    let mut n: u_int = 0;
    let mut sb: stat = stat {
        st_dev: 0,
        st_ino: 0,
        st_nlink: 0,
        st_mode: 0,
        st_uid: 0,
        st_gid: 0,
        __pad0: 0,
        st_rdev: 0,
        st_size: 0,
        st_blksize: 0,
        st_blocks: 0,
        st_atim: timespec { tv_sec: 0, tv_nsec: 0 },
        st_mtim: timespec { tv_sec: 0, tv_nsec: 0 },
        st_ctim: timespec { tv_sec: 0, tv_nsec: 0 },
        __glibc_reserved: [0; 3],
    };
    let mut uid: uid_t = 0;
    *cause = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if label.is_null() {
        label = b"default\0".as_ptr() as *const ::core::ffi::c_char;
    }
    uid = getuid() as uid_t;
    expand_paths(
        TMUX_SOCK.as_ptr(),
        &raw mut paths,
        &raw mut n,
        0 as ::core::ffi::c_int,
    );
    if n == 0 as u_int {
        xasprintf(
            cause,
            b"no suitable socket path\0".as_ptr() as *const ::core::ffi::c_char,
        );
        return ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    path = *paths.offset(0isize);
    i = 1 as u_int;
    while i < n {
        free(*paths.offset(i as isize) as *mut ::core::ffi::c_void);
        i = i.wrapping_add(1);
    }
    free(paths as *mut ::core::ffi::c_void);
    xasprintf(
        &raw mut base,
        b"%s/tmux-%ld\0".as_ptr() as *const ::core::ffi::c_char,
        path,
        uid as ::core::ffi::c_long,
    );
    free(path as *mut ::core::ffi::c_void);
    if mkdir(base, S_IRWXU as __mode_t) != 0 as ::core::ffi::c_int
        && *__errno_location() != EEXIST
    {
        xasprintf(
            cause,
            b"couldn't create directory %s (%s)\0".as_ptr()
                as *const ::core::ffi::c_char,
            base,
            strerror(*__errno_location()),
        );
    } else if lstat(base, &raw mut sb) != 0 as ::core::ffi::c_int {
        xasprintf(
            cause,
            b"couldn't read directory %s (%s)\0".as_ptr() as *const ::core::ffi::c_char,
            base,
            strerror(*__errno_location()),
        );
    } else if !(sb.st_mode & __S_IFMT as __mode_t == 0o40000 as __mode_t) {
        xasprintf(
            cause,
            b"%s is not a directory\0".as_ptr() as *const ::core::ffi::c_char,
            base,
        );
    } else if sb.st_uid != uid
        || sb.st_mode & TMUX_SOCK_PERM as __mode_t != 0 as __mode_t
    {
        xasprintf(
            cause,
            b"directory %s has unsafe permissions\0".as_ptr()
                as *const ::core::ffi::c_char,
            base,
        );
    } else {
        xasprintf(
            &raw mut path,
            b"%s/%s\0".as_ptr() as *const ::core::ffi::c_char,
            base,
            label,
        );
        free(base as *mut ::core::ffi::c_void);
        return path;
    }
    free(base as *mut ::core::ffi::c_void);
    return ::core::ptr::null_mut::<::core::ffi::c_char>();
}
pub(crate) unsafe fn shell_argv0_name(
    shell: *const ::core::ffi::c_char,
) -> *const ::core::ffi::c_char {
    let slash = strrchr(shell, '/' as ::core::ffi::c_int) as *const ::core::ffi::c_char;
    if !slash.is_null()
        && *slash.offset(1isize) as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
    {
        slash.offset(1 as ::core::ffi::c_int as isize)
    } else {
        shell
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn shell_argv0(
    mut shell: *const ::core::ffi::c_char,
    mut is_login: ::core::ffi::c_int,
) -> *mut ::core::ffi::c_char {
    let mut argv0: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let name = shell_argv0_name(shell);
    if is_login != 0 {
        xasprintf(&raw mut argv0, b"-%s\0".as_ptr() as *const ::core::ffi::c_char, name);
    } else {
        xasprintf(&raw mut argv0, b"%s\0".as_ptr() as *const ::core::ffi::c_char, name);
    }
    return argv0;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn setblocking(
    mut fd: ::core::ffi::c_int,
    mut state: ::core::ffi::c_int,
) {
    let mut mode: ::core::ffi::c_int = 0;
    mode = fcntl(fd, F_GETFL);
    if mode != -1 as ::core::ffi::c_int {
        if state == 0 {
            mode |= O_NONBLOCK;
        } else {
            mode &= !O_NONBLOCK;
        }
        fcntl(fd, F_SETFL, mode);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn get_timer() -> uint64_t {
    let mut ts: timespec = timespec { tv_sec: 0, tv_nsec: 0 };
    if clock_gettime(CLOCK_MONOTONIC, &raw mut ts) != 0 as ::core::ffi::c_int {
        clock_gettime(CLOCK_REALTIME, &raw mut ts);
    }
    return (ts.tv_sec as ::core::ffi::c_ulonglong)
        .wrapping_mul(1000 as ::core::ffi::c_ulonglong)
        .wrapping_add(
            (ts.tv_nsec as ::core::ffi::c_ulonglong)
                .wrapping_div(1000000 as ::core::ffi::c_ulonglong),
        ) as uint64_t;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clean_name(
    mut name: *const ::core::ffi::c_char,
    mut untrusted: ::core::ffi::c_int,
) -> *mut ::core::ffi::c_char {
    let mut copy: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut cp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut new_name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    if utf8_isvalid(name) == 0 {
        return ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    copy = xstrdup(name);
    cp = copy;
    while *cp as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        if untrusted != 0
            && *cp.offset(0isize) as ::core::ffi::c_int == '#' as ::core::ffi::c_int
            && *cp.offset(1isize) as ::core::ffi::c_int == '(' as ::core::ffi::c_int
        {
            *cp = '_' as ::core::ffi::c_char;
        }
        cp = cp.offset(1);
    }
    utf8_stravis(&raw mut new_name, copy, VIS_OCTAL | VIS_CSTYLE | VIS_TAB | VIS_NL);
    free(copy as *mut ::core::ffi::c_void);
    return new_name;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn check_name(
    mut name: *const ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    if utf8_isvalid(name) == 0 {
        return 0 as ::core::ffi::c_int;
    }
    return 1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sig2name(
    mut signo: ::core::ffi::c_int,
) -> *const ::core::ffi::c_char {
    static mut s: [::core::ffi::c_char; 11] = [0; 11];
    xsnprintf(
        &raw mut s as *mut ::core::ffi::c_char,
        ::core::mem::size_of::<[::core::ffi::c_char; 11]>(),
        b"%d\0".as_ptr() as *const ::core::ffi::c_char,
        signo,
    );
    return &raw mut s as *mut ::core::ffi::c_char;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn find_cwd() -> *const ::core::ffi::c_char {
    let mut resolved1: [::core::ffi::c_char; 4096] = [0; 4096];
    let mut resolved2: [::core::ffi::c_char; 4096] = [0; 4096];
    static mut cwd: [::core::ffi::c_char; 4096] = [0; 4096];
    let mut pwd: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    if getcwd(
            &raw mut cwd as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 4096]>(),
        )
        .is_null()
    {
        return ::core::ptr::null::<::core::ffi::c_char>();
    }
    pwd = getenv(b"PWD\0".as_ptr() as *const ::core::ffi::c_char);
    if pwd.is_null() || *pwd as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        return &raw mut cwd as *mut ::core::ffi::c_char;
    }
    if realpath(pwd, &raw mut resolved1 as *mut ::core::ffi::c_char).is_null() {
        return &raw mut cwd as *mut ::core::ffi::c_char;
    }
    if realpath(
            &raw mut cwd as *mut ::core::ffi::c_char,
            &raw mut resolved2 as *mut ::core::ffi::c_char,
        )
        .is_null()
    {
        return &raw mut cwd as *mut ::core::ffi::c_char;
    }
    if strcmp(
        &raw mut resolved1 as *mut ::core::ffi::c_char,
        &raw mut resolved2 as *mut ::core::ffi::c_char,
    ) != 0 as ::core::ffi::c_int
    {
        return &raw mut cwd as *mut ::core::ffi::c_char;
    }
    return pwd;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn find_home() -> *const ::core::ffi::c_char {
    match find_home_candidate() {
        HomeCandidate::Cached(home) => home,
        HomeCandidate::ParentEnvironment(home) => {
            FIND_HOME_CACHE = home;
            home
        }
        HomeCandidate::PasswordDatabase(home) => {
            FIND_HOME_CACHE = xstrdup(home);
            FIND_HOME_CACHE
        }
        HomeCandidate::Missing => ::core::ptr::null(),
    }
}

pub(crate) unsafe fn find_home_candidate() -> HomeCandidate {
    if !FIND_HOME_CACHE.is_null() {
        return HomeCandidate::Cached(FIND_HOME_CACHE);
    }
    let home = getenv(c"HOME".as_ptr());
    if !home.is_null() && *home != 0 {
        return HomeCandidate::ParentEnvironment(home);
    }
    let pw = getpwuid(getuid());
    if pw.is_null() {
        HomeCandidate::Missing
    } else {
        HomeCandidate::PasswordDatabase((*pw).pw_dir)
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn getversion() -> *const ::core::ffi::c_char {
    return TMUX_VERSION.as_ptr() as *const ::core::ffi::c_char;
}
unsafe fn main_0(
    mut argc: ::core::ffi::c_int,
    mut argv: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut path: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut label: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut var: *mut *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        *mut ::core::ffi::c_char,
    >();
    let mut s: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut cwd: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut opt: ::core::ffi::c_int = 0;
    let mut keys: ::core::ffi::c_int = 0;
    let mut feat: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut fflag: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut flags: uint64_t = 0 as uint64_t;
    let mut oe: *const options_table_entry = ::core::ptr::null::<options_table_entry>();
    let mut i: u_int = 0;
    if setlocale(LC_CTYPE, b"en_US.UTF-8\0".as_ptr() as *const ::core::ffi::c_char)
        .is_null()
        && setlocale(LC_CTYPE, b"C.UTF-8\0".as_ptr() as *const ::core::ffi::c_char)
            .is_null()
    {
        if setlocale(LC_CTYPE, b"\0".as_ptr() as *const ::core::ffi::c_char).is_null() {
            errx(
                1 as ::core::ffi::c_int,
                b"invalid LC_ALL, LC_CTYPE or LANG\0".as_ptr()
                    as *const ::core::ffi::c_char,
            );
        }
        s = nl_langinfo(C2Rust_Unnamed::CODESET.0 as nl_item);
        if strcasecmp(s, b"UTF-8\0".as_ptr() as *const ::core::ffi::c_char)
            != 0 as ::core::ffi::c_int
            && strcasecmp(s, b"UTF8\0".as_ptr() as *const ::core::ffi::c_char)
                != 0 as ::core::ffi::c_int
        {
            errx(
                1 as ::core::ffi::c_int,
                b"need UTF-8 locale (LC_CTYPE) but have %s\0".as_ptr()
                    as *const ::core::ffi::c_char,
                s,
            );
        }
    }
    setlocale(LC_TIME, b"\0".as_ptr() as *const ::core::ffi::c_char);
    tzset();
    if **argv as ::core::ffi::c_int == '-' as ::core::ffi::c_int {
        flags = CLIENT_LOGIN as uint64_t;
    }
    global_environ = environ_create();
    var = environ;
    while !(*var).is_null() {
        environ_put(global_environ, *var, 0 as ::core::ffi::c_int);
        var = var.offset(1);
    }
    cwd = find_cwd();
    if !cwd.is_null() {
        environ_set(
            global_environ,
            b"PWD\0".as_ptr() as *const ::core::ffi::c_char,
            0 as ::core::ffi::c_int,
            b"%s\0".as_ptr() as *const ::core::ffi::c_char,
            cwd,
        );
    }
    expand_paths(
        TMUX_CONF.as_ptr(),
        &raw mut cfg_files,
        &raw mut cfg_nfiles,
        1 as ::core::ffi::c_int,
    );
    loop {
        opt = BSDgetopt(
            argc,
            argv,
            b"2c:CDdf:hlL:NqS:T:uUvV\0".as_ptr() as *const ::core::ffi::c_char,
        );
        if opt == -1 as ::core::ffi::c_int {
            break;
        }
        match opt {
            50 => {
                tty_parse_features(
                    b"256\0".as_ptr() as *const ::core::ffi::c_char,
                    b":,\0".as_ptr() as *const ::core::ffi::c_char,
                    &raw mut feat,
                    ::core::ptr::null_mut::<::core::ffi::c_int>(),
                );
            }
            99 => {
                shell_command = BSDoptarg;
            }
            68 => {
                flags |= CLIENT_NOFORK as uint64_t;
            }
            67 => {
                if flags & CLIENT_CONTROL as uint64_t != 0 {
                    flags |= CLIENT_CONTROLCONTROL as uint64_t;
                } else {
                    flags |= CLIENT_CONTROL as uint64_t;
                }
            }
            102 => {
                if fflag == 0 {
                    fflag = 1 as ::core::ffi::c_int;
                    i = 0 as u_int;
                    while i < cfg_nfiles {
                        free(*cfg_files.offset(i as isize) as *mut ::core::ffi::c_void);
                        i = i.wrapping_add(1);
                    }
                    cfg_nfiles = 0 as u_int;
                }
                cfg_files = xreallocarray(
                    cfg_files as *mut ::core::ffi::c_void,
                    cfg_nfiles.wrapping_add(1 as u_int) as size_t,
                    ::core::mem::size_of::<*mut ::core::ffi::c_char>(),
                ) as *mut *mut ::core::ffi::c_char;
                let c2rust_fresh1 = cfg_nfiles;
                cfg_nfiles = cfg_nfiles.wrapping_add(1);
                *cfg_files.offset(c2rust_fresh1 as isize) = xstrdup(BSDoptarg);
                cfg_quiet = 0 as ::core::ffi::c_int;
            }
            104 => {
                usage(0 as ::core::ffi::c_int);
            }
            86 => {
                printf(
                    b"tmux %s\n\0".as_ptr() as *const ::core::ffi::c_char,
                    getversion(),
                );
                exit(0 as ::core::ffi::c_int);
            }
            108 => {
                flags |= CLIENT_LOGIN as uint64_t;
            }
            76 => {
                free(label as *mut ::core::ffi::c_void);
                label = xstrdup(BSDoptarg);
            }
            78 => {
                flags |= CLIENT_NOSTARTSERVER as uint64_t;
            }
            113 => {}
            83 => {
                free(path as *mut ::core::ffi::c_void);
                path = xstrdup(BSDoptarg);
            }
            84 => {
                tty_parse_features(
                    BSDoptarg,
                    b":,\0".as_ptr() as *const ::core::ffi::c_char,
                    &raw mut feat,
                    ::core::ptr::null_mut::<::core::ffi::c_int>(),
                );
            }
            117 => {
                flags |= CLIENT_UTF8 as uint64_t;
            }
            118 => {
                log_add_level();
            }
            _ => {
                usage(1 as ::core::ffi::c_int);
            }
        }
    }
    argc -= BSDoptind;
    argv = argv.offset(BSDoptind as isize);
    if !shell_command.is_null() && argc != 0 as ::core::ffi::c_int {
        usage(1 as ::core::ffi::c_int);
    }
    if flags & CLIENT_NOFORK as uint64_t != 0 && argc != 0 as ::core::ffi::c_int {
        usage(1 as ::core::ffi::c_int);
    }
    ptm_fd = getptmfd();
    if ptm_fd == -1 as ::core::ffi::c_int {
        err(
            1 as ::core::ffi::c_int,
            b"getptmfd\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    if 0 as ::core::ffi::c_int != 0 as ::core::ffi::c_int {
        err(1 as ::core::ffi::c_int, b"pledge\0".as_ptr() as *const ::core::ffi::c_char);
    }
    if !getenv(b"TMUX\0".as_ptr() as *const ::core::ffi::c_char).is_null() {
        flags |= CLIENT_UTF8 as uint64_t;
    } else {
        s = getenv(b"LC_ALL\0".as_ptr() as *const ::core::ffi::c_char);
        if s.is_null() || *s as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
            s = getenv(b"LC_CTYPE\0".as_ptr() as *const ::core::ffi::c_char);
        }
        if s.is_null() || *s as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
            s = getenv(b"LANG\0".as_ptr() as *const ::core::ffi::c_char);
        }
        if s.is_null() || *s as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
            s = b"\0".as_ptr() as *const ::core::ffi::c_char;
        }
        if !strcasestr(s, b"UTF-8\0".as_ptr() as *const ::core::ffi::c_char).is_null()
            || !strcasestr(s, b"UTF8\0".as_ptr() as *const ::core::ffi::c_char).is_null()
        {
            flags |= CLIENT_UTF8 as uint64_t;
        }
    }
    global_options = options_create(::core::ptr::null_mut::<options>());
    global_s_options = options_create(::core::ptr::null_mut::<options>());
    global_w_options = options_create(::core::ptr::null_mut::<options>());
    oe = &raw const options_table as *const options_table_entry;
    while !(*oe).name.is_null() {
        if (*oe).scope & OPTIONS_TABLE_SERVER != 0 {
            options_default(global_options, oe);
        }
        if (*oe).scope & OPTIONS_TABLE_SESSION != 0 {
            options_default(global_s_options, oe);
        }
        if (*oe).scope & OPTIONS_TABLE_WINDOW != 0 {
            options_default(global_w_options, oe);
        }
        oe = oe.offset(1);
    }
    options_set_string(
        global_s_options,
        b"default-shell\0".as_ptr() as *const ::core::ffi::c_char,
        0 as ::core::ffi::c_int,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        getshell(),
    );
    s = getenv(b"VISUAL\0".as_ptr() as *const ::core::ffi::c_char);
    if !s.is_null()
        || {
            s = getenv(b"EDITOR\0".as_ptr() as *const ::core::ffi::c_char);
            !s.is_null()
        }
    {
        options_set_string(
            global_options,
            b"editor\0".as_ptr() as *const ::core::ffi::c_char,
            0 as ::core::ffi::c_int,
            b"%s\0".as_ptr() as *const ::core::ffi::c_char,
            s,
        );
        if !(strrchr(s, '/' as ::core::ffi::c_int) as *const ::core::ffi::c_char)
            .is_null()
        {
            s = (strrchr(s, '/' as ::core::ffi::c_int) as *const ::core::ffi::c_char)
                .offset(1 as ::core::ffi::c_int as isize);
        }
        if !(strstr(s, b"vi\0".as_ptr() as *const ::core::ffi::c_char)
            as *const ::core::ffi::c_char)
            .is_null()
        {
            keys = MODEKEY_VI;
        } else {
            keys = MODEKEY_EMACS;
        }
        options_set_number(
            global_s_options,
            b"status-keys\0".as_ptr() as *const ::core::ffi::c_char,
            keys as ::core::ffi::c_longlong,
        );
        options_set_number(
            global_w_options,
            b"mode-keys\0".as_ptr() as *const ::core::ffi::c_char,
            keys as ::core::ffi::c_longlong,
        );
    }
    if path.is_null() && label.is_null() {
        s = getenv(b"TMUX\0".as_ptr() as *const ::core::ffi::c_char);
        if !s.is_null() && *s as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
            && *s as ::core::ffi::c_int != ',' as ::core::ffi::c_int
        {
            path = xstrdup(s);
            *path
                .offset(
                    strcspn(path, b",\0".as_ptr() as *const ::core::ffi::c_char) as isize,
                ) = '\0' as ::core::ffi::c_char;
        }
    }
    if path.is_null() {
        path = make_label(label, &raw mut cause);
        if path.is_null() {
            if !cause.is_null() {
                fprintf(stderr, b"%s\n\0".as_ptr() as *const ::core::ffi::c_char, cause);
                free(cause as *mut ::core::ffi::c_void);
            }
            exit(1 as ::core::ffi::c_int);
        }
        flags |= CLIENT_DEFAULTSOCKET as uint64_t;
    }
    socket_path = path;
    free(label as *mut ::core::ffi::c_void);
    let retval = client_main(argc, argv, flags, feat);
    #[cfg(feature = "usdt-probes")]
    crate::trace::probes::runtime__stop!(|| ());
    crate::runtime::backend::shutdown();
    #[cfg(feature = "usdt-probes")]
    crate::trace::probes::runtime__stopped!(|| ());
    exit(retval);
}
pub const TMUX_VERSION: [::core::ffi::c_char; 9] = unsafe {
    ::core::mem::transmute::<[u8; 9], [::core::ffi::c_char; 9]>(*b"next-3.9\0")
};
pub const TMUX_CONF: [::core::ffi::c_char; 85] = unsafe {
    ::core::mem::transmute::<
        [u8; 85],
        [::core::ffi::c_char; 85],
    >(
        *b"/etc/tmux.conf:~/.tmux.conf:$XDG_CONFIG_HOME/tmux/tmux.conf:~/.config/tmux/tmux.conf\0",
    )
};
pub fn main() {
    use ::std::os::unix::ffi::OsStringExt;

    let mut args_strings: Vec<Vec<u8>> = ::std::env::args_os()
        .map(|arg| {
            ::std::ffi::CString::new(arg.into_vec())
                .expect("Failed to convert argument into CString.")
                .into_bytes_with_nul()
        })
        .collect();
    let mut args_ptrs: Vec<*mut ::core::ffi::c_char> = args_strings
        .iter_mut()
        .map(|arg| arg.as_mut_ptr() as *mut ::core::ffi::c_char)
        .chain(::core::iter::once(::core::ptr::null_mut()))
        .collect();
    unsafe {
        ::std::process::exit(
            main_0(
                (args_ptrs.len() - 1) as ::core::ffi::c_int,
                args_ptrs.as_mut_ptr() as *mut *mut ::core::ffi::c_char,
            ) as i32,
        )
    }
}
