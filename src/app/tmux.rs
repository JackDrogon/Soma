use bstr::{BString, ByteSlice};
use rustix::fs::{Access, OFlags, access, fcntl_getfl, fcntl_setfl};
use rustix::time::{ClockId, DynamicClockId, clock_gettime_dynamic};
use std::ffi::{CStr, CString, OsStr};
use std::fs::{self, DirBuilder};
use std::os::fd::BorrowedFd;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::Path;
use std::time::Duration;

use crate::app::client::client_main;
use crate::app::core::CoreOwner;
use crate::app::log::{LogBytes, log_add_level};
use crate::app::server_client::ClientFlags;
use crate::environment::Environment;
use crate::error::{Message, ServerError};
use crate::platform::account;
use crate::platform::bytes::{ByteWriter, build_c_string, c_string_bytes};
use crate::platform::compat::getprogname::getprogname;
use crate::platform::time::TimeLocale;
use crate::platform::{write_stderr, write_stdout};
use crate::terminal::tty_features::{TerminalFeatures, tty_parse_features};
use crate::terminal::utf8::Utf8State;

use crate::platform::compat::getopt_long::GetOpt;

use crate::config::options::{OPTIONS_TABLE, OptionScope};
use crate::platform::compat::vis::VisFlags;
const TMUX_SOCK: &[u8] = b"$TMUX_TMPDIR:/tmp/";
const TMUX_SOCK_PERM: u32 = 0o7;
const TMUX_CONF: &[u8] = b"/etc/tmux.conf:~/.tmux.conf:$XDG_CONFIG_HOME/tmux/tmux.conf:~/.config/tmux/tmux.conf";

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

