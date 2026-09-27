use crate::config::options::OptionStore;
use crate::environment::{self as environment, Environment};
use bstr::BString;
use nix::unistd::{AccessFlags, access as nix_access};
use std::ffi::OsStr;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::Path;
use std::{mem, ptr};

use crate::app::client::client_main;
use crate::app::log::{log_add_level, log_debug};
use crate::config::cfg::{cfg_files, cfg_nfiles, cfg_quiet};
use crate::platform::bytes::{build_c_string_or_fatal, c_string_bytes};
use crate::platform::compat::fdforkpty::getptmfd;
pub use crate::platform::libc_bindings::LanginfoItem as C2Rust_Unnamed;
pub use crate::platform::libc_bindings::{
    __S_IFMT, __mode_t, CLOCK_MONOTONIC, CLOCK_REALTIME, EEXIST, F_GETFL, F_SETFL, LC_CTYPE, LC_TIME,
    O_NONBLOCK, S_IRWXU, nl_item, stat, timespec, timeval,
};
use crate::platform::libc_bindings::{
    __errno_location, clock_gettime, environ, err, errx, exit, fcntl, fprintf, free, getcwd, getenv,
    getprogname, getpwuid, getuid, lstat, mkdir, nl_langinfo, printf, realpath, setlocale, stderr, stdout,
    strcasecmp, strcasestr, strchr, strcmp, strcspn, strerror, strncmp, strrchr, strsep, strstr, tzset,
};
use crate::platform::xmalloc::{xasprintf, xreallocarray, xsnprintf, xstrdup, xstrndup};
use crate::terminal::tty_features::tty_parse_features;
use crate::terminal::utf8::strvis_bytes;

use crate::platform::compat::getopt_long::GetOpt;

use crate::config::options::{options_create, options_default};
use crate::config::options_table::{OPTIONS_TABLE, OptionScope};
pub use crate::platform::libc_bindings::{_PATH_BSHELL, X_OK};
pub use crate::platform::libc_bindings::{VIS_CSTYLE, VIS_NL, VIS_OCTAL, VIS_TAB};
pub const TMUX_SOCK: [::core::ffi::c_char; 19] =
    unsafe { mem::transmute::<[u8; 19], [::core::ffi::c_char; 19]>(*b"$TMUX_TMPDIR:/tmp/\0") };
pub const TMUX_SOCK_PERM: i32 = 7 as i32;
pub const MODEKEY_EMACS: i32 = 0 as i32;
pub const MODEKEY_VI: i32 = 1 as i32;
pub const CLIENT_LOGIN: i32 = 0x2 as i32;
pub const CLIENT_NOSTARTSERVER: i32 = 0x1000 as i32;
pub const CLIENT_CONTROL: i32 = 0x2000 as i32;
pub const CLIENT_CONTROLCONTROL: i32 = 0x4000 as i32;
pub const CLIENT_UTF8: i32 = 0x10000 as i32;
pub const CLIENT_DEFAULTSOCKET: i32 = 0x8000000 as i32;
pub const CLIENT_NOFORK: i32 = 0x40000000 as i32;
pub static mut global_options: *mut OptionStore = ptr::null_mut();
pub static mut global_s_options: *mut OptionStore = ptr::null_mut();
pub static mut global_w_options: *mut OptionStore = ptr::null_mut();
pub static mut global_environ: *mut Environment = ptr::null_mut();
pub static mut start_time: timeval = timeval {
    tv_sec: 0,
    tv_usec: 0,
};
pub static mut socket_path: *const ::core::ffi::c_char = ptr::null();
pub static mut ptm_fd: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
pub static mut shell_command: *const ::core::ffi::c_char = ptr::null();
static mut FIND_HOME_CACHE: *const ::core::ffi::c_char = ptr::null();

#[derive(Clone, Copy)]
pub(crate) enum HomeCandidate {
    Cached(*const ::core::ffi::c_char),
    ParentEnvironment(*const ::core::ffi::c_char),
    PasswordDatabase(*const ::core::ffi::c_char),
    Missing,
}

macro_rules! c_bytes {
    ($value:expr) => {
        ::core::ffi::CStr::from_ptr($value).to_bytes()
    };
}
pub(crate) use c_bytes;

