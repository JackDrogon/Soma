use std::ffi::OsString;
use std::os::unix::ffi::OsStrExt;
use std::sync::OnceLock;
use std::{io, net, process};

use bstr::{BString, ByteSlice};
use rustix::process::getuid;
use soma_platform::account::user_name;
use soma_version::version::getversion;

use crate::format_tree::FormatTree;
use crate::joined_value::JoinedValue;
use crate::pane_presentation_access::WINDOW_TREE_DEFAULT_FORMAT;
use crate::value::{copied_value, id_value, literal_value, number_value};

/// Port of `format_cb_next_session_id()`; produces `#{next_session_id}` as the next `$`-prefixed public session ID.
/// Needs no target and does not allocate or advance the ID.
pub(super) fn format_cb_next_session_id(ft: &mut FormatTree<'_>) -> Option<BString> {
    let next_session_id = ft
        .borrow()
        .with_registry(|registry| registry.next_session_id());
    id_value('$', next_session_id)
}

/// Port of `format_cb_host()`; produces `#{host}` as the OS hostname bytes from a synchronous system query.
/// Needs no target and always produces a value.
pub(super) fn format_cb_host(_tree: &mut FormatTree<'_>) -> Option<BString> {
    Some(hostname_value(net::hostname()))
}
/// Port of `format_cb_host_short()`; produces `#{host_short}` as the OS hostname truncated before its first dot.
/// Needs no target and always produces a value.
pub(super) fn format_cb_host_short(_tree: &mut FormatTree<'_>) -> Option<BString> {
    let mut host = hostname_value(net::hostname());
    if let Some(dot) = host.find_byte(b'.') {
        host.truncate(dot);
    }
    Some(host)
}

/// Preserves hostname bytes and C's empty value when the OS query fails.
fn hostname_value(result: io::Result<OsString>) -> BString {
    match result {
        Ok(host) => literal_value(host.as_bytes()),
        Err(_) => BString::default(),
    }
}
/// Port of `format_cb_pid()`; produces `#{pid}` as the decimal server process ID, with no target required.
pub(super) fn format_cb_pid(_tree: &mut FormatTree<'_>) -> Option<BString> {
    number_value(process::id())
}
/// Port of `format_cb_config_files()`; produces `#{config_files}` as loaded file names joined by commas.
/// Preserves load order without a trailing comma; needs no target and yields an empty value when none are loaded.
pub(super) fn format_cb_config_files(ft: &mut FormatTree<'_>) -> Option<BString> {
    let files = ft
        .borrow()
        .config()
        .files();
    // No file at all is still a value, not an absent key: C's scratch stayed
    // NULL and it returned an empty string for it.
    if files.is_empty() {
        return Some(literal_value(b""));
    }

    let mut joined = JoinedValue::new();
    for name in files {
        joined.append(&[name.as_slice(), b",".as_slice()]);
    }
    Some(joined.into_value_over_trailing_separator())
}
/// Port of `format_cb_server_sessions()`; produces `#{server_sessions}` as the indexed session count.
/// Needs no target; no sessions produces `0`.
pub(super) fn format_cb_server_sessions(ft: &mut FormatTree<'_>) -> Option<BString> {
    let count = ft
        .borrow()
        .with_registry(|registry| {
            let mut count = 0u32;
            let mut key = registry.first_session_key();
            while let Some(current) = key {
                let session = registry
                    .session(current)
                    .expect("indexed session disappeared");
                count += 1;
                key = registry.next_session_key(session.name());
            }
            count
        });
    number_value(count)
}
/// Port of `format_cb_socket_path()`; produces `#{socket_path}` as the server socket path bytes.
/// Needs no target and always produces a value.
pub(super) fn format_cb_socket_path(ft: &mut FormatTree<'_>) -> Option<BString> {
    let borrow = ft.borrow();
    let socket_path = borrow
        .socket_path()
        .borrow()
        .clone();
    Some(literal_value(&socket_path))
}
/// Port of `format_cb_version()`; produces `#{version}` as the server version string, with no target required.
pub(super) fn format_cb_version(_tree: &mut FormatTree<'_>) -> Option<BString> {
    Some(copied_value(getversion()))
}
/// Port of `format_cb_sixel_support()`; produces `#{sixel_support}` as `0` for this build, with no target required.
pub(super) fn format_cb_sixel_support(_ft: &mut FormatTree<'_>) -> Option<BString> {
    Some(literal_value(b"0"))
}
/// Port of `format_cb_start_time()`; produces `#{start_time}` as server startup time in Unix seconds.
/// Needs no target and always produces a timestamp.
pub(super) fn format_cb_start_time(ft: &mut FormatTree<'_>) -> Option<i64> {
    let borrow = ft.borrow();
    Some(
        borrow
            .start_time()
            .get()
            .as_second(),
    )
}
/// Port of `format_cb_tree_mode_format()`; produces `#{tree_mode_format}` as the tree mode template.
/// Needs no target and shares the template with the mode descriptor.
pub(super) fn format_cb_tree_mode_format(_tree: &mut FormatTree<'_>) -> Option<BString> {
    Some(literal_value(WINDOW_TREE_DEFAULT_FORMAT.as_bytes()))
}
/// Port of `format_cb_uid()`; produces `#{uid}` as the server's real decimal UID, with no target required.
pub(super) fn format_cb_uid(_tree: &mut FormatTree<'_>) -> Option<BString> {
    number_value(i64::from(getuid().as_raw()))
}
/// Port of `format_cb_user()`; produces `#{user}` from a process-wide cache of the server's account name.
/// Needs no target; synchronously looks up and caches successful names, returning `None` on lookup failure.
pub(super) fn format_cb_user(_tree: &mut FormatTree<'_>) -> Option<BString> {
    static CACHED: OnceLock<BString> = OnceLock::new();
    if let Some(value) = CACHED.get() {
        return Some(value.clone());
    }
    let value = user_name(getuid().as_raw())?;
    let _ = CACHED.set(value.clone());
    Some(value)
}

