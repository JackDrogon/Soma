use super::*;
use std::os::unix::ffi::OsStrExt;

pub(super) fn format_cb_next_session_id(ft: &mut FormatTree) -> Option<BString> {
    let next_session_id = ft
        .core()
        .with_registry(|registry| registry.next_session_id());
    return id_value('$', next_session_id);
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
    match nix::sys::utsname::uname() {
        Ok(system) => literal_value(
            system
                .nodename()
                .as_bytes(),
        ),
        Err(_) => literal_value(b""),
    }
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
                key = registry.next_session_key(&session.name);
            }
            count
        });
    number_value(count)
}
pub(super) fn format_cb_socket_path(ft: &mut FormatTree) -> Option<BString> {
    let socket_path = ft
        .core()
        .socket_path();
    return Some(literal_value(&socket_path));
}
pub(super) fn format_cb_version(_tree: &mut FormatTree) -> Option<BString> {
    Some(copied_value(getversion()))
}
pub(super) fn format_cb_sixel_support(_ft: &mut FormatTree) -> Option<BString> {
    return Some(literal_value(b"0"));
}
pub(super) fn format_cb_start_time(ft: &mut FormatTree) -> Option<i64> {
    Some(
        ft.core()
            .start_time()
            .tv_sec,
    )
}
pub(super) fn format_cb_tree_mode_format(_ft: &mut FormatTree) -> Option<BString> {
    Some(literal_value(
        window_tree_mode
            .default_format?
            .to_bytes(),
    ))
}
pub(super) fn format_cb_uid(_tree: &mut FormatTree) -> Option<BString> {
    number_value(i64::from(nix::unistd::getuid().as_raw()))
}
pub(super) fn format_cb_user(_tree: &mut FormatTree) -> Option<BString> {
    static CACHED: OnceLock<BString> = OnceLock::new();
    if let Some(value) = CACHED.get() {
        return Some(value.clone());
    }
    let value = user_name(nix::unistd::getuid())?;
    let _ = CACHED.set(value.clone());
    Some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    mod system_bytes {
        use super::*;

        /// Given the system hostname, when both hostname builtins run, then the full and short raw bytes match.
        #[test]
        fn hostname_builtins_keep_the_system_bytes() {
            // Given
            let core = crate::app::core::test_core();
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
            let core = crate::app::core::test_core();
            let mut tree = crate::format::test_support::tree(&core);
            let output = std::process::Command::new("/usr/bin/timeout")
                .args(["2", "/usr/bin/getent", "passwd"])
                .arg(
                    nix::unistd::getuid()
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
            let core = crate::app::core::test_core();
            let mut tree = crate::format::test_support::tree(&core);
            let expected = nix::unistd::getuid()
                .as_raw()
                .to_string();

            // When / Then
            assert_eq!(format_cb_uid(&mut tree), Some(BString::from(expected)));
        }
    }
    use crate::format::test_support::{
        SCRATCH_CHILD_ENV, assert_child_started, mark_scratch_proceeded, open_scratch_log, prove_scratch_fatal,
        prove_scratch_proceeds, tree,
    };
    use crate::platform::alloc_failure_harness::{arm_interposer, new_run_root, run_child};

    const CONFIG_NAME_LEN: usize = 7349;
    const CONFIG_FAIL_SIZE: usize = CONFIG_NAME_LEN + 2;
    const CHILD_TEST: &str = "format::callbacks::server::tests::config_files_allocation_child";

    #[test]
    fn no_config_file_joins_to_an_empty_value() {
        if !isolated_config_case("format::callbacks::server::tests::no_config_file_joins_to_an_empty_value") {
            return;
        }
        assert_eq!(config_files(&[]), Some(Vec::new()));
    }

    #[test]
    fn config_files_are_separated_by_a_comma_without_a_trailing_one() {
        if !isolated_config_case(
            "format::callbacks::server::tests::config_files_are_separated_by_a_comma_without_a_trailing_one",
        ) {
            return;
        }
        assert_eq!(config_files(&[b"/etc/tmux.conf"]), Some(b"/etc/tmux.conf".to_vec()));
        assert_eq!(
            config_files(&[b"/etc/tmux.conf", b"/home/.tmux.conf"]),
            Some(b"/etc/tmux.conf,/home/.tmux.conf".to_vec())
        );
    }

    #[test]
    fn config_file_names_keep_their_raw_bytes() {
        if !isolated_config_case("format::callbacks::server::tests::config_file_names_keep_their_raw_bytes") {
            return;
        }
        assert_eq!(config_files(&[b""]), Some(Vec::new()));
        assert_eq!(config_files(&[b"", b"/a"]), Some(b",/a".to_vec()));
        assert_eq!(config_files(&[b"/a,b", b"/c"]), Some(b"/a,b,/c".to_vec()));
        assert_eq!(config_files(&[b"/etc/\xff\xfe.conf"]), Some(b"/etc/\xff\xfe.conf".to_vec()));
    }

    #[test]
    fn a_refused_config_file_growth_exits_like_fatal() {
        prove_scratch_fatal("format-scratch-config-files", CHILD_TEST, CONFIG_FAIL_SIZE);
    }

    #[test]
    fn joining_succeeds_without_the_injected_failure() {
        prove_scratch_proceeds(CHILD_TEST, CONFIG_FAIL_SIZE);
    }

    #[test]
    fn config_files_allocation_child() {
        if std::env::var_os(SCRATCH_CHILD_ENV).is_none() {
            return;
        }
        open_scratch_log();
        let name = vec![b'x'; CONFIG_NAME_LEN];
        let value = read_config_files(&[&name], true);
        assert_eq!(
            value
                .as_deref()
                .map(AsRef::as_ref),
            Some(name.as_slice()),
            "the child joined something other than its one file name"
        );
        mark_scratch_proceeded();
    }

    // Other modules walk the builtin table without a fixture lock; isolate config-list reads.
    fn isolated_config_case(test: &str) -> bool {
        if std::env::var_os(SCRATCH_CHILD_ENV).is_some() {
            return true;
        }
        let run_root = new_run_root(
            test.rsplit("::")
                .next()
                .expect("named test"),
        );
        let output = run_child(&run_root, SCRATCH_CHILD_ENV, test, 0, None);
        assert_child_started(&output);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output
                .status
                .success()
                && stdout.contains("1 passed;"),
            "isolated config case {test} failed: {}\nstdout:\n{stdout}\nstderr:\n{}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        std::fs::remove_dir_all(run_root).expect("failed to clean config fixture directory");
        false
    }

    fn config_files(names: &[&[u8]]) -> Option<Vec<u8>> {
        read_config_files(names, false).map(Into::into)
    }

    fn read_config_files(names: &[&[u8]], arm: bool) -> Option<BString> {
        assert!(std::env::var_os(SCRATCH_CHILD_ENV).is_some(), "config fixture requires an isolated child");
        let core = crate::app::core::test_core();
        let files = names
            .iter()
            .map(|name| BString::from(*name))
            .collect();
        core.with_config_state(|state| state.replace_files(files));
        let mut tree = tree(&core);
        // Arm after fixture allocations so only the callback's growth can match.
        if arm {
            arm_interposer();
        }
        format_cb_config_files(&mut tree)
    }
}