fn usage(mut status: i32) -> ! {
    // SAFETY: the format string is static and `getprogname` returns a C string.
    unsafe {
        fprintf(
            if status != 0 { stderr } else { stdout },
            b"usage: %s [-2CDhlNuVv] [-c shell-command] [-f file] [-L socket-name]\n            [-S socket-path] [-T features] [command [flags]]\n\0"
                .as_ptr() as *const ::core::ffi::c_char,
            getprogname(),
        );
        exit(status);
    }
}
unsafe fn getshell() -> *const ::core::ffi::c_char {
    let shell = getenv(b"SHELL\0".as_ptr() as *const ::core::ffi::c_char);
    if !shell.is_null() && checkshell_bytes(c_bytes!(shell)) {
        return shell;
    }
    let pw = getpwuid(getuid());
    if !pw.is_null()
        && !(*pw)
            .pw_shell
            .is_null()
        && checkshell_bytes(c_bytes!((*pw).pw_shell))
    {
        return (*pw).pw_shell;
    }
    return _PATH_BSHELL.as_ptr() as *const ::core::ffi::c_char;
}
/// Whether `shell` is an executable absolute path other than this program.
pub(crate) fn checkshell_bytes(shell: &[u8]) -> bool {
    let shell = c_string_bytes(shell);
    if !shell.starts_with(b"/") || areshell_bytes(shell) {
        return false;
    }
    let path = Path::new(OsStr::from_bytes(shell));
    nix_access(path, AccessFlags::from_bits_retain(X_OK)).is_ok()
}

pub unsafe fn checkshell(shell: *const ::core::ffi::c_char) -> i32 {
    if shell.is_null() {
        return 0;
    }
    checkshell_bytes(c_bytes!(shell)).into()
}