#[cfg(test)]
mod tests {
    use super::{BString, format_cb_config_files};
    use crate::test_fixtures::FormatFixture;

    mod system_bytes {
        use super::super::{
            BString, format_cb_host, format_cb_host_short, format_cb_pid, format_cb_user, getuid,
        };
        use super::FormatFixture;

        /// Raw hostnames stay byte-identical, and a failed query yields C's empty string value.
        #[test]
        fn hostname_values_preserve_raw_bytes_and_query_failures_are_empty() {
            use std::ffi::OsString;
            use std::io;
            use std::os::unix::ffi::OsStringExt;

            use crate::callbacks::server::hostname_value;

            let host = OsString::from_vec(b"host-\xff.example".to_vec());
            assert_eq!(hostname_value(Ok(host)), BString::from(b"host-\xff.example"));
            assert_eq!(hostname_value(Err(io::ErrorKind::Unsupported.into())), BString::default());
        }

        /// Given the running server process, when its PID builtin is read, then it keeps decimal spelling.
        #[test]
        fn pid_builtin_keeps_the_process_id_bytes() {
            use std::process;
            // Given
            let fixture = FormatFixture::new();
            let mut tree = fixture.tree();
            // When / Then
            assert_eq!(format_cb_pid(&mut tree), Some(BString::from(process::id().to_string())));
        }

        /// Given the system hostname, when both hostname builtins run, then the full and short raw bytes match.
        #[test]
        fn hostname_builtins_keep_the_system_bytes() {
            use std::fs;
            // Given
            let fixture = FormatFixture::new();
            let mut tree = fixture.tree();
            let expected = fs::read("/proc/sys/kernel/hostname").expect("kernel hostname is readable");
            let expected = expected
                .strip_suffix(b"\n")
                .expect("kernel hostname ends with LF");
            let short = expected
                .split(|byte| *byte == b'.')
                .next()
                .unwrap();

            // When / Then
            assert_eq!(format_cb_host(&mut tree), Some(BString::from(expected)));
            assert_eq!(format_cb_host_short(&mut tree), Some(BString::from(short)));
        }

        /// Given the real process UID, when the user builtin repeats, then its cache preserves libc's name bytes.
        #[test]
        fn user_cache_keeps_the_password_database_bytes() {
            use std::process;
            // Given
            let fixture = FormatFixture::new();
            let mut tree = fixture.tree();
            let output = process::Command::new("/usr/bin/timeout")
                .args(["2", "/usr/bin/getent", "passwd"])
                .arg(
                    getuid()
                        .as_raw()
                        .to_string(),
                )
                .output()
                .expect("password database oracle starts");
            let expected = match output
                .status
                .code()
            {
                Some(0) => Some(BString::from(
                    output
                        .stdout
                        .split(|byte| *byte == b':')
                        .next()
                        .unwrap(),
                )),
                Some(2) => None,
                other => panic!("password database oracle failed: {other:?}: {output:?}"),
            };

            // When / Then
            assert_eq!(format_cb_user(&mut tree), expected);
            assert_eq!(format_cb_user(&mut tree), expected);
        }
    }

    mod uid {
        use super::super::{BString, format_cb_uid, getuid};
        use super::FormatFixture;

        /// Given the process credentials, when the UID builtin is read, then its decimal bytes match libc.
        #[test]
        fn uid_keeps_the_real_user_id_spelling() {
            // Given
            let fixture = FormatFixture::new();
            let mut tree = fixture.tree();
            let expected = getuid()
                .as_raw()
                .to_string();

            // When / Then
            assert_eq!(format_cb_uid(&mut tree), Some(BString::from(expected)));
        }
    }

    #[test]
    fn no_config_file_joins_to_an_empty_value() {
        assert_eq!(config_files(&[]), Some(Vec::new()));
    }

    #[test]
    fn config_files_are_separated_by_a_comma_without_a_trailing_one() {
        assert_eq!(config_files(&[b"/etc/tmux.conf"]), Some(b"/etc/tmux.conf".to_vec()));
        assert_eq!(
            config_files(&[b"/etc/tmux.conf", b"/home/.tmux.conf"]),
            Some(b"/etc/tmux.conf,/home/.tmux.conf".to_vec())
        );
    }

    #[test]
    fn config_file_names_keep_their_raw_bytes() {
        assert_eq!(config_files(&[b""]), Some(Vec::new()));
        assert_eq!(config_files(&[b"", b"/a"]), Some(b",/a".to_vec()));
        assert_eq!(config_files(&[b"/a,b", b"/c"]), Some(b"/a,b,/c".to_vec()));
        assert_eq!(config_files(&[b"/etc/\xff\xfe.conf"]), Some(b"/etc/\xff\xfe.conf".to_vec()));
    }

    fn config_files(names: &[&[u8]]) -> Option<Vec<u8>> {
        let fixture = FormatFixture::new();
        let files = names
            .iter()
            .map(|name| BString::from(*name))
            .collect();
        fixture
            .borrow()
            .clients()
            .config()
            .replace_files(files);
        let mut tree = fixture.tree();
        format_cb_config_files(&mut tree).map(Into::into)
    }
}
