//! Process startup composition, option/socket selection and entry helpers from tmux `tmux.c`.

use std::ffi::OsStr;
use std::fs::{self, DirBuilder};
use std::io::ErrorKind;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::Path;
use std::{env, process as std_process, result};

use bstr::{BString, ByteSlice};
use rustix::process;
use soma_client::client_flags::ClientFlags;
use soma_command::parser;
use soma_config::option_choices::ModeKeys;
use soma_config::options::schema::OptionScope;
use soma_config::options::table::OPTIONS_TABLE;
use soma_environ::environment::Environment;
use soma_error::error::sink_bytes::built_bytes;
use soma_error::error::{Message, Result, ServerError};
use soma_handlers::table;
use soma_log::log_bytes::LogBytes;
use soma_log::logger::log_add_level;
use soma_platform::get_opt::GetOpt;
use soma_platform::os_error::error_text;
use soma_platform::process_name::getprogname;
use soma_platform::shell::{basename, get_shell};
use soma_platform::stdio::{write_stderr, write_stdout};
use soma_server::event_dispatch;
use soma_time::time_locale::TimeLocale;
use soma_tty::features::{TerminalFeatures, tty_parse_features};
use soma_version::version::getversion;

use crate::core::CoreState;
use crate::core_owner::CoreOwner;
use crate::role::client::client_role::client_main;
const TMUX_SOCK: &[u8] = b"$TMUX_TMPDIR:/tmp/";
const TMUX_SOCK_PERM: u32 = 0o7;
const TMUX_CONF: &[u8] = b"/etc/tmux.conf:~/.tmux.conf:$XDG_CONFIG_HOME/tmux/tmux.conf:~/.config/tmux/tmux.conf";

/// An early CLI result from tmux `main()`, before defaults, socket selection or role startup.
/// Carries the usage exit status or requests version output; printing remains the caller's job.
#[derive(Debug)]
enum StartupExit {
    Usage(i32),
    Version,
}