fn areshell_bytes(shell: &[u8]) -> bool {
    let name = match shell
        .iter()
        .rposition(|&byte| byte == b'/')
    {
        Some(slash) => &shell[slash + 1..],
        None => shell,
    };
    let Some(progname) = std::env::args_os().next() else {
        return false;
    };
    let progname = progname.into_vec();
    let mut progname = match progname
        .iter()
        .rposition(|&byte| byte == b'/')
    {
        Some(slash) => &progname[slash + 1..],
        None => &progname,
    };
    if progname.starts_with(b"-") {
        progname = &progname[1..];
    }
    name == progname
}
unsafe fn expand_path(
    mut path: *const ::core::ffi::c_char,
    mut home: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut name: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut end: *const ::core::ffi::c_char = ptr::null();
    if strncmp(path, b"~/\0".as_ptr() as *const ::core::ffi::c_char, 2 as usize) == 0 as i32 {
        if home.is_null() {
            return ptr::null_mut();
        }
        xasprintf(
            &raw mut expanded,
            b"%s%s\0".as_ptr() as *const ::core::ffi::c_char,
            home,
            path.offset(1 as i32 as isize),
        );
        return expanded;
    }
    if *path as i32 == '$' as i32 {
        end = strchr(path, '/' as i32) as *const ::core::ffi::c_char;
        if end.is_null() {
            name = xstrdup(path.offset(1 as i32 as isize));
        } else {
            name = xstrndup(path.offset(1 as i32 as isize), (end.offset_from(path) - 1isize) as usize);
        }
        let environment = &*global_environ;
        let value = environment.find_bytes(c_bytes!(name));
        free(name as *mut ::core::ffi::c_void);
        let Some(value) = value else {
            return ptr::null_mut();
        };
        if end.is_null() {
            end = b"\0".as_ptr() as *const ::core::ffi::c_char;
        }
        match value.value_bytes() {
            Some(value) => xasprintf(
                &raw mut expanded,
                b"%s%s\0".as_ptr() as *const ::core::ffi::c_char,
                build_c_string_or_fatal(|writer| writer.bytes(&value)).as_ptr(),
                end,
            ),
            None => xasprintf(
                &raw mut expanded,
                b"%s%s\0".as_ptr() as *const ::core::ffi::c_char,
                ptr::null::<::core::ffi::c_char>(),
                end,
            ),
        };
        return expanded;
    }
    return xstrdup(path);
}
unsafe fn expand_paths(
    mut s: *const ::core::ffi::c_char,
    mut paths: *mut *mut *mut ::core::ffi::c_char,
    mut n: *mut u32,
    mut no_realpath: i32,
) {
    let home = find_home_bytes();
    let mut copy: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut next: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut tmp: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut resolved: [::core::ffi::c_char; 4096] = [0; 4096];
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut path: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut i: u32 = 0;
    *paths = ptr::null_mut();
    *n = 0 as u32;
    tmp = xstrdup(s);
    copy = tmp;
    loop {
        next = strsep(&raw mut tmp, b":\0".as_ptr() as *const ::core::ffi::c_char);
        if next.is_null() {
            break;
        }
        expanded = match home.as_ref() {
            Some(home) => expand_path(next, build_c_string_or_fatal(|writer| writer.bytes(home)).as_ptr()),
            None => expand_path(next, ptr::null()),
        };
        if expanded.is_null() {
            log_debug(
                b"%s: invalid path: %s\0".as_ptr() as *const ::core::ffi::c_char,
                b"expand_paths\0".as_ptr() as *const ::core::ffi::c_char,
                next,
            );
        } else {
            if no_realpath != 0 {
                path = expanded;
            } else if realpath(expanded, &raw mut resolved as *mut ::core::ffi::c_char).is_null() {
                log_debug(
                    b"%s: realpath(\"%s\") failed: %s\0".as_ptr() as *const ::core::ffi::c_char,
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
            i = 0 as u32;
            while i < *n {
                if strcmp(path, *(*paths).offset(i as isize)) == 0 as i32 {
                    break;
                }
                i += 1;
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
                    (*n + 1) as usize,
                    size_of::<*mut *mut ::core::ffi::c_char>(),
                ) as *mut *mut ::core::ffi::c_char;
                let c2rust_fresh0 = *n;
                *n += 1;
                *(*paths).offset(c2rust_fresh0 as isize) = path;
            }
        }
    }
    free(copy as *mut ::core::ffi::c_void);
}
unsafe fn make_label(
    mut label: *const ::core::ffi::c_char,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut paths: *mut *mut ::core::ffi::c_char = ptr::null_mut();
    let mut path: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut base: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut i: u32 = 0;
    let mut n: u32 = 0;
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
        st_atim: timespec {
            tv_sec: 0,
            tv_nsec: 0,
        },
        st_mtim: timespec {
            tv_sec: 0,
            tv_nsec: 0,
        },
        st_ctim: timespec {
            tv_sec: 0,
            tv_nsec: 0,
        },
        __glibc_reserved: [0; 3],
    };
    let mut uid: u32 = 0;
    *cause = ptr::null_mut();
    if label.is_null() {
        label = b"default\0".as_ptr() as *const ::core::ffi::c_char;
    }
    uid = getuid() as u32;
    expand_paths(TMUX_SOCK.as_ptr(), &raw mut paths, &raw mut n, 0 as i32);
    if n == 0 as u32 {
        xasprintf(cause, b"no suitable socket path\0".as_ptr() as *const ::core::ffi::c_char);
        return ptr::null_mut();
    }
    path = *paths.offset(0isize);
    i = 1 as u32;
    while i < n {
        free(*paths.offset(i as isize) as *mut ::core::ffi::c_void);
        i += 1;
    }
    free(paths as *mut ::core::ffi::c_void);
    xasprintf(&raw mut base, b"%s/tmux-%ld\0".as_ptr() as *const ::core::ffi::c_char, path, uid as i64);
    free(path as *mut ::core::ffi::c_void);
    if mkdir(base, S_IRWXU as __mode_t) != 0 as i32 && *__errno_location() != EEXIST {
        xasprintf(
            cause,
            b"couldn't create directory %s (%s)\0".as_ptr() as *const ::core::ffi::c_char,
            base,
            strerror(*__errno_location()),
        );
    } else if lstat(base, &raw mut sb) != 0 as i32 {
        xasprintf(
            cause,
            b"couldn't read directory %s (%s)\0".as_ptr() as *const ::core::ffi::c_char,
            base,
            strerror(*__errno_location()),
        );
    } else if !(sb.st_mode & __S_IFMT as __mode_t == 0o40000 as __mode_t) {
        xasprintf(cause, b"%s is not a directory\0".as_ptr() as *const ::core::ffi::c_char, base);
    } else if sb.st_uid != uid || sb.st_mode & TMUX_SOCK_PERM as __mode_t != 0 as __mode_t {
        xasprintf(cause, b"directory %s has unsafe permissions\0".as_ptr() as *const ::core::ffi::c_char, base);
    } else {
        xasprintf(&raw mut path, b"%s/%s\0".as_ptr() as *const ::core::ffi::c_char, base, label);
        free(base as *mut ::core::ffi::c_void);
        return path;
    }
    free(base as *mut ::core::ffi::c_void);
    return ptr::null_mut();
}
/// Returns the shell basename, except that a trailing slash keeps the full path.
pub(crate) fn shell_argv0_name_bytes(shell: &[u8]) -> &[u8] {
    let shell = c_string_bytes(shell);
    let Some(slash) = shell
        .iter()
        .rposition(|&byte| byte == b'/')
    else {
        return shell;
    };
    if slash + 1 == shell.len() {
        shell
    } else {
        &shell[slash + 1..]
    }
}

