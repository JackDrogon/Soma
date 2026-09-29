use bstr::{BString, ByteSlice};
use nix::unistd::{AccessFlags, access as nix_access};
use std::ffi::{CStr, OsStr};
use std::fs::{self, DirBuilder};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::Path;
use std::ptr;

use crate::app::client::client_main;
use crate::app::core::{CoreHandle, CoreOwner, current_core};
use crate::app::log::{LogBytes, log_add_level};
use crate::app::server_client::ClientFlags;
use crate::environment::Environment;
use crate::platform::bytes::{ByteWriter, build_c_string_or_fatal, c_string_bytes};
use crate::platform::libc_bindings::LanginfoItem;
use crate::platform::libc_bindings::{
    __errno_location, clock_gettime, fcntl, getprogname, getpwuid, getuid, nl_langinfo, setlocale, strcasecmp,
    strerror, tzset,
};
use crate::platform::libc_bindings::{
    CLOCK_MONOTONIC, CLOCK_REALTIME, EINVAL, F_GETFL, F_SETFL, LC_CTYPE, LC_TIME, O_NONBLOCK, X_OK, nl_item,
    timespec,
};
use crate::platform::{write_stderr, write_stdout};
use crate::terminal::tty_features::{TerminalFeatures, tty_parse_features};
use crate::terminal::utf8::strvis_bytes;

use crate::platform::compat::getopt_long::GetOpt;

use crate::config::options::{OPTIONS_TABLE, OptionScope};
use crate::platform::libc_bindings::{VIS_CSTYLE, VIS_NL, VIS_OCTAL, VIS_TAB};
const TMUX_SOCK: &[u8] = b"$TMUX_TMPDIR:/tmp/";
const TMUX_SOCK_PERM: u32 = 0o7;
const TMUX_CONF: &[u8] = b"/etc/tmux.conf:~/.tmux.conf:$XDG_CONFIG_HOME/tmux/tmux.conf:~/.config/tmux/tmux.conf";
const MODEKEY_EMACS: i64 = 0;
const MODEKEY_VI: i64 = 1;

macro_rules! c_bytes {
    ($value:expr) => {
        ::core::ffi::CStr::from_ptr($value).to_bytes()
    };
}
pub(crate) use c_bytes;

fn print_usage(status: i32) {
    let program_name = getprogname();
    let output = [
        b"usage: ".as_slice(),
        &program_name,
        b" [-2CDhlNuVv] [-c shell-command] [-f file] [-L socket-name]\n            [-S socket-path] [-T features] [command [flags]]\n",
    ];
    if status != 0 {
        write_stderr(&output);
    } else {
        write_stdout(&output);
    }
}

fn exit_error(status: i32, message: &[u8], detail: Option<&[u8]>, error: Option<&[u8]>) -> ! {
    let program_name = getprogname();
    let detail = if let Some(detail) = detail { detail } else { b"" };
    let (error_separator, error) = if let Some(error) = error {
        (b": ".as_slice(), error)
    } else {
        (b"".as_slice(), b"".as_slice())
    };
    write_stderr(&[&program_name, b": ", message, detail, error_separator, error, b"\n"]);
    std::process::exit(status)
}
fn get_shell() -> BString {
    if let Some(shell) = std::env::var_os("SHELL") {
        let shell = shell.into_vec();
        if checkshell(&shell) {
            return shell.into();
        }
    }

    // SAFETY: the password entry is copied before another lookup can replace libc's storage.
    unsafe {
        let password_entry = getpwuid(getuid());
        if !password_entry.is_null()
            && !(*password_entry)
                .pw_shell
                .is_null()
        {
            let shell = c_bytes!((*password_entry).pw_shell);
            if checkshell(shell) {
                return shell.into();
            }
        }
    }
    b"/bin/sh"
        .as_slice()
        .into()
}
/// Whether `shell` is an executable absolute path other than this program.
pub(crate) fn checkshell(shell: &[u8]) -> bool {
    let shell = c_string_bytes(shell);
    let path = Path::new(OsStr::from_bytes(shell));
    shell.starts_with(b"/") && !areshell(shell) && nix_access(path, AccessFlags::from_bits_retain(X_OK)).is_ok()
}

