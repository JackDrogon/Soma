use super::*;
use rustix::process::getuid;

pub(super) fn format_cb_next_session_id(ft: &mut FormatTree) -> Option<BString> {
    let next_session_id = ft
        .core()
        .with_registry(|registry| registry.next_session_id());
    id_value('$', next_session_id)
}

pub(super) fn format_cb_host(_tree: &mut FormatTree) -> Option<BString> {
    Some(hostname())
}
pub(super) fn format_cb_host_short(_tree: &mut FormatTree) -> Option<BString> {
    let mut host = hostname();
    if let Some(dot) = host.find_byte(b'.') {
        host.truncate(dot);
    }
    Some(host)
}

fn hostname() -> BString {
    literal_value(
        rustix::system::uname()
            .nodename()
            .to_bytes(),
    )
}
pub(super) fn format_cb_pid(_tree: &mut FormatTree) -> Option<BString> {
    number_value(std::process::id())
}
pub(super) fn format_cb_config_files(ft: &mut FormatTree) -> Option<BString> {
    let files = ft
        .core()
        .with_config_state(crate::config::cfg::ConfigState::files);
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
pub(super) fn format_cb_server_sessions(ft: &mut FormatTree) -> Option<BString> {
    let count = ft
        .core()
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
pub(super) fn format_cb_socket_path(ft: &mut FormatTree) -> Option<BString> {
    let socket_path = ft
        .core()
        .socket_path();
    Some(literal_value(&socket_path))
}
pub(super) fn format_cb_version(_tree: &mut FormatTree) -> Option<BString> {
    Some(copied_value(getversion()))
}
pub(super) fn format_cb_sixel_support(_ft: &mut FormatTree) -> Option<BString> {
    Some(literal_value(b"0"))
}
pub(super) fn format_cb_start_time(ft: &mut FormatTree) -> Option<i64> {
    Some(
        ft.core()
            .start_time()
            .as_second(),
    )
}
pub(super) fn format_cb_tree_mode_format(_ft: &mut FormatTree) -> Option<BString> {
    Some(literal_value(
        WINDOW_TREE_MODE
            .default_format?
            .to_bytes(),
    ))
}
pub(super) fn format_cb_uid(_tree: &mut FormatTree) -> Option<BString> {
    number_value(i64::from(getuid().as_raw()))
}
pub(super) fn format_cb_user(_tree: &mut FormatTree) -> Option<BString> {
    static CACHED: OnceLock<BString> = OnceLock::new();
    if let Some(value) = CACHED.get() {
        return Some(value.clone());
    }
    let value = user_name(getuid())?;
    let _ = CACHED.set(value.clone());
    Some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    mod system_bytes {
        use super::*;

        /// Given the running server process, when its PID builtin is read, then it keeps decimal spelling.
        #[test]
        fn pid_builtin_keeps_the_process_id_bytes() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mut tree = crate::format::test_support::tree(&core);
            // When / Then
            assert_eq!(format_cb_pid(&mut tree), Some(BString::from(std::process::id().to_string())));
        }

        /// Given the system hostname, when both hostname builtins run, then the full and short raw bytes match.
        #[test]
        fn hostname_builtins_keep_the_system_bytes() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mut tree = crate::format::test_support::tree(&core);
            let expected = std::fs::read("/proc/sys/kernel/hostname").expect("kernel hostname is readable");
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
            // Given
            let core = crate::app::core::test_support::test_core();
            let mut tree = crate::format::test_support::tree(&core);
            let output = std::process::Command::new("/usr/bin/timeout")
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
        use super::*;

        /// Given the process credentials, when the UID builtin is read, then its decimal bytes match libc.
        #[test]
        fn uid_keeps_the_real_user_id_spelling() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mut tree = crate::format::test_support::tree(&core);
            let expected = getuid()
                .as_raw()
                .to_string();

            // When / Then
            assert_eq!(format_cb_uid(&mut tree), Some(BString::from(expected)));
        }
    }
    use crate::format::test_support::tree;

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
        let core = crate::app::core::test_support::test_core();
        let files = names
            .iter()
            .map(|name| BString::from(*name))
            .collect();
        core.with_config_state(|state| state.replace_files(files));
        let mut tree = tree(&core);
        format_cb_config_files(&mut tree).map(Into::into)
    }
}