pub(crate) unsafe fn shell_argv0_name(shell: *const ::core::ffi::c_char) -> *const ::core::ffi::c_char {
    let shell_bytes = c_bytes!(shell);
    let name = shell_argv0_name_bytes(shell_bytes);
    shell.add(shell_bytes.len() - name.len())
}

/// Builds the shell's argv[0], prefixed with `-` for a login shell.
pub(crate) fn shell_argv0_bytes(shell: &[u8], is_login: bool) -> BString {
    let name = shell_argv0_name_bytes(shell);
    let mut argv0 = Vec::with_capacity(name.len() + usize::from(is_login));
    if is_login {
        argv0.push(b'-');
    }
    argv0.extend_from_slice(name);
    argv0.into()
}

pub unsafe fn shell_argv0(shell: *const ::core::ffi::c_char, is_login: i32) -> *mut ::core::ffi::c_char {
    let argv0 = shell_argv0_bytes(c_bytes!(shell), is_login != 0);
    let argv0 = build_c_string_or_fatal(|value| value.bytes(&argv0));
    xstrdup(argv0.as_ptr())
}
pub fn setblocking(mut fd: i32, mut state: i32) {
    let mut mode: i32 = 0;
    // SAFETY: `fcntl` accepts any descriptor value and the command arguments match its ABI.
    unsafe {
        mode = fcntl(fd, F_GETFL);
        if mode != -1 as i32 {
            if state == 0 {
                mode |= O_NONBLOCK;
            } else {
                mode &= !O_NONBLOCK;
            }
            fcntl(fd, F_SETFL, mode);
        }
    }
}
pub fn get_timer() -> u64 {
    let mut ts: timespec = timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `ts` is a valid out-parameter for both clock calls.
    unsafe {
        if clock_gettime(CLOCK_MONOTONIC, &raw mut ts) != 0 as i32 {
            clock_gettime(CLOCK_REALTIME, &raw mut ts);
        }
    }
    let seconds = ts.tv_sec as u64;
    let millis = (ts.tv_nsec as u64) / 1_000_000;
    return seconds * 1000 + millis;
}
/// Cleans a valid name and blocks format commands in untrusted input.
pub(crate) fn clean_name_bytes(name: &[u8], untrusted: bool) -> Option<BString> {
    let name = c_string_bytes(name);
    if !check_name_bytes(name) {
        return None;
    }
    let mut copy = name.to_vec();
    if untrusted {
        for index in 0..copy.len() {
            if copy[index] == b'#' && copy.get(index + 1) == Some(&b'(') {
                copy[index] = b'_';
            }
        }
    }
    Some(strvis_bytes(&copy, VIS_OCTAL | VIS_CSTYLE | VIS_TAB | VIS_NL).into())
}

pub unsafe fn clean_name(name: *const ::core::ffi::c_char, untrusted: i32) -> *mut ::core::ffi::c_char {
    let Some(cleaned) = clean_name_bytes(c_bytes!(name), untrusted != 0) else {
        return ptr::null_mut();
    };
    let cleaned = build_c_string_or_fatal(|value| value.bytes(&cleaned));
    xstrdup(cleaned.as_ptr())
}

/// Whether a name contains only complete UTF-8 and printable ASCII bytes.
pub(crate) fn check_name_bytes(name: &[u8]) -> bool {
    let name = c_string_bytes(name);
    std::str::from_utf8(name).is_ok()
        && name
            .iter()
            .all(|&byte| !byte.is_ascii() || matches!(byte, 0x20..=0x7e))
}