fn get_shell() -> BString {
    if let Some(shell) = std::env::var_os("SHELL") {
        let shell = shell.into_vec();
        if checkshell(&shell) {
            return shell.into();
        }
    }

    if let Some(shell) = account::user_shell(rustix::process::getuid())
        && checkshell(&shell)
    {
        return shell;
    }
    b"/bin/sh"
        .as_slice()
        .into()
}
/// Whether `shell` is an executable absolute path other than this program.
pub(crate) fn checkshell(shell: &[u8]) -> bool {
    let shell = c_string_bytes(shell);
    let path = Path::new(OsStr::from_bytes(shell));
    shell.starts_with(b"/") && !areshell(shell) && access(path, Access::EXEC_OK).is_ok()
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

struct SocketPathSelection {
    path: BString,
    is_default: bool,
}

fn built_bytes(build: impl FnOnce(&mut ByteWriter)) -> BString {
    build_c_string(build)
        .into_bytes()
        .into()
}

/// The `strerror` text tmux prints for `error`.
pub(crate) fn error_text(error: &std::io::Error) -> BString {
    // tmux reads errno, so an error without an OS code reads as EINVAL.
    let fallback = std::io::Error::from(rustix::io::Errno::INVAL);
    let error = if error
        .raw_os_error()
        .is_some()
    {
        error
    } else {
        &fallback
    };
    built_bytes(|message| message.os_error(error))
}

fn make_label(
    label: Option<&[u8]>,
    user_id: u32,
    home: Option<&[u8]>,
    environment: &Environment,
) -> crate::error::Result<BString> {
    let mut paths = expand_paths(TMUX_SOCK, home, environment, true);
    if paths.is_empty() {
        return Err(ServerError::SocketPathUnavailable.into());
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
        return Err(ServerError::SocketDirectoryCreate {
            path: base,
            source: error,
        }
        .into());
    }
    let metadata = fs::symlink_metadata(base_path).map_err(|source| ServerError::SocketDirectoryRead {
        path: base.clone(),
        source,
    })?;
    if !metadata
        .file_type()
        .is_dir()
    {
        return Err(ServerError::SocketPathNotDirectory {
            path: base,
        }
        .into());
    }
    if metadata.uid() != user_id || metadata.mode() & TMUX_SOCK_PERM != 0 {
        return Err(ServerError::SocketDirectoryPermissions {
            path: base,
        }
        .into());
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
/// Changes only nonblocking status, retaining tmux's best-effort handling of fcntl failures.
pub(crate) fn set_blocking(fd: BorrowedFd<'_>, blocking: bool) {
    let Ok(mut mode) = fcntl_getfl(fd) else { return };
    mode.set(OFlags::NONBLOCK, !blocking);
    let _ = fcntl_setfl(fd, mode);
}
pub fn get_timer() -> u64 {
    let ts = match clock_gettime_dynamic(DynamicClockId::Known(ClockId::Monotonic)) {
        Ok(ts) => ts,
        Err(_) => match clock_gettime_dynamic(DynamicClockId::Known(ClockId::Realtime)) {
            Ok(ts) => ts,
            Err(_) => return 0,
        },
    };
    let elapsed = Duration::try_from(ts).expect("timer clock is before its epoch");
    elapsed.as_millis() as u64
}
/// Cleans a valid name and blocks format commands in untrusted input.
pub(crate) fn clean_name(utf8: &Utf8State, name: &[u8], untrusted: bool) -> Option<BString> {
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
    Some(BString::from(utf8.strvis(&copy, VisFlags::OCTAL | VisFlags::CSTYLE | VisFlags::TAB | VisFlags::NL)))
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

pub fn getversion() -> &'static [u8] {
    b"next-3.9"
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
) -> crate::error::Result<SocketPathSelection> {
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

fn start(arguments: &[&CStr]) -> i32 {
    let user_id = rustix::process::getuid().as_raw();

    let core = CoreOwner::new(TimeLocale::from_environment());
    let state = &*core;
    let mut flags = ClientFlags::empty();
    if arguments[0]
        .to_bytes()
        .starts_with(b"-")
    {
        flags.insert(ClientFlags::LOGIN);
    }
    let home = state.home();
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
            &environment,
            false,
        )
    };
    let options = match StartupOptions::parse(arguments, flags, config_files) {
        Ok(options) => options,
        Err(StartupExit::Usage(status)) => {
            print_usage(status);
            return status;
        }
        Err(StartupExit::Version) => {
            write_stdout(&[b"tmux ", getversion(), b"\n"]);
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
    let command_arguments = &arguments[options.arguments_index..];
    if environment_uses_utf8() {
        flags.insert(ClientFlags::UTF8);
    }
    for option in OPTIONS_TABLE {
        if option
            .scope
            .contains(OptionScope::SERVER)
        {
            let prepared = option.default_command(state);
            let mut options = state
                .global_options()
                .borrow_mut();
            options.set_default_prepared(state, option, prepared);
        }
        if option
            .scope
            .contains(OptionScope::SESSION)
        {
            let prepared = option.default_command(state);
            let mut options = state
                .global_session_options()
                .borrow_mut();
            options.set_default_prepared(state, option, prepared);
        }
        if option
            .scope
            .contains(OptionScope::WINDOW)
        {
            let prepared = option.default_command(state);
            let mut options = state
                .global_window_options()
                .borrow_mut();
            options.set_default_prepared(state, option, prepared);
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
            crate::terminal::screen::ModeKeys::Vi
        } else {
            crate::terminal::screen::ModeKeys::Emacs
        };
        state
            .global_session_options()
            .borrow_mut()
            .set_number(b"status-keys", keys as i64);
        state
            .global_window_options()
            .borrow_mut()
            .set_number(b"mode-keys", keys as i64);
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
            user_id,
            home.as_ref()
                .map(|value| &value[..]),
            &environment,
        )
    };
    let socket = match socket {
        Ok(socket) => socket,
        Err(error) => {
            write_stderr(&[&error.message(), b"\n"]);
            return 1;
        }
    };
    if socket.is_default {
        flags.insert(ClientFlags::DEFAULT_SOCKET);
    }
    state.set_socket_path(socket.path);
    client_main(core, command_arguments, options.shell_command, flags, options.terminal_features)
}
pub fn main() {
    let arguments: Vec<CString> = std::env::args_os()
        .map(|argument| CString::new(argument.into_vec()).expect("process argument contains NUL"))
        .collect();
    let arguments: Vec<&CStr> = arguments
        .iter()
        .map(CString::as_c_str)
        .collect();
    std::process::exit(start(&arguments))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;

    mod descriptor_flags {
        use super::*;
        use rustix::io::fcntl_getfd;
        use std::os::fd::AsFd;

        /// Given a pipe, when blocking is toggled repeatedly, then other status and descriptor flags survive.
        #[test]
        fn blocking_changes_only_nonblocking_status() {
            // Given
            let (reader, _writer) = rustix::pipe::pipe().unwrap();
            let original = fcntl_getfl(&reader).unwrap();
            let descriptor_flags = fcntl_getfd(&reader).unwrap();
            // When / Then
            for blocking in [false, false, true, true] {
                set_blocking(reader.as_fd(), blocking);
                let actual = fcntl_getfl(&reader).unwrap();
                assert_eq!(actual & !OFlags::NONBLOCK, original, "unrelated status flags");
                assert_eq!(!actual.contains(OFlags::NONBLOCK), blocking, "blocking mode");
                assert_eq!(fcntl_getfd(&reader).unwrap(), descriptor_flags, "inheritance flags");
            }
        }
    }

    mod error_messages {
        use super::*;

        /// Given a socket directory with public permissions, when selected, then its raw path is reported.
        #[test]
        fn unsafe_permissions_report_path() {
            let root = crate::app::test_support::new_run_root("socket-permissions")
                .canonicalize()
                .unwrap();
            let user_id = rustix::process::getuid().as_raw();
            let base = root.join(format!("tmux-{user_id}"));
            fs::create_dir(&base).unwrap();
            fs::set_permissions(&base, std::os::unix::fs::PermissionsExt::from_mode(0o707)).unwrap();
            let mut environment = Environment::default();
            environment.set(
                b"TMUX_TMPDIR",
                root.as_os_str()
                    .as_bytes(),
                false,
            );
            let error = make_label(None, user_id, None, &environment).unwrap_err();
            let mut expected = b"directory ".to_vec();
            expected.extend_from_slice(
                base.as_os_str()
                    .as_bytes(),
            );
            expected.extend_from_slice(b" has unsafe permissions");
            assert_eq!(error.message(), expected);
            fs::remove_dir_all(root).unwrap();
        }

        /// Given OS and non-OS errors, when formatted, then glibc's wording is kept and non-OS errors read as EINVAL.
        #[test]
        fn errors_keep_libc_wording() {
            // Given
            let cases: &[(std::io::Error, &[u8])] = &[
                (std::io::Error::from(rustix::io::Errno::LOOP), b"Too many levels of symbolic links"),
                (std::io::Error::from(rustix::io::Errno::NOENT), b"No such file or directory"),
                (std::io::Error::other("not an OS error"), b"Invalid argument"),
            ];
            for (error, expected) in cases {
                // When
                let message = error_text(error);
                // Then
                assert_eq!(&message[..], *expected, "{error}");
            }
        }
    }

    mod clock {
        use super::*;

        /// Given Linux's monotonic clock, when the timer is sampled, then it reports milliseconds of that clock.
        #[test]
        fn timer_uses_monotonic_milliseconds() {
            // Given
            let before = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
            // When
            let sampled = get_timer();
            let after = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
            // Then
            let lower = Duration::try_from(before)
                .unwrap()
                .as_millis() as u64;
            let upper = Duration::try_from(after)
                .unwrap()
                .as_millis() as u64;
            assert!((lower..=upper).contains(&sampled), "timer {sampled} outside {lower}..={upper}");
        }
    }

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
        let core = crate::app::core::test_support::test_core();
        assert!(check_name(b""));
        assert!(check_name(b"caf\xc3\xa9"));
        assert!(check_name(b"ok\0\xff"));
        assert!(!check_name(b"bad\xff"));
        assert!(!check_name(b"line\n"));

        assert_eq!(&clean_name(core.utf8(), b"", false).unwrap()[..], b"");
        assert_eq!(&clean_name(core.utf8(), b"plain", false).unwrap()[..], b"plain");
        assert_eq!(&clean_name(core.utf8(), b"#(cmd)", true).unwrap()[..], b"_(cmd)");
        assert_eq!(&clean_name(core.utf8(), b"ok\0ignored", false).unwrap()[..], b"ok");
        assert_eq!(clean_name(core.utf8(), b"bad\xff", false), None);
    }

    /// Given UTF-8 names, cleaning preserves four-byte characters while blocking untrusted commands.
    #[test]
    fn clean_name_keeps_four_byte_characters() {
        // Given
        let ctype = crate::terminal::utf8::tests::utf8_fixture();

        // When / Then
        assert_eq!(clean_name(ctype.utf8(), "w😀".as_bytes(), false), Some(BString::from("w😀")));
        assert_eq!(clean_name(ctype.utf8(), "#(😀)".as_bytes(), true), Some(BString::from("_(😀)")));
    }

    #[test]
    fn shell_check_and_directory_copies_cover_byte_inputs() {
        let core = crate::app::core::test_support::test_core();
        assert!(!checkshell(b""));
        assert!(!checkshell(b"bin/sh"));
        assert!(!checkshell(b"/definitely/missing/\xff"));
        assert_eq!(checkshell(b"/bin/sh\0ignored"), checkshell(b"/bin/sh"));

        assert!(find_cwd().is_none_or(|cwd| !cwd.contains(&0)));
        assert!(
            core.home()
                .is_none_or(|home| !home.contains(&0))
        );
    }

    mod home_directory {
        /// Given a resolved home, when a returned copy changes, then later reads keep the cached bytes.
        #[test]
        fn returned_home_copies_do_not_change_the_cache() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let expected = core.home();

            // When
            if let Some(mut home) = core.home() {
                home.clear();
                home.extend_from_slice(b"different-\xff");
            }

            // Then
            assert_eq!(core.home(), expected);
        }
    }
}