fn areshell(shell: &[u8]) -> bool {
    let name = basename(shell);
    let Some(progname) = std::env::args_os().next() else {
        return false;
    };
    let progname = progname.into_vec();
    let progname = basename(&progname);
    let progname = match progname.strip_prefix(b"-") {
        Some(progname) => progname,
        None => progname,
    };
    name == progname
}

fn basename(path: &[u8]) -> &[u8] {
    match path
        .iter()
        .rposition(|byte| *byte == b'/')
    {
        Some(slash) => &path[slash + 1..],
        None => path,
    }
}
fn expand_path(path: &[u8], home: Option<&[u8]>, environment: &Environment) -> Option<BString> {
    if let Some(suffix) = path.strip_prefix(b"~/") {
        let mut expanded = home?.to_vec();
        expanded.push(b'/');
        expanded.extend_from_slice(suffix);
        return Some(expanded.into());
    }
    if path.first() != Some(&b'$') {
        return Some(path.into());
    }

    let slash = match path.find_byte(b'/') {
        Some(slash) => slash,
        None => path.len(),
    };
    let value = environment.find(&path[1..slash])?;
    let mut expanded = match value.value() {
        Some(value) => value.to_vec(),
        None => b"(null)".to_vec(),
    };
    expanded.extend_from_slice(&path[slash..]);
    Some(expanded.into())
}

fn expand_paths(
    list: &[u8],
    home: Option<&[u8]>,
    environment: &Environment,
    canonicalize: bool,
) -> Vec<BString> {
    let mut paths = Vec::new();
    for candidate in list.split(|byte| *byte == b':') {
        let Some(expanded) = expand_path(candidate, home, environment) else {
            crate::log_debug!("expand_paths: invalid path: {}", LogBytes::new(candidate));
            continue;
        };
        let path = if canonicalize {
            let path = Path::new(OsStr::from_bytes(&expanded));
            let resolved = match fs::canonicalize(path) {
                Ok(resolved) => resolved,
                Err(error) => {
                    crate::log_debug!(
                        "expand_paths: realpath(\"{}\") failed: {}",
                        LogBytes::new(&expanded),
                        error_text(&error)
                    );
                    continue;
                }
            };
            BString::from(
                resolved
                    .into_os_string()
                    .into_vec(),
            )
        } else {
            expanded
        };
        if paths.contains(&path) {
            crate::log_debug!("expand_paths: duplicate path: {}", LogBytes::new(&path));
        } else {
            paths.push(path);
        }
    }
    paths
}

#[derive(Debug)]
struct SocketPathError(BString);

struct SocketPathSelection {
    path: BString,
    is_default: bool,
}

fn built_bytes(build: impl FnOnce(&mut ByteWriter)) -> BString {
    build_c_string_or_fatal(build)
        .into_bytes()
        .into()
}

fn socket_error(parts: &[&[u8]]) -> SocketPathError {
    SocketPathError(built_bytes(|message| {
        for part in parts {
            message.bytes(part);
        }
    }))
}

fn error_text(error: &std::io::Error) -> BString {
    let errno = match error.raw_os_error() {
        Some(errno) => errno,
        None => EINVAL,
    };
    // SAFETY: `strerror` returns a NUL-terminated diagnostic for this immediate copy.
    unsafe { c_bytes!(strerror(errno)).into() }
}