/// Owned startup choices from tmux `main()`'s option scan, ready for one root/role handoff.
/// Keeps raw command-line bytes and ordered config files; `arguments_index` separates startup
/// switches from command operands, which cannot accompany `-c` or `-D`.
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
    /// Port of `main()`'s getopt and conflict checks; `args[0]` is the process name.
    /// Copies option values, promotes repeated `-C` to `-CC`, and replaces default config files
    /// on the first `-f`. Returns usage/version requests or usage failure for invalid options and
    /// operands conflicting with `-c`/`-D`; getopt may print its own option diagnostic first.
    fn parse(
        args: &[&[u8]],
        flags: ClientFlags,
        config_files: Vec<BString>,
    ) -> result::Result<Self, StartupExit> {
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
            let value = || argument.expect("required option value");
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

/// Port of `usage()`: writes the CLI synopsis to stdout for success, otherwise stderr.
/// Does not exit; the startup caller returns the requested status after printing.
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

/// An owned socket path and the origin needed for tmux's `CLIENT_DEFAULTSOCKET` flag.
/// The flag marks label-based paths, including `-L`, not explicit `-S` or inherited `TMUX` paths.
struct SocketPathSelection {
    path: BString,
    is_default: bool,
}

/// Port of `expand_path()`: expands only a leading `~/` or `$NAME` prefix up to the first slash.
/// Missing home or variable yields `None`; cleared variables become `(null)`, and other bytes stay literal.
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

/// Port of `expand_paths()`: expands a colon-separated list and keeps the first occurrence of each path.
/// Optional canonicalization performs filesystem I/O; failed expansions, resolution errors and duplicates
/// are debug-logged and skipped while surviving raw-byte paths retain input order.
fn expand_paths(
    list: &[u8],
    home: Option<&[u8]>,
    environment: &Environment,
    canonicalize: bool,
) -> Vec<BString> {
    let mut paths = Vec::new();
    for candidate in list.split(|byte| *byte == b':') {
        let Some(expanded) = expand_path(candidate, home, environment) else {
            soma_log::log_debug!("expand_paths: invalid path: {}", LogBytes::new(candidate));
            continue;
        };
        let path = if canonicalize {
            let path = Path::new(OsStr::from_bytes(&expanded));
            let resolved = match fs::canonicalize(path) {
                Ok(resolved) => resolved,
                Err(error) => {
                    soma_log::log_debug!(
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
            soma_log::log_debug!("expand_paths: duplicate path: {}", LogBytes::new(&path));
        } else {
            paths.push(path);
        }
    }
    paths
}

/// Port of `make_label()`: validates and resolves the first nonempty socket base, then appends a label or `default`.
/// Creates the per-user directory with mode 0700, then rejects non-directories, a different owner
/// or other-user permissions. Path expansion, directory creation/read and validation failures return
/// the corresponding socket error with raw path bytes; no socket is opened here.
/// # Errors
/// Returns the first socket base resolution or per-user directory validation failure.
fn make_label(
    label: Option<&[u8]>,
    user_id: u32,
    home: Option<&[u8]>,
    environment: &Environment,
) -> Result<BString> {
    // Step 1: reject unsafe raw bases before canonicalization can hide their spelling.
    let paths = expand_paths(TMUX_SOCK, home, environment, false);
    let Some(path) = paths
        .into_iter()
        .find(|path| !path.is_empty())
    else {
        return Err(ServerError::SocketPathUnavailable.into());
    };
    // Validate before normalization: resolving first would hide relative paths and parent traversal.
    if !path.starts_with(b"/") {
        return Err(ServerError::SocketDirectoryRelative {
            path,
        }
        .into());
    }
    if path
        .split(|byte| *byte == b'/')
        .any(|component| component == b"..")
    {
        return Err(ServerError::SocketDirectoryParentTraversal {
            path,
        }
        .into());
    }
    let resolved = fs::canonicalize(Path::new(OsStr::from_bytes(&path))).map_err(|source| {
        ServerError::SocketDirectoryResolve {
            path,
            source,
        }
    })?;
    let base = built_bytes(|message| {
        message.bytes(
            resolved
                .as_os_str()
                .as_bytes(),
        );
        message.bytes(b"/tmux-");
        message.write_fmt(format_args!("{user_id}"));
    });
    // Step 2: create and validate the per-user directory before appending an unchecked label.
    prepare_socket_directory(&base, user_id)?;

    // Step 3: preserve the label bytes; no socket is opened during path selection.
    Ok(built_bytes(|path| {
        path.bytes(&base);
        path.bytes(b"/");
        path.bytes(match label {
            Some(label) => label,
            None => b"default",
        });
    }))
}

/// Port of `make_label()`'s per-user directory checks, in mkdir/lstat/ownership order.
///
/// # Errors
/// Preserves raw directory bytes and the first create, read or validation failure.
fn prepare_socket_directory(base: &[u8], user_id: u32) -> Result<()> {
    let base_path = Path::new(OsStr::from_bytes(base));
    if let Err(error) = DirBuilder::new()
        .mode(0o700)
        .create(base_path)
        && error.kind() != ErrorKind::AlreadyExists
    {
        return Err(ServerError::SocketDirectoryCreate {
            path: base.into(),
            source: error,
        }
        .into());
    }
    let metadata = fs::symlink_metadata(base_path).map_err(|source| ServerError::SocketDirectoryRead {
        path: base.into(),
        source,
    })?;
    if !metadata
        .file_type()
        .is_dir()
    {
        return Err(ServerError::SocketPathNotDirectory {
            path: base.into(),
        }
        .into());
    }
    if metadata.uid() != user_id || metadata.mode() & TMUX_SOCK_PERM != 0 {
        return Err(ServerError::SocketDirectoryPermissions {
            path: base.into(),
        }
        .into());
    }

    Ok(())
}
/// Port of `find_cwd()`: owns the current directory bytes, preferring `PWD` to retain symbolic links
/// only when both paths resolve to the same directory. Failed or oversized resolution keeps the
/// actual directory; failure to read it, or an actual path of at least 4096 bytes, returns `None`.
pub(crate) fn find_cwd() -> Option<BString> {
    let cwd = env::current_dir().ok()?;
    let cwd_bytes = cwd
        .as_os_str()
        .as_bytes();
    if cwd_bytes.len() >= 4096 {
        return None;
    }
    let fallback = BString::from(cwd_bytes.to_vec());

    let Some(pwd) = env::var_os("PWD").filter(|pwd| !pwd.is_empty()) else {
        return Some(fallback);
    };
    let (Ok(resolved_pwd), Ok(resolved_cwd)) = (fs::canonicalize(&pwd), fs::canonicalize(&cwd)) else {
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

/// Port of `main()`'s socket selection: `-S` wins, then `TMUX` only without `-L`, then a label path.
/// An empty or comma-prefixed `TMUX` is ignored; otherwise only bytes before its first comma are used.
/// Explicit/inherited paths need no directory I/O here; label selection propagates `make_label()` errors.
fn select_socket_path(
    explicit_path: Option<BString>,
    label: Option<&[u8]>,
    tmux: Option<&[u8]>,
    user_id: u32,
    home: Option<&[u8]>,
    environment: &Environment,
) -> Result<SocketPathSelection> {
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

/// Port of `main()`'s terminal encoding inference, independent of the process time locale.
/// Any present `TMUX` implies UTF-8; otherwise the first nonempty LC_ALL, LC_CTYPE or LANG must
/// contain case-insensitive `UTF-8` or `UTF8`. Does not change the environment.
fn environment_uses_utf8() -> bool {
    if env::var_os("TMUX").is_some() {
        return true;
    }
    let locale = ["LC_ALL", "LC_CTYPE", "LANG"]
        .into_iter()
        .find_map(|name| env::var_os(name).filter(|value| !value.is_empty()));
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

/// Port of `main()`'s startup sequence; `arguments` must include the process name.
/// Snapshots environment/config paths before parsing, then installs defaults and chooses the socket
/// before handing the owned root to `client_main()`. Early CLI requests print and return their status;
/// socket failure prints its diagnostic and returns 1, otherwise the client role supplies the status.
/// # Panics
/// `arguments` must contain the process name at index zero.
fn start(arguments: &[&[u8]]) -> i32 {
    // Step 1: capture environment and defaults even when parsing will exit early.
    let user_id = process::getuid().as_raw();

    let core = CoreOwner::new(TimeLocale::from_environment(), &table::EXECUTOR, &event_dispatch::SINKS);
    let state = &*core;
    let mut flags = ClientFlags::empty();
    if arguments[0].starts_with(b"-") {
        flags.insert(ClientFlags::LOGIN);
    }
    // Capture environment and default config paths before even usage/version exits, as upstream does.
    let home = state
        .client_borrow()
        .home()
        .get();
    let config_files = capture_startup_environment(
        state,
        home.as_ref()
            .map(|value| &value[..]),
    );

    // Step 2: resolve CLI exits before installing runtime option defaults.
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
    let config = state
        .client_borrow()
        .config();
    config.replace_files(options.config_files);
    config.set_quiet(options.config_quiet);
    flags = options.flags;
    let command_arguments = &arguments[options.arguments_index..];
    if environment_uses_utf8() {
        flags.insert(ClientFlags::UTF8);
    }

    // Step 3: table defaults precede environment overrides and socket selection.
    initialize_environment_options(state);

    // Step 4: release the environment borrow before moving the root into role startup.
    let tmux = env::var_os("TMUX").map(|value| value.into_vec());
    let socket = {
        let globals = state
            .mux_borrow()
            .globals();
        let environment = globals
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

/// Port of `main()`'s environment snapshot and config-path expansion, before any CLI early exit.
/// Stores logical PWD when usable and releases the environment guard before returning owned paths.
fn capture_startup_environment(state: &CoreState, home: Option<&[u8]>) -> Vec<BString> {
    let globals = state
        .mux_borrow()
        .globals();
    let mut environment = globals
        .global_environment()
        .borrow_mut();
    for (name, value) in env::vars_os() {
        let mut variable = name.into_vec();
        variable.push(b'=');
        variable.extend_from_slice(&value.into_vec());
        environment.put(&variable, false);
    }
    if let Some(cwd) = find_cwd() {
        environment.set(b"PWD", cwd, false);
    }
    expand_paths(TMUX_CONF, home, &environment, false)
}

/// Port of `main()`'s default-table, shell and editor setup, before socket selection.
/// Environment overrides run only after every table default has been installed.
fn initialize_environment_options(state: &CoreState) {
    initialize_default_options(state);
    let shell = get_shell();
    let globals = state
        .mux_borrow()
        .globals();
    globals
        .global_session_options()
        .borrow_mut()
        .set_string(b"default-shell", &shell, false);
    let editor = match env::var_os("VISUAL") {
        Some(editor) => Some(editor),
        None => env::var_os("EDITOR"),
    };
    if let Some(editor) = editor {
        let editor = editor.into_vec();
        globals
            .global_options()
            .borrow_mut()
            .set_string(b"editor", &editor, false);
        let name = basename(&editor);
        let keys = if name
            .windows(2)
            .any(|part| part == b"vi")
        {
            ModeKeys::Vi
        } else {
            ModeKeys::Emacs
        };
        globals
            .global_session_options()
            .borrow_mut()
            .set_number(b"status-keys", keys as i64);
        globals
            .global_window_options()
            .borrow_mut()
            .set_number(b"mode-keys", keys as i64);
    }
}

/// Port of `main()`'s options-table initialization for a fresh role root.
/// Preserves table order and server/session/window order within each entry. Command defaults are
/// parsed before borrowing their destination store because parsing can read root options itself.
fn initialize_default_options(state: &CoreState) {
    let globals = state
        .mux_borrow()
        .globals();
    for option in OPTIONS_TABLE {
        if option
            .scope
            .contains(OptionScope::SERVER)
        {
            let prepared = parser::entry::parse_default(state.command_borrow(), option);
            let mut options = globals
                .global_options()
                .borrow_mut();
            options.set_default(option, prepared);
        }
        if option
            .scope
            .contains(OptionScope::SESSION)
        {
            let prepared = parser::entry::parse_default(state.command_borrow(), option);
            let mut options = globals
                .global_session_options()
                .borrow_mut();
            options.set_default(option, prepared);
        }
        if option
            .scope
            .contains(OptionScope::WINDOW)
        {
            let prepared = parser::entry::parse_default(state.command_borrow(), option);
            let mut options = globals
                .global_window_options()
                .borrow_mut();
            options.set_default(option, prepared);
        }
    }
    soma_server::option_changes::OptionChanges::new(state.server_borrow()).refresh_emulator_settings();
}

/// Unix process entry for tmux `main()`: retains raw argv bytes through startup and exits with its status.
/// Owned byte vectors outlive every borrowed argument passed to the startup/role flow.
pub fn main() {
    let arguments: Vec<Vec<u8>> = env::args_os()
        .map(|argument| argument.into_vec())
        .collect();
    let arguments: Vec<&[u8]> = arguments
        .iter()
        .map(Vec::as_slice)
        .collect();
    std_process::exit(start(&arguments))
}

#[cfg(test)]
mod tests {
    use super::*;

    mod startup_options {
        use bstr::BString;
        use soma_client::client_flags::ClientFlags;

        use super::StartupOptions;

        fn parse_options(arguments: &[&[u8]], defaults: Vec<BString>) -> StartupOptions {
            StartupOptions::parse(arguments, ClientFlags::empty(), defaults).unwrap()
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
    }

    mod error_messages {
        use super::*;

        #[test]
        fn invalid_socket_bases_fail_without_falling_back() {
            use rustix::process;
            use soma_test_harness::child_run;
            for (path, message) in [
                (b"tmp".as_slice(), b"socket directory tmp is not an absolute path".as_slice()),
                (b"../tmp", b"socket directory ../tmp is not an absolute path"),
                (b"/../tmp", b"socket directory /../tmp contains .."),
                (b"/tmp//..//", b"socket directory /tmp//..// contains .."),
            ] {
                let mut environment = Environment::default();
                environment.set(b"TMUX_TMPDIR", path, false);
                let error = make_label(None, process::getuid().as_raw(), None, &environment).unwrap_err();
                assert_eq!(error.message(), message);
            }
            let root = child_run::new_run_root("socket-missing")
                .canonicalize()
                .unwrap();
            let missing = root.join("missing-\u{00ff}");
            let mut environment = Environment::default();
            environment.set(
                b"TMUX_TMPDIR",
                missing
                    .as_os_str()
                    .as_bytes(),
                false,
            );
            let error = make_label(None, process::getuid().as_raw(), None, &environment).unwrap_err();
            assert_eq!(
                error.message(),
                built_bytes(|message| {
                    message.bytes(b"couldn't resolve socket directory ");
                    message.bytes(
                        missing
                            .as_os_str()
                            .as_bytes(),
                    );
                    message.bytes(b" (No such file or directory)");
                })
            );
            fs::remove_dir_all(root).unwrap();
        }

        #[test]
        fn socket_base_resolves_symlinks_and_allows_non_parent_dots() {
            use std::os::unix::fs as unix_fs;

            use rustix::process;
            use soma_test_harness::child_run;
            let root = child_run::new_run_root("socket-resolve")
                .canonicalize()
                .unwrap();
            let directory = root.join("dir..-\u{00ff}");
            fs::create_dir(&directory).unwrap();
            let link = root.join("link");
            unix_fs::symlink(&directory, &link).unwrap();
            let mut environment = Environment::default();
            let path = link.join(".");
            environment.set(
                b"TMUX_TMPDIR",
                path.as_os_str()
                    .as_bytes(),
                false,
            );
            let user_id = process::getuid().as_raw();
            let selected = make_label(Some(b"label-\xff"), user_id, None, &environment).unwrap();
            assert_eq!(
                selected,
                built_bytes(|message| {
                    message.bytes(
                        directory
                            .as_os_str()
                            .as_bytes(),
                    );
                    write!(message, "/tmux-{user_id}/label-");
                    message.bytes(b"\xff");
                })
            );
            fs::remove_dir_all(root).unwrap();
        }

        /// Given a socket directory with public permissions, when selected, then its raw path is reported.
        #[test]
        fn unsafe_permissions_report_path() {
            use std::os::unix::fs::PermissionsExt;

            use rustix::process;
            use soma_test_harness::child_run;
            let root = child_run::new_run_root("socket-permissions")
                .canonicalize()
                .unwrap();
            let user_id = process::getuid().as_raw();
            let base = root.join(format!("tmux-{user_id}"));
            fs::create_dir(&base).unwrap();
            fs::set_permissions(&base, PermissionsExt::from_mode(0o707)).unwrap();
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
    fn directory_copies_cover_byte_inputs() {
        use crate::core::test_support as test_fixtures;
        let core = test_fixtures::test_core();
        assert!(find_cwd().is_none_or(|cwd| !cwd.contains(&0)));
        let home = core
            .client_borrow()
            .home();
        assert!(
            home.get()
                .is_none_or(|home| !home.contains(&0))
        );
    }

    mod home_directory {
        /// Given a resolved home, when a returned copy changes, then later reads keep the cached bytes.
        #[test]
        fn returned_home_copies_do_not_change_the_cache() {
            use crate::core::test_support as test_fixtures;
            // Given
            let core = test_fixtures::test_core();
            let clients = core.client_borrow();
            let expected = clients
                .home()
                .get();

            // When
            if let Some(mut home) = clients
                .home()
                .get()
            {
                home.clear();
                home.extend_from_slice(b"different-\xff");
            }

            // Then
            assert_eq!(
                clients
                    .home()
                    .get(),
                expected
            );
        }
    }
}