pub unsafe fn check_name(name: *const ::core::ffi::c_char) -> i32 {
    check_name_bytes(c_bytes!(name)).into()
}
pub unsafe fn sig2name(mut signo: i32) -> *const ::core::ffi::c_char {
    static mut s: [::core::ffi::c_char; 11] = [0; 11];
    xsnprintf(
        &raw mut s as *mut ::core::ffi::c_char,
        size_of::<[::core::ffi::c_char; 11]>(),
        b"%d\0".as_ptr() as *const ::core::ffi::c_char,
        signo,
    );
    return &raw mut s as *mut ::core::ffi::c_char;
}
pub unsafe fn find_cwd() -> *const ::core::ffi::c_char {
    let mut resolved1: [::core::ffi::c_char; 4096] = [0; 4096];
    let mut resolved2: [::core::ffi::c_char; 4096] = [0; 4096];
    static mut cwd: [::core::ffi::c_char; 4096] = [0; 4096];
    let mut pwd: *const ::core::ffi::c_char = ptr::null();
    if getcwd(&raw mut cwd as *mut ::core::ffi::c_char, size_of::<[::core::ffi::c_char; 4096]>()).is_null() {
        return ptr::null();
    }
    pwd = getenv(b"PWD\0".as_ptr() as *const ::core::ffi::c_char);
    if pwd.is_null() || *pwd as i32 == '\0' as i32 {
        return &raw mut cwd as *mut ::core::ffi::c_char;
    }
    if realpath(pwd, &raw mut resolved1 as *mut ::core::ffi::c_char).is_null() {
        return &raw mut cwd as *mut ::core::ffi::c_char;
    }
    if realpath(&raw mut cwd as *mut ::core::ffi::c_char, &raw mut resolved2 as *mut ::core::ffi::c_char)
        .is_null()
    {
        return &raw mut cwd as *mut ::core::ffi::c_char;
    }
    if strcmp(&raw mut resolved1 as *mut ::core::ffi::c_char, &raw mut resolved2 as *mut ::core::ffi::c_char)
        != 0 as i32
    {
        return &raw mut cwd as *mut ::core::ffi::c_char;
    }
    return pwd;
}

/// Returns the current directory bytes as an owned value.
pub(crate) fn find_cwd_bytes() -> Option<BString> {
    let cwd = std::env::current_dir().ok()?;
    let cwd_bytes = cwd
        .as_os_str()
        .as_bytes();
    if cwd_bytes.len() >= 4096 {
        return None;
    }
    let fallback = BString::from(cwd_bytes.to_vec());

    let Some(pwd) = std::env::var_os("PWD") else {
        return Some(fallback);
    };
    if pwd.is_empty() {
        return Some(fallback);
    }
    let Ok(resolved_pwd) = std::fs::canonicalize(&pwd) else {
        return Some(fallback);
    };
    let Ok(resolved_cwd) = std::fs::canonicalize(&cwd) else {
        return Some(fallback);
    };
    if resolved_pwd
        .as_os_str()
        .as_bytes()
        .len()
        >= 4096
        || resolved_cwd
            .as_os_str()
            .as_bytes()
            .len()
            >= 4096
    {
        return Some(fallback);
    }
    if resolved_pwd == resolved_cwd {
        Some(BString::from(pwd.into_vec()))
    } else {
        Some(fallback)
    }
}

pub unsafe fn find_home() -> *const ::core::ffi::c_char {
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
        HomeCandidate::Missing => ptr::null(),
    }
}

