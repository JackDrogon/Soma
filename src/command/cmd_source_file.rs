use crate::app::core::CoreState;
use crate::app::file::{ClientFileEvent, ClientFiles, write_file_error};
use crate::app::log::LogBytes;
use crate::app::server_client::{
    ClientFlags, server_client_add_ref, server_client_get_cwd, server_client_unref,
};
use crate::command::cmd::{CmdError, Command};
use crate::command::cmd_queue::{QueueItemBatch, QueueItemId};
use crate::command::command_queues::CommandQueues;
use crate::config::cfg::{ConfigLoadFailed, ConfigState, cfg_print_causes_by_id, load_cfg_from_buffer};
use crate::format::format_single_from_target;
use crate::mux::model::ClientKey;
use crate::platform::bytes::{build_c_string_or_fatal, c_string_bytes};
use crate::platform::osdep_linux::{GlobError, glob_matches};
use std::ffi::CStr;

use bstr::{BStr, BString};
use nix::errno::Errno;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

struct SourceFileState {
    item: QueueItemId,
    client: Option<ClientKey>,
    flags: i32,
    after: QueueItemId,
    /// A file failed to load; the client's exit status reports it.
    failed: bool,
    current: usize,
    files: Vec<BString>,
}
pub const CMD_PARSE_QUIET: i32 = 0x1;
pub const CMD_PARSE_PARSEONLY: i32 = 0x2;
pub const CMD_PARSE_VERBOSE: i32 = 0x8;