fn make_label(
    label: Option<&[u8]>,
    user_id: u32,
    home: Option<&[u8]>,
    environment: &Environment,
) -> Result<BString, SocketPathError> {
    let mut paths = expand_paths(TMUX_SOCK, home, environment, true);
    if paths.is_empty() {
        return Err(SocketPathError(
            b"no suitable socket path"
                .as_slice()
                .into(),
        ));
    };
    let path = paths.swap_remove(0);
    let base = built_bytes(|message| {
        message.bytes(&path);
        message.bytes(b"/tmux-");
        message.write_fmt(format_args!("{user_id}"));
    });
    let base_path = Path::new(OsStr::from_bytes(&base));
    if let Err(error) = DirBuilder::new()
        .mode(0o700)
        .create(base_path)
        && error.kind() != std::io::ErrorKind::AlreadyExists
    {
        let error = error_text(&error);
        return Err(socket_error(&[b"couldn't create directory ", &base, b" (", &error, b")"]));
    }
    let metadata = fs::symlink_metadata(base_path).map_err(|error| {
        let error = error_text(&error);
        socket_error(&[b"couldn't read directory ", &base, b" (", &error, b")"])
    })?;
    if !metadata
        .file_type()
        .is_dir()
    {
        return Err(socket_error(&[&base, b" is not a directory"]));
    }
    if metadata.uid() != user_id || metadata.mode() & TMUX_SOCK_PERM != 0 {
        return Err(socket_error(&[b"directory ", &base, b" has unsafe permissions"]));
    }

    Ok(built_bytes(|path| {
        path.bytes(&base);
        path.bytes(b"/");
        path.bytes(match label {
            Some(label) => label,
            None => b"default",
        });
    }))
}
/// Returns the shell basename, except that a trailing slash keeps the full path.
pub(crate) fn shell_argv0_name(shell: &[u8]) -> &[u8] {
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

/// Builds the shell's argv[0], prefixed with `-` for a login shell.
pub(crate) fn shell_argv0(shell: &[u8], is_login: bool) -> BString {
    let name = shell_argv0_name(shell);
    let mut argv0 = Vec::with_capacity(name.len() + usize::from(is_login));
    if is_login {
        argv0.push(b'-');
    }
    argv0.extend_from_slice(name);
    argv0.into()
}
pub fn setblocking(fd: i32, state: i32) {
    // SAFETY: `fcntl` accepts any descriptor value and the command arguments match its ABI.
    unsafe {
        let mode = fcntl(fd, F_GETFL);
        if mode == -1 {
            return;
        }
        let mode = if state == 0 {
            mode | O_NONBLOCK
        } else {
            mode & !O_NONBLOCK
        };
        fcntl(fd, F_SETFL, mode);
    }
}
pub fn get_timer() -> u64 {
    let mut ts: timespec = timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `ts` is a valid out-parameter for both clock calls.
    unsafe {
        if clock_gettime(CLOCK_MONOTONIC, &raw mut ts) != 0 {
            clock_gettime(CLOCK_REALTIME, &raw mut ts);
        }
    }
    ts.tv_sec as u64 * 1000 + ts.tv_nsec as u64 / 1_000_000
}
/// Cleans a valid name and blocks format commands in untrusted input.
pub(crate) fn clean_name(name: &[u8], untrusted: bool) -> Option<BString> {
    let name = c_string_bytes(name);
    if !check_name(name) {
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

/// Whether a name contains only complete UTF-8 and printable ASCII bytes.
pub(crate) fn check_name(name: &[u8]) -> bool {
    let name = c_string_bytes(name);
    let printable = name
        .iter()
        .all(|&byte| !byte.is_ascii() || matches!(byte, 0x20..=0x7e));
    std::str::from_utf8(name).is_ok() && printable
}
/// Returns a decimal signal number using tmux's fallback spelling.
pub fn sig2name(signo: i32) -> BString {
    signo
        .to_string()
        .into_bytes()
        .into()
}
/// Returns the current directory bytes as an owned value.
pub(crate) fn find_cwd() -> Option<BString> {
    let cwd = std::env::current_dir().ok()?;
    let cwd_bytes = cwd
        .as_os_str()
        .as_bytes();
    if cwd_bytes.len() >= 4096 {
        return None;
    }
    let fallback = BString::from(cwd_bytes.to_vec());

    let Some(pwd) = std::env::var_os("PWD").filter(|pwd| !pwd.is_empty()) else {
        return Some(fallback);
    };
    let (Ok(resolved_pwd), Ok(resolved_cwd)) = (std::fs::canonicalize(&pwd), std::fs::canonicalize(&cwd)) else {
        return Some(fallback);
    };
    let pwd_too_long = resolved_pwd
        .as_os_str()
        .as_bytes()
        .len()
        >= 4096;
    let cwd_too_long = resolved_cwd
        .as_os_str()
        .as_bytes()
        .len()
        >= 4096;
    if pwd_too_long || cwd_too_long {
        return Some(fallback);
    }
    if resolved_pwd == resolved_cwd {
        Some(BString::from(pwd.into_vec()))
    } else {
        Some(fallback)
    }
}

/// Returns the role-cached home directory bytes as an owned value.
///
/// # Safety
/// This must run on the role thread because the cache and password entry are role-local borrows.
pub(crate) unsafe fn find_home() -> Option<BString> {
    find_home_for_core(current_core())
}

/// Returns the home directory through an explicit role root.
pub(crate) unsafe fn find_home_for_core(core: CoreHandle) -> Option<BString> {
    let state = core.state();
    if let Some(home) = state.cached_home() {
        return Some(home);
    }

    let home = if let Some(environment_home) = std::env::var_os("HOME").filter(|home| !home.is_empty()) {
        BString::from(environment_home.into_vec())
    } else {
        let password_entry = getpwuid(getuid());
        if password_entry.is_null() {
            return None;
        }
        BString::from(c_bytes!((*password_entry).pw_dir).to_vec())
    };
    state.cache_home(home.clone());
    Some(home)
}

pub fn getversion() -> *const ::core::ffi::c_char {
    c"next-3.9".as_ptr()
}

#[derive(Debug)]
enum StartupExit {
    Usage(i32),
    Version,
}

struct StartupOptions {
    flags: ClientFlags,
    shell_command: Option<BString>,
    config_files: Vec<BString>,
    socket_label: Option<BString>,
    socket_path: Option<BString>,
    terminal_features: TerminalFeatures,
    verbosity: usize,
    config_quiet: bool,
    arguments_index: usize,
}

impl StartupOptions {
    fn parse(args: &[&CStr], flags: ClientFlags, config_files: Vec<BString>) -> Result<Self, StartupExit> {
        let mut options = Self {
            flags,
            shell_command: None,
            config_files,
            socket_label: None,
            socket_path: None,
            terminal_features: TerminalFeatures::empty(),
            verbosity: 0,
            config_quiet: true,
            arguments_index: 0,
        };
        let mut getopt = GetOpt::new(args, b"2c:CDdf:hlL:NqS:T:uUvV");
        while let Some((option, argument)) = getopt.next_opt() {
            let value = || CStr::to_bytes(argument.expect("required option value"));
            match option {
                b'2' => tty_parse_features(b"256", b":,", &mut options.terminal_features, None),
                b'c' => options.shell_command = Some(value().into()),
                b'C' => {
                    if options
                        .flags
                        .contains(ClientFlags::CONTROL)
                    {
                        options.flags |= ClientFlags::CONTROL_CONTROL;
                    } else {
                        options.flags |= ClientFlags::CONTROL;
                    }
                }
                b'D' => options.flags |= ClientFlags::NO_FORK,
                b'f' => {
                    if options.config_quiet {
                        Vec::clear(&mut options.config_files);
                        options.config_quiet = false;
                    }
                    Vec::push(&mut options.config_files, value().into());
                }
                b'h' => return Err(StartupExit::Usage(0)),
                b'l' => options.flags |= ClientFlags::LOGIN,
                b'L' => options.socket_label = Some(value().into()),
                b'N' => options.flags |= ClientFlags::NO_START_SERVER,
                b'q' => {}
                b'S' => options.socket_path = Some(value().into()),
                b'T' => tty_parse_features(value(), b":,", &mut options.terminal_features, None),
                b'u' => options.flags |= ClientFlags::UTF8,
                b'v' => options.verbosity += 1,
                b'V' => return Err(StartupExit::Version),
                _ => return Err(StartupExit::Usage(1)),
            }
        }
        options.arguments_index = getopt.optind();
        let command_count = args.len() - options.arguments_index;
        let command_conflicts_with_shell = Option::is_some(&options.shell_command) && command_count != 0;
        let command_conflicts_with_no_fork = options
            .flags
            .contains(ClientFlags::NO_FORK)
            && command_count != 0;
        if command_conflicts_with_shell || command_conflicts_with_no_fork {
            return Err(StartupExit::Usage(1));
        }
        Ok(options)
    }
}

fn select_socket_path(
    explicit_path: Option<BString>,
    label: Option<&[u8]>,
    tmux: Option<&[u8]>,
    user_id: u32,
    home: Option<&[u8]>,
    environment: &Environment,
) -> Result<SocketPathSelection, SocketPathError> {
    if let Some(path) = explicit_path {
        return Ok(SocketPathSelection {
            path,
            is_default: false,
        });
    }
    if label.is_none()
        && let Some(tmux) = tmux
        && !tmux.is_empty()
        && tmux.first() != Some(&b',')
    {
        let end = match tmux.find_byte(b',') {
            Some(end) => end,
            None => tmux.len(),
        };
        return Ok(SocketPathSelection {
            path: tmux[..end].into(),
            is_default: false,
        });
    }
    Ok(SocketPathSelection {
        path: make_label(label, user_id, home, environment)?,
        is_default: true,
    })
}

fn environment_uses_utf8() -> bool {
    if std::env::var_os("TMUX").is_some() {
        return true;
    }
    let locale = ["LC_ALL", "LC_CTYPE", "LANG"]
        .into_iter()
        .find_map(|name| std::env::var_os(name).filter(|value| !value.is_empty()));
    let Some(locale) = locale else {
        return false;
    };
    let locale = locale.as_bytes();
    locale
        .windows(5)
        .any(|part| part.eq_ignore_ascii_case(b"UTF-8"))
        || locale
            .windows(4)
            .any(|part| part.eq_ignore_ascii_case(b"UTF8"))
}

unsafe fn main_0(mut argc: i32, mut argv: *mut *mut ::core::ffi::c_char) -> i32 {
    let mut locale_name: *const ::core::ffi::c_char;
    if setlocale(LC_CTYPE, b"en_US.UTF-8\0".as_ptr() as *const ::core::ffi::c_char).is_null()
        && setlocale(LC_CTYPE, b"C.UTF-8\0".as_ptr() as *const ::core::ffi::c_char).is_null()
    {
        if setlocale(LC_CTYPE, b"\0".as_ptr() as *const ::core::ffi::c_char).is_null() {
            exit_error(1, b"invalid LC_ALL, LC_CTYPE or LANG", None, None);
        }
        locale_name = nl_langinfo(LanginfoItem::CODESET.0 as nl_item);
        if strcasecmp(locale_name, b"UTF-8\0".as_ptr() as *const ::core::ffi::c_char) != 0
            && strcasecmp(locale_name, b"UTF8\0".as_ptr() as *const ::core::ffi::c_char) != 0
        {
            exit_error(1, b"need UTF-8 locale (LC_CTYPE) but have ", Some(c_bytes!(locale_name)), None);
        }
    }
    setlocale(LC_TIME, b"\0".as_ptr() as *const ::core::ffi::c_char);
    tzset();

    let core = CoreOwner::new();
    let core_handle = core.handle();
    let state = core_handle.state();
    let mut flags = ClientFlags::empty();
    if **argv as i32 == '-' as i32 {
        flags.insert(ClientFlags::LOGIN);
    }
    let home = find_home_for_core(core_handle);
    let config_files = {
        let mut environment = state
            .global_environment()
            .borrow_mut();
        for (name, value) in std::env::vars_os() {
            let mut variable = name.into_vec();
            variable.push(b'=');
            variable.extend_from_slice(&value.into_vec());
            environment.put(&variable, false);
        }
        if let Some(cwd) = find_cwd() {
            environment.set(b"PWD", cwd, false);
        }
        expand_paths(
            TMUX_CONF,
            home.as_ref()
                .map(|value| &value[..]),
            &mut environment,
            false,
        )
    };
    let args: Vec<&CStr> = (0..argc as usize)
        .map(|index| CStr::from_ptr(*argv.add(index)))
        .collect();
    let options = match StartupOptions::parse(&args, flags, config_files) {
        Ok(options) => options,
        Err(StartupExit::Usage(status)) => {
            print_usage(status);
            return status;
        }
        Err(StartupExit::Version) => {
            write_stdout(&[b"tmux ", c_bytes!(getversion()), b"\n"]);
            return 0;
        }
    };
    for _ in 0..options.verbosity {
        log_add_level();
    }
    state.with_config_state(|state| {
        state.replace_files(options.config_files);
        state.set_quiet(options.config_quiet);
    });
    flags = options.flags;
    argc -= options.arguments_index as i32;
    argv = argv.add(options.arguments_index);
    if 0 as i32 != 0 as i32 {
        exit_error(1, b"pledge", None, Some(c_bytes!(strerror(*__errno_location()))));
    }
    if environment_uses_utf8() {
        flags.insert(ClientFlags::UTF8);
    }
    for option in OPTIONS_TABLE {
        if option
            .scope
            .contains(OptionScope::SERVER)
        {
            let prepared = option.default_command();
            let mut options = state
                .global_options()
                .borrow_mut();
            options.set_default_prepared(option, prepared);
        }
        if option
            .scope
            .contains(OptionScope::SESSION)
        {
            let prepared = option.default_command();
            let mut options = state
                .global_session_options()
                .borrow_mut();
            options.set_default_prepared(option, prepared);
        }
        if option
            .scope
            .contains(OptionScope::WINDOW)
        {
            let prepared = option.default_command();
            let mut options = state
                .global_window_options()
                .borrow_mut();
            options.set_default_prepared(option, prepared);
        }
    }
    let shell = get_shell();
    state
        .global_session_options()
        .borrow_mut()
        .set_string(b"default-shell", &shell, false);
    let editor = match std::env::var_os("VISUAL") {
        Some(editor) => Some(editor),
        None => std::env::var_os("EDITOR"),
    };
    if let Some(editor) = editor {
        let editor = editor.into_vec();
        state
            .global_options()
            .borrow_mut()
            .set_string(b"editor", &editor, false);
        let name = basename(&editor);
        let keys = if name
            .windows(2)
            .any(|part| part == b"vi")
        {
            MODEKEY_VI
        } else {
            MODEKEY_EMACS
        };
        state
            .global_session_options()
            .borrow_mut()
            .set_number(b"status-keys", keys);
        state
            .global_window_options()
            .borrow_mut()
            .set_number(b"mode-keys", keys);
    }

    let tmux = std::env::var_os("TMUX").map(|value| value.into_vec());
    let socket = {
        let environment = state
            .global_environment()
            .borrow();
        select_socket_path(
            options.socket_path,
            options
                .socket_label
                .as_ref()
                .map(|value| &value[..]),
            tmux.as_deref(),
            getuid(),
            home.as_ref()
                .map(|value| &value[..]),
            &environment,
        )
    };
    let socket = match socket {
        Ok(socket) => socket,
        Err(SocketPathError(message)) => {
            write_stderr(&[&message, b"\n"]);
            return 1;
        }
    };
    if socket.is_default {
        flags.insert(ClientFlags::DEFAULT_SOCKET);
    }
    state.set_socket_path(socket.path);
    client_main(core, argc, argv, options.shell_command, flags, options.terminal_features)
}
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

    fn parse_options(arguments: &[&[u8]], defaults: Vec<BString>) -> StartupOptions {
        let arguments = arguments
            .iter()
            .map(|argument| CString::new(*argument).unwrap())
            .collect::<Vec<_>>();
        let arguments = arguments
            .iter()
            .map(CString::as_c_str)
            .collect::<Vec<_>>();
        StartupOptions::parse(&arguments, ClientFlags::empty(), defaults).unwrap()
    }

    #[test]
    fn startup_options_own_every_command_line_value() {
        let options = parse_options(
            &[
                b"tmux",
                b"-2",
                b"-C",
                b"-C",
                b"-D",
                b"-f",
                b"one",
                b"-f",
                b"two",
                b"-l",
                b"-L",
                b"label",
                b"-N",
                b"-S",
                b"socket",
                b"-T",
                b"clipboard",
                b"-u",
                b"-vv",
            ],
            vec![
                b"default"
                    .as_slice()
                    .into(),
            ],
        );

        assert!(
            options
                .flags
                .contains(ClientFlags::CONTROL_CONTROL)
        );
        assert!(
            options
                .flags
                .contains(ClientFlags::LOGIN | ClientFlags::NO_FORK)
        );
        assert!(
            options
                .flags
                .contains(ClientFlags::NO_START_SERVER | ClientFlags::UTF8)
        );
        assert_eq!(options.config_files, [BString::from("one"), BString::from("two")]);
        assert_eq!(options.socket_label, Some(BString::from("label")));
        assert_eq!(options.socket_path, Some(BString::from("socket")));
        assert_eq!(options.verbosity, 2);
        assert!(!options.config_quiet);
        assert_eq!(options.arguments_index, 19);
    }

    #[test]
    fn explicit_socket_precedes_label_and_inherited_socket() {
        let environment = Environment::default();
        let selected = select_socket_path(
            Some(
                b"explicit"
                    .as_slice()
                    .into(),
            ),
            Some(b"label"),
            Some(b"inherited,1,2"),
            1,
            None,
            &environment,
        )
        .unwrap();
        assert_eq!(selected.path, BString::from("explicit"));
        assert!(!selected.is_default);

        let inherited = select_socket_path(None, None, Some(b"inherited,1,2"), 1, None, &environment).unwrap();
        assert_eq!(inherited.path, BString::from("inherited"));
        assert!(!inherited.is_default);
    }

    #[test]
    fn shell_byte_helpers_keep_c_string_boundaries() {
        assert_eq!(shell_argv0_name(b""), b"");
        assert_eq!(shell_argv0_name(b"/bin/sh"), b"sh");
        assert_eq!(shell_argv0_name(b"/bin/"), b"/bin/");
        assert_eq!(shell_argv0_name(b"/bin/\xff"), b"\xff");
        assert_eq!(shell_argv0_name(b"/bin/sh\0ignored"), b"sh");
        assert_eq!(&shell_argv0(b"/bin/sh", false)[..], b"sh");
        assert_eq!(&shell_argv0(b"/bin/sh\0ignored", true)[..], b"-sh");
    }

    #[test]
    fn name_helpers_keep_byte_semantics() {
        assert!(check_name(b""));
        assert!(check_name(b"caf\xc3\xa9"));
        assert!(check_name(b"ok\0\xff"));
        assert!(!check_name(b"bad\xff"));
        assert!(!check_name(b"line\n"));

        assert_eq!(&clean_name(b"", false).unwrap()[..], b"");
        assert_eq!(&clean_name(b"plain", false).unwrap()[..], b"plain");
        assert_eq!(&clean_name(b"#(cmd)", true).unwrap()[..], b"_(cmd)");
        assert_eq!(&clean_name(b"ok\0ignored", false).unwrap()[..], b"ok");
        assert_eq!(clean_name(b"bad\xff", false), None);
    }

    #[test]
    fn shell_check_and_directory_copies_cover_byte_inputs() {
        let _core = crate::app::core::test_core();
        assert!(!checkshell(b""));
        assert!(!checkshell(b"bin/sh"));
        assert!(!checkshell(b"/definitely/missing/\xff"));
        assert_eq!(checkshell(b"/bin/sh\0ignored"), checkshell(b"/bin/sh"));

        assert!(find_cwd().is_none_or(|cwd| !cwd.contains(&0)));
        assert!(unsafe { find_home() }.is_none_or(|home| !home.contains(&0)));
    }
}