/// Returns the cached home directory bytes as an owned value.
///
/// # Safety
/// This must run on the role thread because `find_home` mutates its shared cache.
pub(crate) unsafe fn find_home_bytes() -> Option<BString> {
    let home = find_home();
    if home.is_null() {
        None
    } else {
        Some(BString::from(c_bytes!(home).to_vec()))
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
pub fn getversion() -> *const ::core::ffi::c_char {
    return TMUX_VERSION.as_ptr() as *const ::core::ffi::c_char;
}
unsafe fn main_0(mut argc: i32, mut argv: *mut *mut ::core::ffi::c_char) -> i32 {
    let mut path: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut label: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut var: *mut *mut ::core::ffi::c_char = ptr::null_mut();
    let mut s: *const ::core::ffi::c_char = ptr::null();
    let mut keys: i32 = 0;
    let mut feat: i32 = 0 as i32;
    let mut fflag: i32 = 0 as i32;
    let mut flags: u64 = 0 as u64;
    let mut i: u32 = 0;
    if setlocale(LC_CTYPE, b"en_US.UTF-8\0".as_ptr() as *const ::core::ffi::c_char).is_null()
        && setlocale(LC_CTYPE, b"C.UTF-8\0".as_ptr() as *const ::core::ffi::c_char).is_null()
    {
        if setlocale(LC_CTYPE, b"\0".as_ptr() as *const ::core::ffi::c_char).is_null() {
            errx(1 as i32, b"invalid LC_ALL, LC_CTYPE or LANG\0".as_ptr() as *const ::core::ffi::c_char);
        }
        s = nl_langinfo(C2Rust_Unnamed::CODESET.0 as nl_item);
        if strcasecmp(s, b"UTF-8\0".as_ptr() as *const ::core::ffi::c_char) != 0 as i32
            && strcasecmp(s, b"UTF8\0".as_ptr() as *const ::core::ffi::c_char) != 0 as i32
        {
            errx(
                1 as i32,
                b"need UTF-8 locale (LC_CTYPE) but have %s\0".as_ptr() as *const ::core::ffi::c_char,
                s,
            );
        }
    }
    setlocale(LC_TIME, b"\0".as_ptr() as *const ::core::ffi::c_char);
    tzset();
    if **argv as i32 == '-' as i32 {
        flags = CLIENT_LOGIN as u64;
    }
    global_environ = environment::environ_create();
    let environment = &mut *global_environ;
    var = environ;
    while !(*var).is_null() {
        environment.put_bytes(c_bytes!(*var), false);
        var = var.offset(1);
    }
    if let Some(cwd) = find_cwd_bytes() {
        environment.set_bytes(b"PWD", cwd, false);
    }
    expand_paths(TMUX_CONF.as_ptr(), &raw mut cfg_files, &raw mut cfg_nfiles, 1 as i32);
    // `main` keeps the argument strings alive until the process exits, so the
    // option arguments can be kept as raw pointers like the C globals were.
    let args: Vec<&::core::ffi::CStr> = (0..argc as usize)
        .map(|i| ::core::ffi::CStr::from_ptr(*argv.add(i)))
        .collect();
    let mut getopt = GetOpt::new(&args, b"2c:CDdf:hlL:NqS:T:uUvV");
    while let Some((opt, optarg)) = getopt.next_opt() {
        let optarg = optarg.map_or(ptr::null(), ::core::ffi::CStr::as_ptr);
        match opt {
            50 => {
                tty_parse_features(b"256", b":,", &mut feat, None);
            }
            99 => {
                shell_command = optarg;
            }
            68 => {
                flags |= CLIENT_NOFORK as u64;
            }
            67 => {
                if flags & CLIENT_CONTROL as u64 != 0 {
                    flags |= CLIENT_CONTROLCONTROL as u64;
                } else {
                    flags |= CLIENT_CONTROL as u64;
                }
            }
            102 => {
                if fflag == 0 {
                    fflag = 1 as i32;
                    i = 0 as u32;
                    while i < cfg_nfiles {
                        free(*cfg_files.offset(i as isize) as *mut ::core::ffi::c_void);
                        i += 1;
                    }
                    cfg_nfiles = 0 as u32;
                }
                cfg_files = xreallocarray(
                    cfg_files as *mut ::core::ffi::c_void,
                    (cfg_nfiles + 1) as usize,
                    size_of::<*mut ::core::ffi::c_char>(),
                ) as *mut *mut ::core::ffi::c_char;
                let c2rust_fresh1 = cfg_nfiles;
                cfg_nfiles += 1;
                *cfg_files.offset(c2rust_fresh1 as isize) = xstrdup(optarg);
                cfg_quiet = 0 as i32;
            }
            104 => {
                usage(0 as i32);
            }
            86 => {
                printf(b"tmux %s\n\0".as_ptr() as *const ::core::ffi::c_char, getversion());
                exit(0 as i32);
            }
            108 => {
                flags |= CLIENT_LOGIN as u64;
            }
            76 => {
                free(label as *mut ::core::ffi::c_void);
                label = xstrdup(optarg);
            }
            78 => {
                flags |= CLIENT_NOSTARTSERVER as u64;
            }
            113 => {}
            83 => {
                free(path as *mut ::core::ffi::c_void);
                path = xstrdup(optarg);
            }
            84 => {
                tty_parse_features(c_bytes!(optarg), b":,", &mut feat, None);
            }
            117 => {
                flags |= CLIENT_UTF8 as u64;
            }
            118 => {
                log_add_level();
            }
            _ => {
                usage(1 as i32);
            }
        }
    }
    let optind = getopt.optind();
    argc -= optind as i32;
    argv = argv.add(optind);
    if !shell_command.is_null() && argc != 0 as i32 {
        usage(1 as i32);
    }
    if flags & CLIENT_NOFORK as u64 != 0 && argc != 0 as i32 {
        usage(1 as i32);
    }
    ptm_fd = getptmfd();
    if ptm_fd == -1 as i32 {
        err(1 as i32, b"getptmfd\0".as_ptr() as *const ::core::ffi::c_char);
    }
    if 0 as i32 != 0 as i32 {
        err(1 as i32, b"pledge\0".as_ptr() as *const ::core::ffi::c_char);
    }
    if !getenv(b"TMUX\0".as_ptr() as *const ::core::ffi::c_char).is_null() {
        flags |= CLIENT_UTF8 as u64;
    } else {
        s = getenv(b"LC_ALL\0".as_ptr() as *const ::core::ffi::c_char);
        if s.is_null() || *s as i32 == '\0' as i32 {
            s = getenv(b"LC_CTYPE\0".as_ptr() as *const ::core::ffi::c_char);
        }
        if s.is_null() || *s as i32 == '\0' as i32 {
            s = getenv(b"LANG\0".as_ptr() as *const ::core::ffi::c_char);
        }
        if s.is_null() || *s as i32 == '\0' as i32 {
            s = b"\0".as_ptr() as *const ::core::ffi::c_char;
        }
        if !strcasestr(s, b"UTF-8\0".as_ptr() as *const ::core::ffi::c_char).is_null()
            || !strcasestr(s, b"UTF8\0".as_ptr() as *const ::core::ffi::c_char).is_null()
        {
            flags |= CLIENT_UTF8 as u64;
        }
    }
    global_options = options_create(None);
    global_s_options = options_create(None);
    global_w_options = options_create(None);
    for oe in OPTIONS_TABLE {
        if oe
            .scope
            .contains(OptionScope::SERVER)
        {
            options_default(global_options, oe);
        }
        if oe
            .scope
            .contains(OptionScope::SESSION)
        {
            options_default(global_s_options, oe);
        }
        if oe
            .scope
            .contains(OptionScope::WINDOW)
        {
            options_default(global_w_options, oe);
        }
    }
    let server_options = &mut *global_options;
    let session_options = &mut *global_s_options;
    let window_options = &mut *global_w_options;
    session_options.set_string(b"default-shell", c_bytes!(getshell()), false);
    s = getenv(b"VISUAL\0".as_ptr() as *const ::core::ffi::c_char);
    if !s.is_null() || {
        s = getenv(b"EDITOR\0".as_ptr() as *const ::core::ffi::c_char);
        !s.is_null()
    } {
        server_options.set_string(b"editor", c_bytes!(s), false);
        if !(strrchr(s, '/' as i32) as *const ::core::ffi::c_char).is_null() {
            s = (strrchr(s, '/' as i32) as *const ::core::ffi::c_char).offset(1 as i32 as isize);
        }
        if !(strstr(s, b"vi\0".as_ptr() as *const ::core::ffi::c_char) as *const ::core::ffi::c_char).is_null() {
            keys = MODEKEY_VI;
        } else {
            keys = MODEKEY_EMACS;
        }
        session_options.set_number(b"status-keys", keys as i64);
        window_options.set_number(b"mode-keys", keys as i64);
    }
    if path.is_null() && label.is_null() {
        s = getenv(b"TMUX\0".as_ptr() as *const ::core::ffi::c_char);
        if !s.is_null() && *s as i32 != '\0' as i32 && *s as i32 != ',' as i32 {
            path = xstrdup(s);
            *path.offset(strcspn(path, b",\0".as_ptr() as *const ::core::ffi::c_char) as isize) =
                '\0' as ::core::ffi::c_char;
        }
    }
    if path.is_null() {
        path = make_label(label, &raw mut cause);
        if path.is_null() {
            if !cause.is_null() {
                fprintf(stderr, b"%s\n\0".as_ptr() as *const ::core::ffi::c_char, cause);
                free(cause as *mut ::core::ffi::c_void);
            }
            exit(1 as i32);
        }
        flags |= CLIENT_DEFAULTSOCKET as u64;
    }
    socket_path = path;
    free(label as *mut ::core::ffi::c_void);
    let retval = client_main(argc, argv, flags, feat);
    exit(retval);
}
pub const TMUX_VERSION: [::core::ffi::c_char; 9] =
    unsafe { mem::transmute::<[u8; 9], [::core::ffi::c_char; 9]>(*b"next-3.9\0") };
pub const TMUX_CONF: [::core::ffi::c_char; 85] = unsafe {
    mem::transmute::<[u8; 85], [::core::ffi::c_char; 85]>(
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
        .chain(::core::iter::once(ptr::null_mut()))
        .collect();
    unsafe {
        ::std::process::exit(main_0(
            (args_ptrs.len() - 1) as i32,
            args_ptrs.as_mut_ptr() as *mut *mut ::core::ffi::c_char,
        ) as i32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;

    #[test]
    fn shell_byte_helpers_keep_c_string_boundaries() {
        assert_eq!(shell_argv0_name_bytes(b""), b"");
        assert_eq!(shell_argv0_name_bytes(b"/bin/sh"), b"sh");
        assert_eq!(shell_argv0_name_bytes(b"/bin/"), b"/bin/");
        assert_eq!(shell_argv0_name_bytes(b"/bin/\xff"), b"\xff");
        assert_eq!(shell_argv0_name_bytes(b"/bin/sh\0ignored"), b"sh");
        assert_eq!(&shell_argv0_bytes(b"/bin/sh", false)[..], b"sh");
        assert_eq!(&shell_argv0_bytes(b"/bin/sh\0ignored", true)[..], b"-sh");
    }

    #[test]
    fn name_byte_helpers_match_the_c_adapters() {
        assert!(check_name_bytes(b""));
        assert!(check_name_bytes(b"caf\xc3\xa9"));
        assert!(check_name_bytes(b"ok\0\xff"));
        assert!(!check_name_bytes(b"bad\xff"));
        assert!(!check_name_bytes(b"line\n"));

        assert_eq!(&clean_name_bytes(b"", false).unwrap()[..], b"");
        assert_eq!(&clean_name_bytes(b"plain", false).unwrap()[..], b"plain");
        assert_eq!(&clean_name_bytes(b"#(cmd)", true).unwrap()[..], b"_(cmd)");
        assert_eq!(&clean_name_bytes(b"ok\0ignored", false).unwrap()[..], b"ok");
        assert_eq!(clean_name_bytes(b"bad\xff", false), None);
    }

    #[test]
    fn shell_check_and_directory_copies_cover_byte_inputs() {
        assert!(!checkshell_bytes(b""));
        assert!(!checkshell_bytes(b"bin/sh"));
        assert!(!checkshell_bytes(b"/definitely/missing/\xff"));
        assert_eq!(checkshell_bytes(b"/bin/sh\0ignored"), checkshell_bytes(b"/bin/sh"));
    }

    #[test]
    fn c_adapters_match_the_byte_helpers() {
        unsafe {
            let shell = CString::new("/bin/sh").unwrap();
            let argv0 = shell_argv0(shell.as_ptr(), 1);
            assert_eq!(c_bytes!(argv0), &shell_argv0_bytes(b"/bin/sh", true)[..]);
            free(argv0.cast());

            let name = CString::new("#(cmd)").unwrap();
            let cleaned = clean_name(name.as_ptr(), 1);
            assert_eq!(c_bytes!(cleaned), &clean_name_bytes(b"#(cmd)", true).unwrap()[..]);
            free(cleaned.cast());

            let cwd = find_cwd_bytes();
            let cwd_pointer = find_cwd();
            assert_eq!(
                cwd.as_ref()
                    .map(|value| &value[..]),
                (!cwd_pointer.is_null()).then(|| c_bytes!(cwd_pointer)),
            );

            let home = find_home_bytes();
            let home_pointer = find_home();
            assert_eq!(
                home.as_ref()
                    .map(|value| &value[..]),
                (!home_pointer.is_null()).then(|| c_bytes!(home_pointer)),
            );
        }
    }
}