pub const CMD_SOURCE_FILE_DEPTH_LIMIT: usize = 50;
use crate::command::cmd::{CmdEntryFlags, CmdFlow, CmdResult};
use crate::command::cmd_queue::CommandState;
pub static cmd_source_file_entry: CommandEntry = CommandEntry {
    name: c"source-file",
    alias: Some(c"source"),
    args: ArgumentParseSpec {
        template: c"t:Fnqv",
        lower: 1,
        upper: -1,
        cb: None,
    },
    usage: c"[-Fnqv] [-t target-pane] path ...",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_source_file_exec,
};
fn cmd_source_file_free_data(core: &CoreState, data: SourceFileState) {
    if let Some(client) = data.client {
        server_client_unref(core, client);
    }
}
fn cmd_source_file_complete_cb(
    item: QueueItemId,
    data: SourceFileState,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let core = io.core();
    if let Some(key) = data.client {
        let depth = core.with_registry_mut(|registry| {
            let client = registry
                .client_mut(key)
                .expect("source-file retains its client");
            client.source_file_depth -= 1;
            client.source_file_depth
        });
        crate::log_debug!("cmd_source_file_complete_cb: depth now {depth}");
    } else {
        let depth = core.with_command_state(CommandState::finish_source_file);
        crate::log_debug!("cmd_source_file_complete_cb: depth now {depth}");
    }
    cfg_print_causes_by_id(core, item);
    cmd_source_file_free_data(core, data);
    Ok(CmdFlow::Normal)
}
fn cmd_source_file_complete(core: &CoreState, data: SourceFileState) {
    if !core.with_config_state(ConfigState::is_finished) {
        cmd_source_file_free_data(core, data);
        return;
    }
    if data.failed
        && let Some(key) = data.client
    {
        core.with_registry_mut(|registry| {
            let client = registry
                .client_mut(key)
                .expect("source-file retains its client");
            if client
                .session_key()
                .is_none()
            {
                client.retval = 1;
            }
        });
    }
    let after = data.after;
    let new_item = QueueItemBatch::callback(b"cmd_source_file_complete_cb", move |item, io| {
        cmd_source_file_complete_cb(item, data, io)
    });
    core.command_queues()
        .insert_after(after, new_item);
}
fn cmd_source_file_done(
    core: &CoreState,
    path: &BStr,
    result: Result<&[u8], Errno>,
    mut data: SourceFileState,
) -> usize {
    let item = data.item;
    let target = CommandQueues::new(core)
        .item(item)
        .target();
    if let Err(error) = result {
        CommandQueues::new(core)
            .item(item)
            .error_fmt(|message| write_file_error(message, error, path));
    } else if let Ok(buffer) = result
        && !buffer.is_empty()
    {
        match load_cfg_from_buffer(core, buffer, path, data.client, data.after, &target, data.flags) {
            Err(ConfigLoadFailed) => data.failed = true,
            Ok(Some(last_queued)) => data.after = last_queued,
            Ok(None) => {}
        }
    }
    data.current += 1;
    if data.current
        < data
            .files
            .len()
    {
        let path = data.files[data.current].clone();
        let client = data.client;
        let mut pending = Some(data);
        ClientFiles::new(core).read(
            client,
            &path,
            Some(Box::new(move |core, _client, event| {
                let ClientFileEvent::Done {
                    path,
                    result,
                } = event
                else {
                    return 0;
                };
                cmd_source_file_done(
                    core,
                    path,
                    result,
                    pending
                        .take()
                        .expect("file completion runs once"),
                )
            })),
        );
    } else {
        cmd_source_file_complete(core, data);
        CommandQueues::new(core).continue_item(item);
    };
    0
}
fn cmd_source_file_quote_for_glob(path: &[u8]) -> Vec<u8> {
    let path = c_string_bytes(path);
    let mut quoted = Vec::with_capacity(path.len() * 2);
    for &byte in path {
        if byte.is_ascii() && !byte.is_ascii_alphanumeric() && byte != b'/' {
            quoted.push(b'\\');
        }
        quoted.push(byte);
    }
    quoted
}
fn cmd_source_file_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let mut data = SourceFileState {
        item: ctx.item_id(),
        client: ctx.client_key(),
        flags: 0,
        after: ctx.item_id(),
        failed: false,
        current: 0,
        files: Vec::new(),
    };
    let client = data.client;
    let mut retval = Ok(CmdFlow::Normal);
    let control_client = if let Some(key) = client {
        let depth = ctx
            .core()
            .with_registry_mut(|registry| {
                let client = registry
                    .client_mut(key)
                    .expect("queued client disappeared");
                if client.source_file_depth >= CMD_SOURCE_FILE_DEPTH_LIMIT {
                    return None;
                }
                client.source_file_depth += 1;
                Some((
                    client.source_file_depth,
                    client
                        .flags
                        .contains(ClientFlags::CONTROL),
                ))
            });
        let Some((depth, control)) = depth else {
            ctx.error_fmt(|message| message.bytes(b"too many nested files"));
            return Err(CmdError);
        };
        crate::log_debug!("cmd_source_file_exec: depth now {depth}");
        server_client_add_ref(ctx.core(), key);
        control
    } else {
        let depth = ctx
            .core()
            .with_command_state(|state| state.begin_source_file(CMD_SOURCE_FILE_DEPTH_LIMIT));
        let Some(depth) = depth else {
            ctx.error_fmt(|message| message.bytes(b"too many nested files"));
            return Err(CmdError);
        };
        crate::log_debug!("cmd_source_file_exec: depth now {depth}");
        false
    };
    if arguments.flag_count(b'q') != 0 {
        data.flags |= CMD_PARSE_QUIET;
    }
    if arguments.flag_count(b'n') != 0 {
        data.flags |= CMD_PARSE_PARSEONLY;
    }
    if !control_client && (arguments.flag_count(b'v') != 0 || command.parse_flags() & CMD_PARSE_VERBOSE != 0) {
        data.flags |= CMD_PARSE_VERBOSE;
    }
    let current_directory = server_client_get_cwd(ctx.core(), client, None);
    let cwd = cmd_source_file_quote_for_glob(&current_directory);
    for index in 0..arguments.count() {
        let original_path = arguments
            .string(index)
            .expect("source-file paths must be text");
        let expanded;
        let path = if arguments.flag_count(b'F') != 0 {
            expanded = format_single_from_target(ctx.core(), ctx.item_id(), original_path);
            expanded.as_slice()
        } else {
            original_path.as_ref()
        };
        if path == b"-" {
            data.add_path(BString::from(b"-"));
        } else {
            // Absolute paths are used as given; relative paths join the quoted cwd.
            // `%s` stopped at the first NUL, and so does the C string builder.
            let pattern = if path.first() == Some(&b'/') {
                build_c_string_or_fatal(|output| output.bytes(path))
            } else {
                let relative = build_c_string_or_fatal(|output| output.bytes(path));
                build_c_string_or_fatal(|output| {
                    output.bytes(&cwd);
                    output.bytes(b"/");
                    output.bytes(relative.as_bytes());
                })
            };
            crate::log_debug!("cmd_source_file_exec: {}", LogBytes::new(pattern.as_bytes()));
            if let Err(error) = data.append_glob_matches(&pattern)
                && (error != Errno::ENOENT || data.flags & CMD_PARSE_QUIET == 0)
            {
                ctx.error_fmt(|message| write_file_error(message, error, path));
                retval = Err(CmdError);
            }
        }
    }
    data.failed = retval.is_err();
    if !data
        .files
        .is_empty()
    {
        let path = data.files[0].clone();
        let mut pending = Some(data);
        ClientFiles::new(ctx.core()).read(
            ctx.client_key(),
            &path,
            Some(Box::new(move |core, _client, event| {
                let ClientFileEvent::Done {
                    path,
                    result,
                } = event
                else {
                    return 0;
                };
                cmd_source_file_done(
                    core,
                    path,
                    result,
                    pending
                        .take()
                        .expect("file completion runs once"),
                )
            })),
        );
        retval = Ok(CmdFlow::Wait);
    } else {
        cmd_source_file_complete(ctx.core(), data);
    }
    retval
}

impl SourceFileState {
    fn add_path(&mut self, path: BString) {
        crate::log_debug!("cmd_source_file_add: {}", LogBytes::new(&path));
        self.files
            .push(path);
    }

    /// Maps the C glob classes to source-file's existing printed errors without changing pending files.
    fn append_glob_matches(&mut self, pattern: &CStr) -> Result<(), Errno> {
        let paths = match glob_matches(pattern) {
            Ok(paths) => paths,
            Err(GlobError::NoMatch) => return Err(Errno::ENOENT),
            Err(GlobError::NoSpace) => return Err(Errno::ENOMEM),
            Err(GlobError::Other) => return Err(Errno::EINVAL),
        };
        for path in paths {
            self.add_path(path);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod glob_paths {
        use super::*;
        use std::os::unix::ffi::OsStrExt;

        /// Given files, hidden paths and raw names, when expanded, then glob sorts, unescapes and keeps bytes.
        #[test]
        fn matches_keep_c_order_escaping_and_no_match_errors() {
            // Given
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("_ref/tmp")
                .join(format!("source-glob-{}", std::process::id()));
            std::fs::create_dir_all(&root).expect("create isolated glob directory");
            struct Cleanup(std::path::PathBuf);
            impl Drop for Cleanup {
                fn drop(&mut self) {
                    std::fs::remove_dir_all(&self.0).expect("remove isolated glob directory");
                }
            }
            let _cleanup = Cleanup(root.clone());
            for name in [b"z.conf".as_slice(), b"a.conf", b"raw-\xff.conf", b".hidden.conf", b"literal*.txt"] {
                std::fs::write(root.join(std::ffi::OsStr::from_bytes(name)), b"").unwrap();
            }
            let item = QueueItemId::from_raw(1);
            let mut state = SourceFileState {
                item,
                client: None,
                flags: 0,
                after: item,
                failed: false,
                current: 0,
                files: Vec::new(),
            };
            let pattern = |suffix: &[u8]| {
                build_c_string_or_fatal(|out| {
                    out.bytes(
                        root.as_os_str()
                            .as_bytes(),
                    );
                    out.bytes(b"/");
                    out.bytes(suffix);
                })
            };
            // When
            assert_eq!(state.append_glob_matches(&pattern(b"*.conf")), Ok(()));
            // Then
            let expected: Vec<BString> = [b"a.conf".as_slice(), b"raw-\xff.conf", b"z.conf"]
                .iter()
                .map(|name| {
                    BString::from(
                        root.join(std::ffi::OsStr::from_bytes(name))
                            .as_os_str()
                            .as_bytes(),
                    )
                })
                .collect();
            assert_eq!(state.files, expected);
            assert_eq!(state.append_glob_matches(&pattern(b"literal\\*.txt")), Ok(()));
            assert_eq!(
                state
                    .files
                    .last()
                    .unwrap()
                    .as_slice(),
                root.join("literal*.txt")
                    .as_os_str()
                    .as_bytes()
            );
            let count = state
                .files
                .len();
            assert_eq!(state.append_glob_matches(&pattern(b"missing*")), Err(Errno::ENOENT));
            assert_eq!(
                state
                    .files
                    .len(),
                count,
                "no-match must not append the pattern"
            );
        }

        /// Given a cwd with glob syntax and non-UTF-8 bytes, when quoted, then only ASCII punctuation is escaped.
        #[test]
        fn punctuation_is_escaped_and_non_utf8_bytes_are_preserved() {
            // Given
            let path = b"/a-z_09/[x]/*?\\/\xff";

            // When
            let quoted = cmd_source_file_quote_for_glob(path);

            // Then
            assert_eq!(quoted, b"/a\\-z\\_09/\\[x\\]/\\*\\?\\\\/\xff", "quoted {quoted:?}");
        }

        /// Given a cwd containing NUL, when quoted, then the old C string boundary discards the tail.
        #[test]
        fn nul_ends_the_quoted_path() {
            // Given
            let path = b"/cwd\0ignored[*]";

            // When
            let quoted = cmd_source_file_quote_for_glob(path);

            // Then
            assert_eq!(quoted, b"/cwd", "quoted {quoted:?}");
        }
    }
}
